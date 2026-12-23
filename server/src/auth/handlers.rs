//! Auth endpoint handlers.
//!
//! Enumeration safety: responses never reveal whether an *email address* has an
//! account (register, resend-verification and forgot-password always answer
//! `202`, emails are sent in the background). Usernames are public, so a taken
//! username is reported, and it is checked *before* the email so that the
//! answer never depends on the email.
//!
//! Pending sign-ups: an address belongs to an account only once verified.
//! Before that, each sign-up with it is its own unverified account with its
//! own credentials and link; verifying one deletes the others
//! (`confirm_email`), so a stranger who signed up first with someone else's
//! address keeps nothing once the owner verifies their own sign-up.

use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode, header},
};
use sqlx::{Postgres, Transaction};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    Accepted, AuthUser, EmailRequest, LoginRequest, RefreshRequest, RegisterRequest,
    ResetPasswordRequest, TokenRequest, TokenResponse, UserResponse, epoch_millis, password,
    tokens::{
        ACCESS_TOKEN_TTL, OpaqueToken, REFRESH_GRACE, REFRESH_TOKEN_TTL, RESET_PASSWORD_TTL,
        VERIFY_EMAIL_TTL,
    },
    validate,
};
use crate::{
    AppState,
    config::RegistrationMode,
    email::Email,
    error::{ApiError, ApiResult, Problem},
    extract::{ApiJson, ClientIp},
};

pub(super) const PURPOSE_VERIFY: &str = "verify_email";
const PURPOSE_RESET: &str = "reset_password";
const USER_AGENT_MAX: usize = 256;
/// Pending sign-ups of one address that resend-verification and
/// forgot-password send a link to (the newest).
const MAX_PENDING_LINKS: i64 = 5;

/// Create an account and email a verification link.
///
/// Answers `202` whether or not the email address already has an account; the
/// owner of a verified one gets a notice email instead. Otherwise this is a
/// new pending sign-up, even if the address has others: the first one whose
/// link is opened gets the address, the rest are deleted (`confirm_email`).
#[utoipa::path(post, path = "/api/v1/auth/register", tag = "auth", operation_id = "register",
    request_body = RegisterRequest,
    responses(
        (status = 202, description = "Verification email sent (if possible)", body = Accepted),
        (status = 403, description = "`registration_closed`", body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`username_taken`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "`rate_limited`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn register(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    ApiJson(req): ApiJson<RegisterRequest>,
) -> ApiResult<(StatusCode, Json<Accepted>)> {
    if state.config.registration == RegistrationMode::Closed {
        return Err(ApiError::RegistrationClosed);
    }
    state
        .limiter
        .check("register_ip", &ip, state.quotas.register_ip)?;

    let mut errors = Vec::new();
    validate::email(&req.email, &mut errors);
    validate::username(&req.username, &mut errors);
    validate::password(&req.password, &mut errors);
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }
    let email = validate::normalize_email(&req.email);
    let username = req.username;

    // Hash up front so every path below costs the same.
    let password_hash = password::hash(req.password).await?;

    let mut tx = state.db.begin().await?;
    let username_taken = sqlx::query_scalar!(
        "SELECT EXISTS (SELECT 1 FROM users WHERE lower(username) = lower($1)) AS \"taken!\"",
        username
    )
    .fetch_one(&mut *tx)
    .await?;
    if username_taken {
        return Err(ApiError::UsernameTaken);
    }

    lock_email(&mut tx, &email).await?;
    if let Some(owner) = verified_account(&mut tx, &email).await? {
        tx.commit().await?;
        send_account_notice(&state, email, &owner);
        return Ok((StatusCode::ACCEPTED, Json(Accepted::email_sent())));
    }

    // A pending sign-up of its own, even when the address has others: see
    // `confirm_email`.
    let inserted = sqlx::query_scalar!(
        "INSERT INTO users (email, username, password_hash) VALUES ($1, $2, $3) RETURNING id",
        email,
        username,
        password_hash
    )
    .fetch_one(&mut *tx)
    .await;
    let user_id = match inserted {
        Ok(id) => id,
        Err(sqlx::Error::Database(db)) if db.constraint() == Some("users_username_key") => {
            return Err(ApiError::UsernameTaken);
        }
        Err(err) => return Err(err.into()),
    };
    let token = issue_email_token(&mut tx, user_id, PURPOSE_VERIFY, VERIFY_EMAIL_TTL).await?;
    tx.commit().await?;
    tracing::info!(%user_id, "user registered");
    send_verification(&state, &email, &username, &token);

    Ok((StatusCode::ACCEPTED, Json(Accepted::email_sent())))
}

