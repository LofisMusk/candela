//! Passkeys (WebAuthn) under `/api/v1/auth/passkeys`: add one to a signed-in
//! account, list/rename/delete, sign in (usernameless or by username/email)
//! and passwordless sign-up. See `docs/api-auth.md#passkeys`.
//!
//! Every ceremony is two requests: `…/options` returns a `challenge_id` and
//! the options for `navigator.credentials.create()`/`get()`; the finish
//! request sends the `challenge_id` and the credential back. Ceremony state
//! lives in [`super::challenges`] (memory, single-use, 5.5 min).
//!
//! The WebAuthn user handle is the account id (`users.id`).

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};
use utoipa::ToSchema;
use uuid::Uuid;
use webauthn_rs::prelude::{
    AuthenticationResult, Passkey, PublicKeyCredential, RegisterPublicKeyCredential, Webauthn,
};

use super::{
    Accepted, AuthUser, TokenResponse,
    challenges::{Ceremony, Challenges},
    epoch_millis,
    handlers::{
        PURPOSE_VERIFY, UserRow, issue_email_token, lock_email, send_account_notice,
        send_verification, start_session, verified_account,
    },
    tokens::VERIFY_EMAIL_TTL,
    validate,
};
use crate::{
    AppState,
    config::{RegistrationMode, WebauthnConfig},
    error::{ApiError, ApiResult, FieldError, Problem},
    extract::{ApiJson, ClientIp},
};

/// Passkeys one account may register.
pub const MAX_PASSKEYS: i64 = 20;
const NAME_MAX: usize = 64;
const DEFAULT_NAME: &str = "Passkey";

// ---- Request and response bodies (part of the API contract) ----

/// A started ceremony. Pass `options.publicKey` to
/// `PublicKeyCredential.parseCreationOptionsFromJSON()` /
/// `parseRequestOptionsFromJSON()` (or decode its base64url fields yourself),
/// then send the result back with `challenge_id`.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct PasskeyChallenge {
    /// Identifies the ceremony; valid for 5 minutes, single-use.
    pub challenge_id: Uuid,
    /// `{ publicKey: … }` (WebAuthn JSON, binary fields base64url). Sign-in
    /// options may carry `mediation: "conditional"`.
    #[schema(value_type = Object)]
    pub options: Value,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PasskeySignupRequest {
    #[schema(example = "trader@example.com")]
    pub email: String,
    /// Same rules as `register`.
    #[schema(example = "trader_1")]
    pub username: String,
}

/// Finishes a registration (adding a passkey or passwordless sign-up).
#[derive(Debug, Deserialize, ToSchema)]
pub struct PasskeyRegistrationRequest {
    pub challenge_id: Uuid,
    /// Label shown in the passkey list, 1–64 characters. Default `Passkey`.
    #[schema(example = "MacBook")]
    pub name: Option<String>,
    /// `PublicKeyCredential.toJSON()` of the result of `navigator.credentials.create()`.
    #[schema(value_type = Object)]
    pub credential: RegisterPublicKeyCredential,
}

