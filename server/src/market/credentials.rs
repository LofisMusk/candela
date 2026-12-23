//! Users' own provider API keys: `/api/v1/providers/*`.
//!
//! Keys are encrypted before they reach the database ([`super::crypto`]) and
//! never leave the server again: responses carry a masked key id only.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    crypto::{Sealed, SecretBox},
    providers::{self, Credentials, KeyEnvironment, KeyKind, ProviderInfo, Purpose},
};
use crate::{
    AppState,
    auth::{AuthUser, epoch_millis},
    calendar::Failure,
    error::{ApiError, ApiResult, FieldError, Problem},
    extract::ApiJson,
    rate_limit::Quota,
};

const KEY_ID_MAX: usize = 256;
const SECRET_MAX: usize = 1024;
/// Saves that ask the provider whether it accepts the key, per user.
const CHECKS: Quota = Quota::new(5, std::time::Duration::from_secs(30));

/// A provider as shown in Settings → Data providers.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct ProviderEntry {
    /// Symbol prefix, e.g. `ALPACA`.
    #[schema(example = "ALPACA")]
    pub id: String,
    #[schema(example = "Alpaca")]
    pub name: String,
    /// What its data is used for.
    pub purpose: Purpose,
    /// Data from this provider can be requested.
    pub available: bool,
    /// The user can store API keys for it.
    pub accepts_keys: bool,
    /// Data needs the user's own keys (without them, `ALPACA:` symbols fall back to Yahoo).
    pub requires_keys: bool,
    /// Whether it wants a key id and a secret, or one API key (`secret`).
    pub key_kind: KeyKind,
    /// Where to make a key, if we know.
    pub key_url: Option<String>,
    /// The user's stored keys, masked; `null` if none.
    pub credentials: Option<CredentialsInfo>,
}

/// Stored keys, masked. The secret is never returned.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CredentialsInfo {
    #[schema(example = "ALPACA")]
    pub provider: String,
    /// Start and end of the key id, e.g. `PKAB…7Q2X`; for a single API key
    /// only its end.
    #[schema(example = "PKAB…7Q2X")]
    pub key_hint: String,
    pub environment: KeyEnvironment,
    /// Unix epoch milliseconds (UTC).
    pub updated_at: i64,
}

/// New keys for a provider; replaces any stored ones.
#[derive(Debug, Deserialize, ToSchema)]
pub struct SaveCredentialsRequest {
    /// API key id (Alpaca: `APCA-API-KEY-ID`). Leave it out for providers with
    /// `key_kind: "single"`.
    #[serde(default)]
    pub key_id: String,
    /// API secret (Alpaca: `APCA-API-SECRET-KEY`), or the only key (Finnhub).
    pub secret: String,
    /// Alpaca only: `paper` or `live` keys. Default `live`.
    #[serde(default)]
    pub environment: Option<KeyEnvironment>,
}

fn provider_from_path(raw: &str) -> ApiResult<&'static ProviderInfo> {
    let info = providers::info(raw).ok_or(ApiError::NotFound)?;
    if !info.accepts_keys {
        return Err(ApiError::Validation(vec![FieldError {
            field: "provider",
            message: format!("{} does not use API keys", info.name),
        }]));
    }
    Ok(info)
}

/// Loads and decrypts a user's keys. Undecryptable rows (the server key
/// changed) count as missing and are logged.
pub async fn load(
    db: &PgPool,
    secrets: &SecretBox,
    user: Uuid,
    provider: &str,
) -> ApiResult<Option<(Credentials, KeyEnvironment)>> {
    let Some(row) = sqlx::query!(
        "SELECT nonce, ciphertext, environment FROM provider_credentials
         WHERE user_id = $1 AND provider = $2",
        user,
        provider,
    )
    .fetch_optional(db)
    .await?
    else {
        return Ok(None);
    };
    let sealed = Sealed {
        nonce: row.nonce,
        ciphertext: row.ciphertext,
    };
    let creds = secrets
        .open(user, provider, &sealed)
        .ok()
        .and_then(|plain| serde_json::from_slice::<Credentials>(&plain).ok());
    match creds {
        Some(creds) => Ok(Some((creds, KeyEnvironment::parse(&row.environment)))),
        None => {
            tracing::warn!(%user, provider, "stored provider keys cannot be decrypted; ignoring them");
            Ok(None)
        }
    }
}