/// Confirm an email address with the token from the verification link.
#[utoipa::path(post, path = "/api/v1/auth/verify-email", tag = "auth", operation_id = "verify_email",
    request_body = TokenRequest,
    responses(
        (status = 204, description = "Email verified"),
        (status = 401, description = "`invalid_token` (unknown, used or expired)", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "`rate_limited`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn verify_email(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    ApiJson(req): ApiJson<TokenRequest>,
) -> ApiResult<StatusCode> {
    state
        .limiter
        .check("token_ip", &ip, state.quotas.token_ip)?;
    let mut tx = state.db.begin().await?;
    lock_token_email(&mut tx, &req.token).await?;
    let user_id = consume_email_token(&mut tx, &req.token, PURPOSE_VERIFY).await?;
    // The link came from this account's own sign-up (or a resend of it), so
    // the credentials given with that sign-up stay.
    confirm_email(&mut tx, user_id, Credentials::Keep).await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Send a new verification link to an unverified account. Always answers `202`.
#[utoipa::path(post, path = "/api/v1/auth/resend-verification", tag = "auth", operation_id = "resend_verification",
    request_body = EmailRequest,
    responses(
        (status = 202, description = "Verification email sent (if possible)", body = Accepted),
        (status = 429, description = "`rate_limited`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn resend_verification(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    ApiJson(req): ApiJson<EmailRequest>,
) -> ApiResult<(StatusCode, Json<Accepted>)> {
    let email = validate::normalize_email(&req.email);
    state
        .limiter
        .check("email_ip", &ip, state.quotas.email_ip)?;
    state
        .limiter
        .check("email_account", &email, state.quotas.email_account)?;

    let mut tx = state.db.begin().await?;
    lock_email(&mut tx, &email).await?;
    // Every pending sign-up of the address gets its own link (each email
    // names its username), so a stranger's sign-up cannot take the place of
    // the owner's. A verified address has none left.
    let pending = sqlx::query!(
        "SELECT id, username FROM users WHERE email = $1 AND email_verified_at IS NULL
         ORDER BY created_at DESC LIMIT $2",
        email,
        MAX_PENDING_LINKS
    )
    .fetch_all(&mut *tx)
    .await?;
    let mut links = Vec::with_capacity(pending.len());
    for user in pending {
        let token = issue_email_token(&mut tx, user.id, PURPOSE_VERIFY, VERIFY_EMAIL_TTL).await?;
        links.push((user.username, token));
    }
    tx.commit().await?;
    for (username, token) in links {
        send_verification(&state, &email, &username, &token);
    }
    Ok((StatusCode::ACCEPTED, Json(Accepted::email_sent())))
}

/// Sign in with email or username and password.
///
/// Unknown account and wrong password give the same `401 invalid_credentials`
/// in the same time. `403 email_not_verified` is only returned after the
/// password was checked.
#[utoipa::path(post, path = "/api/v1/auth/login", tag = "auth", operation_id = "login",
    request_body = LoginRequest,
    responses(
        (status = 200, description = "Signed in", body = TokenResponse),
        (status = 401, description = "`invalid_credentials`", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`email_not_verified`", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "`rate_limited`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn login(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    ApiJson(req): ApiJson<LoginRequest>,
) -> ApiResult<Json<TokenResponse>> {
    let identifier = req.identifier.trim().to_lowercase();
    state
        .limiter
        .check("login_ip", &ip, state.quotas.login_ip)?;
    state
        .limiter
        .check("login_account", &identifier, state.quotas.login_account)?;

    let user = if identifier.contains('@') {
        // The verified account if there is one, else the newest pending sign-up.
        sqlx::query_as!(
            UserRow,
            "SELECT id, email, username, password_hash, email_verified_at, created_at
             FROM users WHERE email = $1
             ORDER BY email_verified_at IS NULL, created_at DESC LIMIT 1",
            identifier
        )
        .fetch_optional(&state.db)
        .await?
    } else {
        sqlx::query_as!(
            UserRow,
            "SELECT id, email, username, password_hash, email_verified_at, created_at
             FROM users WHERE lower(username) = $1",
            identifier
        )
        .fetch_optional(&state.db)
        .await?
    };

    let stored = user.as_ref().and_then(|u| u.password_hash.clone());
    if !password::verify(req.password, stored).await? {
        return Err(ApiError::InvalidCredentials);
    }
    let Some(user) = user else {
        return Err(ApiError::InvalidCredentials);
    };
    if user.email_verified_at.is_none() {
        return Err(ApiError::EmailNotVerified);
    }

    Ok(Json(start_session(&state, user, &headers).await?))
}

/// Exchange a refresh token for a new access token and a new refresh token.
///
/// Refresh tokens are single-use. A client that lost the answer can repeat the
/// request with the same token for 30 seconds and gets the same new refresh
/// token. After that, presenting the token before the current one is treated as
/// theft: the whole session is revoked.
#[utoipa::path(post, path = "/api/v1/auth/refresh", tag = "auth", operation_id = "refresh_tokens",
    request_body = RefreshRequest,
    responses(
        (status = 200, description = "New token pair", body = TokenResponse),
        (status = 401, description = "`invalid_token`", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`email_not_verified`", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "`rate_limited`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn refresh(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    ApiJson(req): ApiJson<RefreshRequest>,
) -> ApiResult<Json<TokenResponse>> {
    state
        .limiter
        .check("token_ip", &ip, state.quotas.token_ip)?;
    let presented = OpaqueToken::parse(&req.refresh_token).ok_or(ApiError::InvalidToken)?;

    let mut tx = state.db.begin().await?;
    let session = sqlx::query!(
        // Only a rotation (and the start of the session) sets `last_used_at`.
        r#"SELECT user_id, token_hash, previous_token_hash, expires_at, revoked_at,
                  last_used_at > now() - make_interval(secs => $2) AS "just_rotated!"
         FROM sessions WHERE id = $1 FOR UPDATE"#,
        presented.id,
        REFRESH_GRACE.as_seconds_f64()
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::InvalidToken)?;

    let now = OffsetDateTime::now_utc();
    if session.revoked_at.is_some() || session.expires_at <= now {
        return Err(ApiError::InvalidToken);
    }
    let successor = state
        .refresh_key
        .successor(&presented)
        .map_err(ApiError::internal)?;
    let current = presented.matches(&session.token_hash);
    if !current {
        let previous = session
            .previous_token_hash
            .as_deref()
            .is_some_and(|prev| presented.matches(prev));
        if !previous {
            return Err(ApiError::InvalidToken);
        }
        // The successor is checked too: it differs after a change of the secret.
        if !session.just_rotated || !successor.matches(&session.token_hash) {
            sqlx::query!(
                "UPDATE sessions SET revoked_at = now() WHERE id = $1",
                presented.id
            )
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            tracing::warn!(session_id = %presented.id, user_id = %session.user_id,
                "refresh token reuse detected, session revoked");
            return Err(ApiError::InvalidToken);
        }
    }

    let user = sqlx::query_as!(
        UserRow,
        "SELECT id, email, username, password_hash, email_verified_at, created_at
         FROM users WHERE id = $1",
        session.user_id
    )
    .fetch_one(&mut *tx)
    .await?;
    if user.email_verified_at.is_none() {
        return Err(ApiError::EmailNotVerified);
    }

    if !current {
        // A repeat changes nothing, so repeating cannot extend the 30 seconds.
        tracing::info!(session_id = %presented.id, "refresh repeated, same token returned");
        return Ok(Json(token_response(&state, user, &successor, now)?));
    }
    sqlx::query!(
        "UPDATE sessions
         SET previous_token_hash = token_hash, token_hash = $2, last_used_at = now(), expires_at = $3
         WHERE id = $1",
        presented.id,
        successor.hash(),
        now + REFRESH_TOKEN_TTL
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok(Json(token_response(&state, user, &successor, now)?))
}

/// Revoke the session that owns this refresh token. Always answers `204`.
#[utoipa::path(post, path = "/api/v1/auth/logout", tag = "auth", operation_id = "logout",
    request_body = RefreshRequest,
    responses(
        (status = 204, description = "Signed out"),
        (status = 429, description = "`rate_limited`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn logout(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    ApiJson(req): ApiJson<RefreshRequest>,
) -> ApiResult<StatusCode> {
    state
        .limiter
        .check("token_ip", &ip, state.quotas.token_ip)?;
    let Some(presented) = OpaqueToken::parse(&req.refresh_token) else {
        return Ok(StatusCode::NO_CONTENT);
    };
    let session = sqlx::query!(
        "SELECT token_hash FROM sessions WHERE id = $1 AND revoked_at IS NULL",
        presented.id
    )
    .fetch_optional(&state.db)
    .await?;
    if session.is_some_and(|s| presented.matches(&s.token_hash)) {
        sqlx::query!(
            "UPDATE sessions SET revoked_at = now() WHERE id = $1",
            presented.id
        )
        .execute(&state.db)
        .await?;
        tracing::info!(session_id = %presented.id, "logout");
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Email a password-reset link. Always answers `202`.
#[utoipa::path(post, path = "/api/v1/auth/forgot-password", tag = "auth", operation_id = "forgot_password",
    request_body = EmailRequest,
    responses(
        (status = 202, description = "Reset email sent (if possible)", body = Accepted),
        (status = 429, description = "`rate_limited`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn forgot_password(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    ApiJson(req): ApiJson<EmailRequest>,
) -> ApiResult<(StatusCode, Json<Accepted>)> {
    let email = validate::normalize_email(&req.email);
    state
        .limiter
        .check("email_ip", &ip, state.quotas.email_ip)?;
    state
        .limiter
        .check("email_account", &email, state.quotas.email_account)?;

    let mut tx = state.db.begin().await?;
    lock_email(&mut tx, &email).await?;
    // The verified account, or else every pending sign-up of the address (a
    // reset link verifies it, keeping only the new password).
    let accounts = sqlx::query!(
        "SELECT id, username, email_verified_at IS NOT NULL AS \"verified!\" FROM users
         WHERE email = $1 ORDER BY email_verified_at IS NULL, created_at DESC LIMIT $2",
        email,
        MAX_PENDING_LINKS
    )
    .fetch_all(&mut *tx)
    .await?;
    let verified = accounts.first().is_some_and(|a| a.verified);
    let mut links = Vec::with_capacity(accounts.len());
    for user in accounts.into_iter().filter(|a| a.verified == verified) {
        let token = issue_email_token(&mut tx, user.id, PURPOSE_RESET, RESET_PASSWORD_TTL).await?;
        links.push((user.username, token));
    }
    tx.commit().await?;
    for (username, token) in links {
        state.mailer.send_in_background(Email {
            to: email.clone(),
            subject: "Candela: reset your password".into(),
            body: format!(
                "Hi {username},\n\nUse this link to choose a new password (valid for 1 hour):\n{}\n\n\
                 If you didn't ask for this, you can ignore this email; your password stays the same.",
                state.config.link(&format!("/reset-password#token={}", token.encode())),
            ),
        });
    }
    Ok((StatusCode::ACCEPTED, Json(Accepted::email_sent())))
}

/// Set a new password with the token from the reset link.
///
/// Signs out every session of the account. On a pending sign-up it also
/// verifies the email (the link proved ownership of the address), deleting
/// the sign-up's passkeys and the address's other pending sign-ups.
#[utoipa::path(post, path = "/api/v1/auth/reset-password", tag = "auth", operation_id = "reset_password",
    request_body = ResetPasswordRequest,
    responses(
        (status = 204, description = "Password changed; all sessions revoked"),
        (status = 401, description = "`invalid_token` (unknown, used or expired)", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "`rate_limited`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn reset_password(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    ApiJson(req): ApiJson<ResetPasswordRequest>,
) -> ApiResult<StatusCode> {
    state
        .limiter
        .check("token_ip", &ip, state.quotas.token_ip)?;
    let mut errors = Vec::new();
    validate::password(&req.password, &mut errors);
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }
    let password_hash = password::hash(req.password).await?;

    let mut tx = state.db.begin().await?;
    lock_token_email(&mut tx, &req.token).await?;
    let user_id = consume_email_token(&mut tx, &req.token, PURPOSE_RESET).await?;
    // On a pending sign-up the link verifies the address, but the reset was
    // not part of the sign-up: only the password set here is trusted.
    confirm_email(&mut tx, user_id, Credentials::Drop).await?;
    sqlx::query!(
        "UPDATE users SET password_hash = $2, updated_at = now() WHERE id = $1",
        user_id,
        password_hash
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE sessions SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL",
        user_id
    )
    .execute(&mut *tx)
    .await?;
    // Other outstanding reset links die with the old password.
    sqlx::query!(
        "UPDATE email_tokens SET used_at = now()
         WHERE user_id = $1 AND purpose = $2 AND used_at IS NULL",
        user_id,
        PURPOSE_RESET
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    tracing::info!(%user_id, "password reset, all sessions revoked");
    Ok(StatusCode::NO_CONTENT)
}

/// The signed-in user.
#[utoipa::path(get, path = "/api/v1/auth/me", tag = "auth", operation_id = "get_current_user",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Current user", body = UserResponse),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn me(State(state): State<AppState>, auth: AuthUser) -> ApiResult<Json<UserResponse>> {
    let user = sqlx::query_as!(
        UserRow,
        "SELECT id, email, username, password_hash, email_verified_at, created_at
         FROM users WHERE id = $1",
        auth.user_id
    )
    .fetch_optional(&state.db)
    .await?
    .ok_or(ApiError::Unauthorized)?;
    Ok(Json(user.into()))
}

// ---- helpers ----

pub(super) struct UserRow {
    pub id: Uuid,
    pub email: String,
    pub username: String,
    /// `None` for passwordless (passkey-only) accounts.
    pub password_hash: Option<String>,
    pub email_verified_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

impl From<UserRow> for UserResponse {
    fn from(u: UserRow) -> Self {
        Self {
            id: u.id,
            email: u.email,
            username: u.username,
            email_verified: u.email_verified_at.is_some(),
            has_password: u.password_hash.is_some(),
            created_at: epoch_millis(u.created_at),
        }
    }
}

/// Opens a login session (one per device) and issues its token pair.
pub(super) async fn start_session(
    state: &AppState,
    user: UserRow,
    headers: &HeaderMap,
) -> ApiResult<TokenResponse> {
    let user_agent = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|ua| ua.chars().take(USER_AGENT_MAX).collect::<String>());
    let session_id = Uuid::new_v4();
    let refresh = OpaqueToken::generate(session_id).map_err(ApiError::internal)?;
    let now = OffsetDateTime::now_utc();
    sqlx::query!(
        "INSERT INTO sessions (id, user_id, token_hash, user_agent, expires_at)
         VALUES ($1, $2, $3, $4, $5)",
        session_id,
        user.id,
        refresh.hash(),
        user_agent,
        now + REFRESH_TOKEN_TTL
    )
    .execute(&state.db)
    .await?;
    tracing::info!(user_id = %user.id, %session_id, "login");
    token_response(state, user, &refresh, now)
}

fn token_response(
    state: &AppState,
    user: UserRow,
    refresh: &OpaqueToken,
    now: OffsetDateTime,
) -> ApiResult<TokenResponse> {
    let access_token = state
        .jwt
        .issue(user.id, refresh.id, now)
        .map_err(ApiError::internal)?;
    Ok(TokenResponse {
        access_token,
        token_type: "Bearer".into(),
        expires_in: ACCESS_TOKEN_TTL.whole_seconds(),
        refresh_token: refresh.encode(),
        refresh_expires_in: REFRESH_TOKEN_TTL.whole_seconds(),
        user: user.into(),
    })
}

/// The username of the verified account that owns `email`, if any. Pending
/// (unverified) sign-ups do not own an address.
pub(super) async fn verified_account(
    tx: &mut Transaction<'_, Postgres>,
    email: &str,
) -> ApiResult<Option<String>> {
    Ok(sqlx::query_scalar!(
        "SELECT username FROM users WHERE email = $1 AND email_verified_at IS NOT NULL",
        email
    )
    .fetch_optional(&mut **tx)
    .await?)
}

/// Tells the owner of `email` that someone tried to sign up with it.
pub(super) fn send_account_notice(state: &AppState, email: String, username: &str) {
    state.mailer.send_in_background(Email {
        to: email,
        subject: "Candela: sign-up attempt".into(),
        body: format!(
            "Someone tried to create a Candela account with this email address, \
             but you already have one (username: {username}).\n\n\
             Sign in: {}\n\
             Forgot your password? {}\n\n\
             If this wasn't you, you can ignore this email.",
            state.config.link("/login"),
            state.config.link("/forgot-password"),
        ),
    });
}

/// Serialises everything that creates, verifies or emails the accounts of
/// one address until the transaction ends: sign-ups, verification, resend
/// and forgot-password.
pub(super) async fn lock_email(tx: &mut Transaction<'_, Postgres>, email: &str) -> ApiResult<()> {
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtextextended('candela/email/' || $1, 0))",
        email
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// [`lock_email`] for the address of the account an email token belongs to.
/// Taken before the token row is locked, so that two links of one address
/// never wait on each other in opposite order. An unknown token takes no
/// lock (consuming it fails anyway).
async fn lock_token_email(tx: &mut Transaction<'_, Postgres>, raw: &str) -> ApiResult<()> {
    let Some(presented) = OpaqueToken::parse(raw) else {
        return Ok(());
    };
    let email = sqlx::query_scalar!(
        "SELECT u.email FROM email_tokens t JOIN users u ON u.id = t.user_id WHERE t.id = $1",
        presented.id
    )
    .fetch_optional(&mut **tx)
    .await?;
    if let Some(email) = email {
        lock_email(tx, &email).await?;
    }
    Ok(())
}

/// What [`confirm_email`] does with the credentials a pending sign-up has.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Credentials {
    /// The link was issued for this sign-up (verify-email): its password
    /// and passkey were given together with the address it proved.
    Keep,
    /// The link was issued later (reset-password): nothing shows that the
    /// sign-up's passkeys came from the owner of the address. The caller
    /// replaces the password.
    Drop,
}

/// Marks `user_id`'s email address as verified, the moment it becomes the
/// account's: every other pending sign-up of the address is deleted (with
/// its credentials and links), so whatever a stranger set up before the
/// owner proved the address is gone. A no-op when already verified. Call
/// with the address locked ([`lock_token_email`]).
async fn confirm_email(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
    credentials: Credentials,
) -> ApiResult<()> {
    let user = sqlx::query!(
        "SELECT email, email_verified_at FROM users WHERE id = $1 FOR UPDATE",
        user_id
    )
    .fetch_one(&mut **tx)
    .await?;
    if user.email_verified_at.is_some() {
        return Ok(());
    }
    let updated = sqlx::query!(
        "UPDATE users SET email_verified_at = now(), updated_at = now() WHERE id = $1",
        user_id
    )
    .execute(&mut **tx)
    .await;
    match updated {
        Ok(_) => {}
        // Another account verified the address first (only without the
        // address lock; this pending sign-up is then stale).
        Err(sqlx::Error::Database(db)) if db.constraint() == Some("users_verified_email_key") => {
            return Err(ApiError::InvalidToken);
        }
        Err(err) => return Err(err.into()),
    }
    let dropped = sqlx::query!(
        "DELETE FROM users WHERE email = $1 AND email_verified_at IS NULL AND id <> $2",
        user.email,
        user_id
    )
    .execute(&mut **tx)
    .await?
    .rows_affected();
    let passkeys = if credentials == Credentials::Drop {
        sqlx::query!("DELETE FROM passkeys WHERE user_id = $1", user_id)
            .execute(&mut **tx)
            .await?
            .rows_affected()
    } else {
        0
    };
    // Resent links of this account are no longer needed.
    sqlx::query!(
        "UPDATE email_tokens SET used_at = now()
         WHERE user_id = $1 AND purpose = $2 AND used_at IS NULL",
        user_id,
        PURPOSE_VERIFY
    )
    .execute(&mut **tx)
    .await?;
    tracing::info!(%user_id, other_signups_dropped = dropped, passkeys_dropped = passkeys,
        "email verified");
    Ok(())
}

/// Replaces any unused token of `purpose` for the user with a new one.
pub(super) async fn issue_email_token(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
    purpose: &str,
    ttl: time::Duration,
) -> ApiResult<OpaqueToken> {
    sqlx::query!(
        "DELETE FROM email_tokens WHERE user_id = $1 AND purpose = $2 AND used_at IS NULL",
        user_id,
        purpose
    )
    .execute(&mut **tx)
    .await?;
    let token = OpaqueToken::generate(Uuid::new_v4()).map_err(ApiError::internal)?;
    sqlx::query!(
        "INSERT INTO email_tokens (id, user_id, purpose, token_hash, expires_at)
         VALUES ($1, $2, $3, $4, $5)",
        token.id,
        user_id,
        purpose,
        token.hash(),
        OffsetDateTime::now_utc() + ttl
    )
    .execute(&mut **tx)
    .await?;
    Ok(token)
}

/// Validates and burns a one-time email token; returns its user id.
async fn consume_email_token(
    tx: &mut Transaction<'_, Postgres>,
    raw: &str,
    purpose: &str,
) -> ApiResult<Uuid> {
    let presented = OpaqueToken::parse(raw).ok_or(ApiError::InvalidToken)?;
    let row = sqlx::query!(
        "SELECT user_id, token_hash FROM email_tokens
         WHERE id = $1 AND purpose = $2 AND used_at IS NULL AND expires_at > now()
         FOR UPDATE",
        presented.id,
        purpose
    )
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(ApiError::InvalidToken)?;
    if !presented.matches(&row.token_hash) {
        return Err(ApiError::InvalidToken);
    }
    sqlx::query!(
        "UPDATE email_tokens SET used_at = now() WHERE id = $1",
        presented.id
    )
    .execute(&mut **tx)
    .await?;
    Ok(row.user_id)
}

pub(super) fn send_verification(
    state: &AppState,
    email: &str,
    username: &str,
    token: &OpaqueToken,
) {
    state.mailer.send_in_background(Email {
        to: email.to_owned(),
        subject: "Candela: confirm your email address".into(),
        body: format!(
            "Hi {username},\n\nConfirm your email address to finish creating your Candela account \
             (link valid for 24 hours):\n{}\n\n\
             If you didn't create an account, you can ignore this email.",
            state
                .config
                .link(&format!("/verify-email#token={}", token.encode())),
        ),
    });
}