#[derive(Debug, Default, Deserialize, ToSchema)]
pub struct PasskeyLoginOptionsRequest {
    /// Email or username. Omit for a usernameless (discoverable) sign-in,
    /// which also suits conditional UI (passkey autofill).
    #[schema(example = "trader_1")]
    pub identifier: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PasskeyLoginRequest {
    pub challenge_id: Uuid,
    /// `PublicKeyCredential.toJSON()` of the result of `navigator.credentials.get()`.
    #[schema(value_type = Object)]
    pub credential: PublicKeyCredential,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RenamePasskeyRequest {
    /// 1–64 characters.
    #[schema(example = "iPhone")]
    pub name: String,
}

/// A registered passkey.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct PasskeyResponse {
    pub id: Uuid,
    pub name: String,
    /// Unix epoch milliseconds (UTC).
    pub created_at: i64,
    /// Last successful sign-in with it; Unix epoch milliseconds (UTC).
    pub last_used_at: Option<i64>,
}

// ---- Adding and managing passkeys (signed in) ----

/// Start adding a passkey to the signed-in account.
#[utoipa::path(post, path = "/api/v1/auth/passkeys/register/options", tag = "auth",
    operation_id = "start_passkey_registration",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Creation options", body = PasskeyChallenge),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`limit_reached` (20 passkeys)", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "`rate_limited`", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "`passkeys_unavailable`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn start_registration(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    auth: AuthUser,
) -> ApiResult<Json<PasskeyChallenge>> {
    state
        .limiter
        .check("token_ip", &ip, state.quotas.token_ip)?;
    let webauthn = webauthn(&state)?;
    let username = sqlx::query_scalar!("SELECT username FROM users WHERE id = $1", auth.user_id)
        .fetch_optional(&state.db)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    let existing = sqlx::query_scalar!(
        "SELECT credential_id FROM passkeys WHERE user_id = $1",
        auth.user_id
    )
    .fetch_all(&state.db)
    .await?;
    if i64::try_from(existing.len()).unwrap_or(i64::MAX) >= MAX_PASSKEYS {
        return Err(limit_reached());
    }
    let (options, reg) = webauthn
        .start_passkey_registration(auth.user_id, &username, &username, Some(existing))
        .map_err(ApiError::internal)?;
    let options = prefer_resident_key(serde_json::to_value(options).map_err(ApiError::internal)?);
    challenge(
        &state.challenges,
        Ceremony::Register {
            user_id: auth.user_id,
            state: reg,
        },
        options,
    )
}

/// Finish adding a passkey to the signed-in account.
#[utoipa::path(post, path = "/api/v1/auth/passkeys/register", tag = "auth",
    operation_id = "finish_passkey_registration",
    security(("bearer" = [])),
    request_body = PasskeyRegistrationRequest,
    responses(
        (status = 201, description = "Passkey added", body = PasskeyResponse),
        (status = 400, description = "`challenge_expired` or `passkey_rejected`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`passkey_exists`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed` or `limit_reached`", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "`rate_limited`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn finish_registration(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    auth: AuthUser,
    ApiJson(req): ApiJson<PasskeyRegistrationRequest>,
) -> ApiResult<(StatusCode, Json<PasskeyResponse>)> {
    state
        .limiter
        .check("token_ip", &ip, state.quotas.token_ip)?;
    let name = passkey_name(req.name.as_deref())?;
    let webauthn = webauthn(&state)?;
    let Some(Ceremony::Register {
        user_id,
        state: reg,
    }) = state.challenges.take(req.challenge_id)?
    else {
        return Err(ApiError::ChallengeExpired);
    };
    if user_id != auth.user_id {
        return Err(ApiError::ChallengeExpired);
    }
    let passkey = webauthn
        .finish_passkey_registration(&req.credential, &reg)
        .map_err(rejected)?;

    let mut tx = state.db.begin().await?;
    // Serialises concurrent registrations of one account (limit check).
    sqlx::query_scalar!("SELECT id FROM users WHERE id = $1 FOR UPDATE", user_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    let count = sqlx::query_scalar!(
        "SELECT count(*) AS \"count!\" FROM passkeys WHERE user_id = $1",
        user_id
    )
    .fetch_one(&mut *tx)
    .await?;
    if count >= MAX_PASSKEYS {
        return Err(limit_reached());
    }
    let row = insert_passkey(&mut tx, user_id, &passkey, &name).await?;
    tx.commit().await?;
    tracing::info!(%user_id, passkey_id = %row.id, "passkey added");
    Ok((StatusCode::CREATED, Json(row)))
}

/// The signed-in account's passkeys, oldest first.
#[utoipa::path(get, path = "/api/v1/auth/passkeys", tag = "auth", operation_id = "list_passkeys",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Passkeys", body = [PasskeyResponse]),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn list(
    State(state): State<AppState>,
    auth: AuthUser,
) -> ApiResult<Json<Vec<PasskeyResponse>>> {
    let rows = sqlx::query!(
        "SELECT id, name, created_at, last_used_at FROM passkeys
         WHERE user_id = $1 ORDER BY created_at, id",
        auth.user_id
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| PasskeyResponse {
                id: r.id,
                name: r.name,
                created_at: epoch_millis(r.created_at),
                last_used_at: r.last_used_at.map(epoch_millis),
            })
            .collect(),
    ))
}