/// List providers and the caller's stored keys (masked).
#[utoipa::path(get, path = "/api/v1/providers", tag = "market", operation_id = "list_providers",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Every provider, in display order", body = [ProviderEntry]),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn list_providers(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<Vec<ProviderEntry>>> {
    let rows = sqlx::query!(
        "SELECT provider, key_hint, environment, updated_at FROM provider_credentials
         WHERE user_id = $1",
        user.user_id,
    )
    .fetch_all(&state.db)
    .await?;
    let entries = providers::PROVIDERS
        .iter()
        .map(|p| ProviderEntry {
            id: p.id.to_owned(),
            name: p.name.to_owned(),
            available: p.available
                && (p.id != providers::DATABENTO || state.market.databento.is_some()),
            accepts_keys: p.accepts_keys,
            requires_keys: p.requires_keys,
            purpose: p.purpose,
            key_kind: p.key_kind,
            key_url: p.key_url.map(str::to_owned),
            credentials: rows
                .iter()
                .find(|r| r.provider == p.id)
                .map(|r| CredentialsInfo {
                    provider: p.id.to_owned(),
                    key_hint: r.key_hint.clone(),
                    environment: KeyEnvironment::parse(&r.environment),
                    updated_at: epoch_millis(r.updated_at),
                }),
        })
        .collect();
    Ok(Json(entries))
}

/// The caller's stored keys for one provider (masked).
#[utoipa::path(get, path = "/api/v1/providers/{provider}/credentials", tag = "market", operation_id = "get_provider_credentials",
    security(("bearer" = [])),
    params(("provider" = String, Path, description = "Provider id, e.g. `ALPACA`")),
    responses(
        (status = 200, description = "Stored keys, masked", body = CredentialsInfo),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`: unknown provider or no keys stored", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`: the provider takes no keys", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn get(
    State(state): State<AppState>,
    user: AuthUser,
    Path(provider): Path<String>,
) -> ApiResult<Json<CredentialsInfo>> {
    let info = provider_from_path(&provider)?;
    let row = sqlx::query!(
        "SELECT key_hint, environment, updated_at FROM provider_credentials
         WHERE user_id = $1 AND provider = $2",
        user.user_id,
        info.id,
    )
    .fetch_optional(&state.db)
    .await?
    .ok_or(ApiError::NotFound)?;
    Ok(Json(CredentialsInfo {
        provider: info.id.to_owned(),
        key_hint: row.key_hint,
        environment: KeyEnvironment::parse(&row.environment),
        updated_at: epoch_millis(row.updated_at),
    }))
}

/// Store (or replace) the caller's keys for one provider.
///
/// Streams that used the previous keys are closed (subscribers get a
/// `closed` status and resubscribe). A Finnhub key is tried before it is stored:
/// one that Finnhub refuses is `422`, and nothing is stored while Finnhub cannot
/// be asked.
#[utoipa::path(put, path = "/api/v1/providers/{provider}/credentials", tag = "market", operation_id = "save_provider_credentials",
    security(("bearer" = [])),
    params(("provider" = String, Path, description = "Provider id, e.g. `ALPACA`")),
    request_body = SaveCredentialsRequest,
    responses(
        (status = 200, description = "Saved; masked view", body = CredentialsInfo),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`: unknown provider", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`, also when the provider refuses the key", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "`rate_limited`: too many keys tried", body = Problem, content_type = "application/problem+json"),
        (status = 502, description = "`provider_error`: the key could not be checked", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn save(
    State(state): State<AppState>,
    user: AuthUser,
    Path(provider): Path<String>,
    ApiJson(req): ApiJson<SaveCredentialsRequest>,
) -> ApiResult<Json<CredentialsInfo>> {
    let info = provider_from_path(&provider)?;
    let key_id = req.key_id.trim().to_owned();
    let secret = req.secret.trim().to_owned();
    let mut errors = Vec::new();
    match info.key_kind {
        KeyKind::Pair => check_key("key_id", &key_id, KEY_ID_MAX, &mut errors),
        KeyKind::Single if !key_id.is_empty() => errors.push(FieldError {
            field: "key_id",
            message: format!("{} has a single key: send it as secret", info.name),
        }),
        KeyKind::Single => {}
    }
    check_key("secret", &secret, SECRET_MAX, &mut errors);
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }
    let environment = if info.id == providers::ALPACA {
        req.environment.unwrap_or_default()
    } else {
        KeyEnvironment::Live
    };

    if info.id == providers::FINNHUB {
        try_finnhub(&state, user.user_id, &secret).await?;
    }

    let key_hint = match info.key_kind {
        KeyKind::Pair => providers::key_hint(&key_id),
        KeyKind::Single => providers::secret_hint(&secret),
    };
    let plain = serde_json::to_vec(&Credentials { key_id, secret }).map_err(ApiError::internal)?;
    let sealed = state
        .market
        .secrets()
        .seal(user.user_id, info.id, &plain)
        .map_err(ApiError::internal)?;
    let updated_at = sqlx::query_scalar!(
        "INSERT INTO provider_credentials (user_id, provider, environment, nonce, ciphertext, key_hint)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (user_id, provider) DO UPDATE SET
             environment = EXCLUDED.environment, nonce = EXCLUDED.nonce,
             ciphertext = EXCLUDED.ciphertext, key_hint = EXCLUDED.key_hint, updated_at = now()
         RETURNING updated_at",
        user.user_id,
        info.id,
        environment.as_str(),
        sealed.nonce,
        sealed.ciphertext,
        key_hint,
    )
    .fetch_one(&state.db)
    .await?;
    forget(&state, user.user_id, info);
    Ok(Json(CredentialsInfo {
        provider: info.id.to_owned(),
        key_hint,
        environment,
        updated_at: epoch_millis(updated_at),
    }))
}

/// Delete the caller's keys for one provider. Idempotent.
#[utoipa::path(delete, path = "/api/v1/providers/{provider}/credentials", tag = "market", operation_id = "delete_provider_credentials",
    security(("bearer" = [])),
    params(("provider" = String, Path, description = "Provider id, e.g. `ALPACA`")),
    responses(
        (status = 204, description = "Deleted (or there were none)"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`not_found`: unknown provider", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`: the provider takes no keys", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn delete(
    State(state): State<AppState>,
    user: AuthUser,
    Path(provider): Path<String>,
) -> ApiResult<StatusCode> {
    let info = provider_from_path(&provider)?;
    sqlx::query!(
        "DELETE FROM provider_credentials WHERE user_id = $1 AND provider = $2",
        user.user_id,
        info.id,
    )
    .execute(&state.db)
    .await?;
    forget(&state, user.user_id, info);
    Ok(StatusCode::NO_CONTENT)
}

/// Drops what was built or fetched with the previous keys.
fn forget(state: &AppState, user: Uuid, info: &ProviderInfo) {
    match info.purpose {
        Purpose::MarketData => state.market.invalidate(user, info.id),
        Purpose::Earnings => state.calendar.finnhub.forget(user),
    }
}

/// Refuses a key that Finnhub does not accept.
async fn try_finnhub(state: &AppState, user: Uuid, key: &str) -> ApiResult<()> {
    state
        .limiter
        .check("finnhub_key", &user.to_string(), CHECKS)?;
    match state.calendar.finnhub.check(key).await {
        // Finnhub limits only keys it knows.
        Ok(()) | Err(Failure::RateLimited(_)) => Ok(()),
        Err(Failure::Rejected) => Err(ApiError::Validation(vec![FieldError {
            field: "secret",
            message: "Finnhub does not accept this key".into(),
        }])),
        Err(Failure::Unavailable) => Err(ApiError::Provider(
            "Finnhub does not answer, so the key could not be checked; try again later".into(),
        )),
    }
}

fn check_key(field: &'static str, value: &str, max: usize, errors: &mut Vec<FieldError>) {
    if value.is_empty() {
        errors.push(FieldError {
            field,
            message: "must not be empty".into(),
        });
    } else if value.len() > max {
        errors.push(FieldError {
            field,
            message: format!("must be at most {max} characters"),
        });
    } else if value.chars().any(|c| c.is_control() || c.is_whitespace()) {
        errors.push(FieldError {
            field,
            message: "must not contain spaces or control characters".into(),
        });
    }
}