/// Rename a passkey.
#[utoipa::path(patch, path = "/api/v1/auth/passkeys/{id}", tag = "auth", operation_id = "rename_passkey",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Passkey id")),
    request_body = RenamePasskeyRequest,
    responses(
        (status = 200, description = "Renamed", body = PasskeyResponse),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn rename(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<Uuid>,
    ApiJson(req): ApiJson<RenamePasskeyRequest>,
) -> ApiResult<Json<PasskeyResponse>> {
    let name = passkey_name(Some(&req.name))?;
    let row = sqlx::query!(
        "UPDATE passkeys SET name = $3 WHERE id = $1 AND user_id = $2
         RETURNING id, name, created_at, last_used_at",
        id,
        auth.user_id,
        name
    )
    .fetch_optional(&state.db)
    .await?
    .ok_or(ApiError::NotFound)?;
    Ok(Json(PasskeyResponse {
        id: row.id,
        name: row.name,
        created_at: epoch_millis(row.created_at),
        last_used_at: row.last_used_at.map(epoch_millis),
    }))
}

/// Delete a passkey. Refused with `409 last_credential` when it is the
/// account's only way to sign in (no password and no other passkey).
#[utoipa::path(delete, path = "/api/v1/auth/passkeys/{id}", tag = "auth", operation_id = "delete_passkey",
    security(("bearer" = [])),
    params(("id" = Uuid, Path, description = "Passkey id")),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`last_credential`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn delete(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<Uuid>,
) -> ApiResult<StatusCode> {
    let mut tx = state.db.begin().await?;
    // Locks the account so two concurrent deletes cannot remove the last two passkeys.
    let user = sqlx::query!(
        "SELECT password_hash IS NOT NULL AS \"has_password!\" FROM users WHERE id = $1 FOR UPDATE",
        auth.user_id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::Unauthorized)?;
    let others = sqlx::query_scalar!(
        "SELECT count(*) AS \"count!\" FROM passkeys WHERE user_id = $1 AND id <> $2",
        auth.user_id,
        id
    )
    .fetch_one(&mut *tx)
    .await?;
    let exists = sqlx::query_scalar!(
        "SELECT EXISTS (SELECT 1 FROM passkeys WHERE id = $1 AND user_id = $2) AS \"exists!\"",
        id,
        auth.user_id
    )
    .fetch_one(&mut *tx)
    .await?;
    if !exists {
        return Err(ApiError::NotFound);
    }
    if !user.has_password && others == 0 {
        return Err(ApiError::LastCredential);
    }
    sqlx::query!(
        "DELETE FROM passkeys WHERE id = $1 AND user_id = $2",
        id,
        auth.user_id
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    tracing::info!(user_id = %auth.user_id, passkey_id = %id, "passkey deleted");
    Ok(StatusCode::NO_CONTENT)
}

// ---- Sign-in ----

/// Start signing in with a passkey.
///
/// Without `identifier`: a usernameless (discoverable-credential) ceremony
/// whose options carry `mediation: "conditional"` for passkey autofill; drop
/// `mediation` for a modal prompt. With `identifier`: the account's
/// credentials are listed in `allowCredentials`. An unknown account (or one
/// without passkeys) gets stable decoy credential IDs instead of an error, so
/// the answer does not reveal whether an email address has an account.
#[utoipa::path(post, path = "/api/v1/auth/passkeys/login/options", tag = "auth",
    operation_id = "start_passkey_login",
    request_body = PasskeyLoginOptionsRequest,
    responses(
        (status = 200, description = "Request options", body = PasskeyChallenge),
        (status = 429, description = "`rate_limited`", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "`passkeys_unavailable`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn start_login(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    ApiJson(req): ApiJson<PasskeyLoginOptionsRequest>,
) -> ApiResult<Json<PasskeyChallenge>> {
    state
        .limiter
        .check("login_ip", &ip, state.quotas.login_ip)?;
    let webauthn = webauthn(&state)?;
    let identifier = req
        .identifier
        .map(|i| i.trim().to_lowercase())
        .filter(|i| !i.is_empty());

    let Some(identifier) = identifier else {
        let (options, auth) = webauthn
            .start_discoverable_authentication()
            .map_err(ApiError::internal)?;
        let options = serde_json::to_value(options).map_err(ApiError::internal)?;
        return challenge(
            &state.challenges,
            Ceremony::Discoverable { state: auth },
            options,
        );
    };

    state
        .limiter
        .check("login_account", &identifier, state.quotas.login_account)?;
    let user_id = if identifier.contains('@') {
        // Like password login: the verified account, else the newest pending sign-up.
        sqlx::query_scalar!(
            "SELECT id FROM users WHERE email = $1
             ORDER BY email_verified_at IS NULL, created_at DESC LIMIT 1",
            identifier
        )
        .fetch_optional(&state.db)
        .await?
    } else {
        sqlx::query_scalar!(
            "SELECT id FROM users WHERE lower(username) = $1",
            identifier
        )
        .fetch_optional(&state.db)
        .await?
    };
    let passkeys = match user_id {
        Some(id) => load_passkeys(&state, id).await?,
        None => Vec::new(),
    };
    if let (Some(user_id), false) = (user_id, passkeys.is_empty()) {
        let (options, auth) = webauthn
            .start_passkey_authentication(&passkeys)
            .map_err(ApiError::internal)?;
        let options = serde_json::to_value(options).map_err(ApiError::internal)?;
        return challenge(
            &state.challenges,
            Ceremony::Login {
                user_id: Some(user_id),
                state: Some(auth),
            },
            options,
        );
    }

    // Decoy: same shape as a real challenge, nothing can finish it.
    let (options, _) = webauthn
        .start_discoverable_authentication()
        .map_err(ApiError::internal)?;
    let mut options = serde_json::to_value(options).map_err(ApiError::internal)?;
    if let Some(obj) = options.as_object_mut() {
        obj.remove("mediation");
    }
    if let Some(pk) = options.get_mut("publicKey").and_then(Value::as_object_mut) {
        pk.remove("extensions");
        pk.insert(
            "allowCredentials".into(),
            serde_json::json!([{ "type": "public-key", "id": decoy_credential_id(&state, &identifier) }]),
        );
    }
    challenge(
        &state.challenges,
        Ceremony::Login {
            user_id: None,
            state: None,
        },
        options,
    )
}

/// Finish signing in with a passkey; issues the same tokens as `login`.
///
/// Any failed check gives `401 invalid_credentials`, including a signature
/// counter that went backwards (a possibly cloned authenticator).
/// `403 email_not_verified` is only returned after the passkey was verified.
#[utoipa::path(post, path = "/api/v1/auth/passkeys/login", tag = "auth",
    operation_id = "finish_passkey_login",
    request_body = PasskeyLoginRequest,
    responses(
        (status = 200, description = "Signed in", body = TokenResponse),
        (status = 400, description = "`challenge_expired`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`invalid_credentials`", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`email_not_verified`", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "`rate_limited`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn finish_login(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    ApiJson(req): ApiJson<PasskeyLoginRequest>,
) -> ApiResult<Json<TokenResponse>> {
    let user = verify_login(&state, &ip, &req).await?;
    Ok(Json(start_session(&state, user, &headers).await?))
}

/// Finishes a sign-in ceremony: verifies the assertion, records the use and
/// returns the account (with a verified email). Counts as a login attempt.
/// Shared by [`finish_login`] and the native flow (`super::native`).
pub(super) async fn verify_login(
    state: &AppState,
    ip: &str,
    req: &PasskeyLoginRequest,
) -> ApiResult<UserRow> {
    state.limiter.check("login_ip", ip, state.quotas.login_ip)?;
    let webauthn = webauthn(state)?;
    let ceremony = state
        .challenges
        .take(req.challenge_id)?
        .ok_or(ApiError::ChallengeExpired)?;
    let credential_id: &[u8] = req.credential.get_credential_id();

    let mut tx = state.db.begin().await?;
    let user_id = match ceremony {
        Ceremony::Login {
            user_id: Some(user_id),
            state: Some(auth),
        } => {
            let (row_id, mut passkey) = lock_passkey(&mut tx, credential_id, user_id).await?;
            let result = webauthn
                .finish_passkey_authentication(&req.credential, &auth)
                .map_err(|err| login_failed(user_id, &err))?;
            record_use(&mut tx, row_id, &mut passkey, &result).await?;
            user_id
        }
        Ceremony::Login { .. } => return Err(ApiError::InvalidCredentials),
        Ceremony::Discoverable { state: auth } => {
            let (user_id, _) = webauthn
                .identify_discoverable_authentication(&req.credential)
                .map_err(|_| ApiError::InvalidCredentials)?;
            let (row_id, mut passkey) = lock_passkey(&mut tx, credential_id, user_id).await?;
            let result = webauthn
                .finish_discoverable_authentication_v2(&req.credential, auth, &passkey)
                .map_err(|err| login_failed(user_id, &err))?;
            record_use(&mut tx, row_id, &mut passkey, &result).await?;
            user_id
        }
        Ceremony::Register { .. } | Ceremony::Signup { .. } => {
            return Err(ApiError::ChallengeExpired);
        }
    };
    let user = sqlx::query_as!(
        UserRow,
        "SELECT id, email, username, password_hash, email_verified_at, created_at
         FROM users WHERE id = $1",
        user_id
    )
    .fetch_one(&mut *tx)
    .await?;
    if user.email_verified_at.is_none() {
        return Err(ApiError::EmailNotVerified);
    }
    tx.commit().await?;
    Ok(user)
}

// ---- Passwordless sign-up ----

/// Start creating an account with a passkey and no password.
///
/// Validates like `register` (`username_taken` is reported here, the email
/// is not checked until the finish).
#[utoipa::path(post, path = "/api/v1/auth/passkeys/signup/options", tag = "auth",
    operation_id = "start_passkey_signup",
    request_body = PasskeySignupRequest,
    responses(
        (status = 200, description = "Creation options", body = PasskeyChallenge),
        (status = 403, description = "`registration_closed`", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`username_taken`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "`rate_limited`", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "`passkeys_unavailable`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn start_signup(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    ApiJson(req): ApiJson<PasskeySignupRequest>,
) -> ApiResult<Json<PasskeyChallenge>> {
    if state.config.registration == RegistrationMode::Closed {
        return Err(ApiError::RegistrationClosed);
    }
    state
        .limiter
        .check("register_ip", &ip, state.quotas.register_ip)?;
    let webauthn = webauthn(&state)?;
    let mut errors = Vec::new();
    validate::email(&req.email, &mut errors);
    validate::username(&req.username, &mut errors);
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }
    let email = validate::normalize_email(&req.email);
    if username_taken(&state.db, &req.username).await? {
        return Err(ApiError::UsernameTaken);
    }
    let user_id = Uuid::new_v4();
    let (options, reg) = webauthn
        .start_passkey_registration(user_id, &req.username, &req.username, None)
        .map_err(ApiError::internal)?;
    let options = prefer_resident_key(serde_json::to_value(options).map_err(ApiError::internal)?);
    challenge(
        &state.challenges,
        Ceremony::Signup {
            user_id,
            email,
            username: req.username,
            state: reg,
        },
        options,
    )
}

/// Finish a passwordless sign-up and email a verification link.
///
/// Answers `202` like `register`, whether or not the email address already
/// has a verified account (its owner then gets a notice email, and the new
/// passkey is not stored). Otherwise it is a pending sign-up like `register`'s.
/// Sign-in works once the email is verified.
#[utoipa::path(post, path = "/api/v1/auth/passkeys/signup", tag = "auth",
    operation_id = "finish_passkey_signup",
    request_body = PasskeyRegistrationRequest,
    responses(
        (status = 202, description = "Verification email sent (if possible)", body = Accepted),
        (status = 400, description = "`challenge_expired` or `passkey_rejected`", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`registration_closed`", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`username_taken` or `passkey_exists`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "`rate_limited`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn finish_signup(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    ApiJson(req): ApiJson<PasskeyRegistrationRequest>,
) -> ApiResult<(StatusCode, Json<Accepted>)> {
    if state.config.registration == RegistrationMode::Closed {
        return Err(ApiError::RegistrationClosed);
    }
    state
        .limiter
        .check("token_ip", &ip, state.quotas.token_ip)?;
    let name = passkey_name(req.name.as_deref())?;
    let webauthn = webauthn(&state)?;
    let Some(Ceremony::Signup {
        user_id,
        email,
        username,
        state: reg,
    }) = state.challenges.take(req.challenge_id)?
    else {
        return Err(ApiError::ChallengeExpired);
    };
    let passkey = webauthn
        .finish_passkey_registration(&req.credential, &reg)
        .map_err(rejected)?;

    let mut tx = state.db.begin().await?;
    if username_taken(&mut *tx, &username).await? {
        return Err(ApiError::UsernameTaken);
    }
    lock_email(&mut tx, &email).await?;
    if let Some(owner) = verified_account(&mut tx, &email).await? {
        tx.commit().await?;
        send_account_notice(&state, email, &owner);
        return Ok((StatusCode::ACCEPTED, Json(Accepted::email_sent())));
    }
    let inserted = sqlx::query!(
        "INSERT INTO users (id, email, username, password_hash) VALUES ($1, $2, $3, NULL)",
        user_id,
        email,
        username
    )
    .execute(&mut *tx)
    .await;
    match inserted {
        Ok(_) => {}
        Err(sqlx::Error::Database(db)) if db.constraint() == Some("users_username_key") => {
            return Err(ApiError::UsernameTaken);
        }
        Err(err) => return Err(err.into()),
    }
    insert_passkey(&mut tx, user_id, &passkey, &name).await?;
    let token = issue_email_token(&mut tx, user_id, PURPOSE_VERIFY, VERIFY_EMAIL_TTL).await?;
    tx.commit().await?;
    tracing::info!(%user_id, "user registered with a passkey");
    send_verification(&state, &email, &username, &token);
    Ok((StatusCode::ACCEPTED, Json(Accepted::email_sent())))
}

// ---- helpers ----

pub(super) fn webauthn(state: &AppState) -> ApiResult<&Webauthn> {
    state
        .webauthn
        .as_deref()
        .ok_or(ApiError::PasskeysUnavailable)
}

fn challenge(
    challenges: &Challenges,
    ceremony: Ceremony,
    options: Value,
) -> ApiResult<Json<PasskeyChallenge>> {
    challenges.prune();
    let challenge_id = challenges.insert(ceremony)?;
    Ok(Json(PasskeyChallenge {
        challenge_id,
        options,
    }))
}

/// webauthn-rs asks for a non-resident credential; ask for a discoverable one
/// when the authenticator can store it, so usernameless sign-in works.
/// Only the client options change: verification does not depend on it.
fn prefer_resident_key(mut options: Value) -> Value {
    if let Some(sel) = options
        .get_mut("publicKey")
        .and_then(|pk| pk.get_mut("authenticatorSelection"))
        .and_then(Value::as_object_mut)
    {
        sel.insert("residentKey".into(), "preferred".into());
        sel.insert("requireResidentKey".into(), false.into());
    }
    options
}

/// A stable fake credential ID for an identifier without passkeys:
/// SHA-256 of the server secret and the identifier, base64url.
fn decoy_credential_id(state: &AppState, identifier: &str) -> String {
    use base64::Engine as _;
    let mut hasher = Sha256::new();
    hasher.update(b"candela-passkey-decoy\0");
    hasher.update(state.config.secret_key);
    hasher.update(identifier.as_bytes());
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(hasher.finalize())
}

fn passkey_name(name: Option<&str>) -> ApiResult<String> {
    let name = name.map(str::trim).unwrap_or(DEFAULT_NAME);
    let len = name.chars().count();
    if len == 0 || len > NAME_MAX || name.chars().any(char::is_control) {
        return Err(ApiError::Validation(vec![FieldError {
            field: "name",
            message: format!("must be 1–{NAME_MAX} characters without control characters"),
        }]));
    }
    Ok(name.to_owned())
}

fn limit_reached() -> ApiError {
    ApiError::LimitReached(format!(
        "an account can have at most {MAX_PASSKEYS} passkeys"
    ))
}

fn rejected(err: webauthn_rs::prelude::WebauthnError) -> ApiError {
    tracing::info!(error = %err, "passkey registration rejected");
    ApiError::PasskeyRejected
}

fn login_failed(user_id: Uuid, err: &webauthn_rs::prelude::WebauthnError) -> ApiError {
    // `CredentialPossibleCompromise`: the signature counter did not increase.
    tracing::warn!(%user_id, error = %err, "passkey sign-in failed");
    ApiError::InvalidCredentials
}

async fn username_taken<'e>(db: impl sqlx::PgExecutor<'e>, username: &str) -> ApiResult<bool> {
    Ok(sqlx::query_scalar!(
        "SELECT EXISTS (SELECT 1 FROM users WHERE lower(username) = lower($1)) AS \"taken!\"",
        username
    )
    .fetch_one(db)
    .await?)
}

async fn load_passkeys(state: &AppState, user_id: Uuid) -> ApiResult<Vec<Passkey>> {
    let rows = sqlx::query_scalar!(
        "SELECT passkey FROM passkeys WHERE user_id = $1 ORDER BY created_at, id",
        user_id
    )
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(|v| serde_json::from_value(v).map_err(ApiError::internal))
        .collect()
}

/// The passkey row for `credential_id`, locked; it must belong to `user_id`.
async fn lock_passkey(
    tx: &mut Transaction<'_, Postgres>,
    credential_id: &[u8],
    user_id: Uuid,
) -> ApiResult<(Uuid, Passkey)> {
    let row = sqlx::query!(
        "SELECT id, user_id, passkey FROM passkeys WHERE credential_id = $1 FOR UPDATE",
        credential_id
    )
    .fetch_optional(&mut **tx)
    .await?
    .filter(|r| r.user_id == user_id)
    .ok_or(ApiError::InvalidCredentials)?;
    let passkey = serde_json::from_value(row.passkey).map_err(ApiError::internal)?;
    Ok((row.id, passkey))
}

/// Stores the new signature counter and backup state, and the use time.
async fn record_use(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    passkey: &mut Passkey,
    result: &AuthenticationResult,
) -> ApiResult<()> {
    let changed = passkey.update_credential(result) == Some(true);
    let json = if changed {
        Some(serde_json::to_value(&*passkey).map_err(ApiError::internal)?)
    } else {
        None
    };
    sqlx::query!(
        "UPDATE passkeys SET last_used_at = now(), passkey = coalesce($2, passkey) WHERE id = $1",
        id,
        json
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn insert_passkey(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
    passkey: &Passkey,
    name: &str,
) -> ApiResult<PasskeyResponse> {
    let json = serde_json::to_value(passkey).map_err(ApiError::internal)?;
    let credential_id: &[u8] = passkey.cred_id();
    let row = sqlx::query!(
        "INSERT INTO passkeys (user_id, credential_id, passkey, name) VALUES ($1, $2, $3, $4)
         RETURNING id, created_at",
        user_id,
        credential_id,
        json,
        name
    )
    .fetch_one(&mut **tx)
    .await;
    let row = match row {
        Ok(row) => row,
        Err(sqlx::Error::Database(db)) if db.constraint() == Some("passkeys_credential_id_key") => {
            return Err(ApiError::PasskeyExists);
        }
        Err(err) => return Err(err.into()),
    };
    Ok(PasskeyResponse {
        id: row.id,
        name: name.to_owned(),
        created_at: epoch_millis(row.created_at),
        last_used_at: None,
    })
}

/// The WebAuthn relying party (`CANDELA_WEBAUTHN_RP_ID`, accepting
/// `CANDELA_WEBAUTHN_ORIGINS`; both default to `CANDELA_PUBLIC_URL`). `None`
/// (passkeys disabled, with a warning) when it is unset because the public
/// host cannot be an RP ID (an IP address), or webauthn-rs refuses it.
pub fn relying_party(config: Option<&WebauthnConfig>) -> Option<Webauthn> {
    let Some(config) = config else {
        tracing::warn!(
            "passkeys disabled: the host of CANDELA_PUBLIC_URL cannot be a WebAuthn RP ID; set CANDELA_WEBAUTHN_RP_ID and CANDELA_WEBAUTHN_ORIGINS"
        );
        return None;
    };
    let (first, rest) = config.origins.split_first()?;
    let built = webauthn_rs::WebauthnBuilder::new(&config.rp_id, first).and_then(|b| {
        rest.iter()
            .fold(b, |b, origin| b.append_allowed_origin(origin))
            .rp_name("Candela")
            .build()
    });
    match built {
        Ok(w) => Some(w),
        Err(err) => {
            tracing::warn!(rp_id = %config.rp_id, error = %err, "passkeys disabled: not a valid WebAuthn relying party");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relying_party_from_config() {
        let rp = |rp_id: &str, origins: &[&str]| {
            relying_party(Some(&WebauthnConfig {
                rp_id: rp_id.into(),
                origins: origins.iter().map(|o| o.parse().unwrap()).collect(),
            }))
        };
        assert!(rp("candela.example.com", &["https://candela.example.com"]).is_some());
        assert!(rp("localhost", &["http://localhost:5173"]).is_some());
        assert!(
            rp(
                "lofismusk.github.io",
                &["https://lofismusk.github.io", "http://localhost:5173"]
            )
            .is_some()
        );
        // The first origin must be on the RP ID (webauthn-rs checks it).
        assert!(rp("example.com", &["https://other.test"]).is_none());
        assert!(relying_party(None).is_none());
    }

    #[test]
    fn resident_key_is_preferred() {
        let v = prefer_resident_key(serde_json::json!({
            "publicKey": { "authenticatorSelection": { "requireResidentKey": false, "userVerification": "required" } }
        }));
        assert_eq!(
            v["publicKey"]["authenticatorSelection"]["residentKey"],
            "preferred"
        );
    }

    #[test]
    fn passkey_names() {
        assert_eq!(passkey_name(None).unwrap(), "Passkey");
        assert_eq!(passkey_name(Some("  iPhone ")).unwrap(), "iPhone");
        assert!(passkey_name(Some("  ")).is_err());
        assert!(passkey_name(Some(&"x".repeat(65))).is_err());
        assert!(passkey_name(Some("a\nb")).is_err());
    }
}
