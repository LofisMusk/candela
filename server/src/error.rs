//! API errors rendered as RFC 9457 problem documents (`application/problem+json`).
//!
//! Clients branch on the stable machine-readable `code`; `title` is for humans.

use axum::{
    Json,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Serialize;
use utoipa::ToSchema;

/// Problem document returned for every non-2xx response.
#[derive(Debug, Serialize, ToSchema)]
#[schema(example = json!({
    "type": "about:blank",
    "title": "Invalid email/username or password",
    "status": 401,
    "code": "invalid_credentials"
}))]
pub struct Problem {
    /// Always `about:blank`.
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub title: String,
    pub status: u16,
    /// Stable error code, see [`ApiError::code`].
    pub code: &'static str,
    /// Human-readable explanation specific to this occurrence, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The data provider that failed (`YAHOO`), for the `provider_…` codes
    /// when the server knows which one it was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<&'static str>,
    /// Field-level details for `validation_failed`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<FieldError>,
}

/// One invalid request field.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FieldError {
    pub field: &'static str,
    pub message: String,
}

/// `Retry-After` for `provider_rate_limited`.
const PROVIDER_RETRY_AFTER_SECS: u64 = 30;

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("Request validation failed")]
    Validation(Vec<FieldError>),
    #[error("Malformed request body")]
    BadRequest,
    #[error("Invalid email/username or password")]
    InvalidCredentials,
    #[error("Missing or invalid access token")]
    Unauthorized,
    #[error("Invalid or expired token")]
    InvalidToken,
    #[error("Email address is not verified")]
    EmailNotVerified,
    #[error("Registration is closed on this server")]
    RegistrationClosed,
    #[error("Username is already taken")]
    UsernameTaken,
    #[error("Too many requests, try again later")]
    RateLimited { retry_after_secs: u64 },
    #[error("Not found")]
    NotFound,
    #[error("Unknown symbol")]
    UnknownSymbol,
    #[error("The data provider cannot serve this request")]
    Unsupported(String),
    #[error("The data provider rejected your API key")]
    ProviderUnauthorized,
    #[error("The data provider is rate limiting this server, try again later")]
    ProviderRateLimited,
    #[error("The data provider failed")]
    Provider(String),
    /// One of the three above, with the id of the provider it came from.
    #[error("{error}")]
    ByProvider {
        provider: &'static str,
        error: Box<ApiError>,
    },
    /// Buying this history from Databento would exceed the server's monthly
    /// budget (`CANDELA_DATABENTO_MONTHLY_BUDGET_USD`).
    #[error("Databento budget for this month used up")]
    DatabentoBudgetExceeded(String),
    /// The caller may not use this endpoint (e.g. not in `CANDELA_ADMINS`).
    #[error("You may not do this")]
    Forbidden,
    #[error("This name is already in use")]
    NameTaken,
    #[error("Limit reached")]
    LimitReached(String),
    #[error("Insufficient funds")]
    InsufficientFunds,
    #[error("Order rejected")]
    OrderRejected(String),
    #[error("The file is too large")]
    TooLarge(String),
    #[error("Unsupported file type")]
    UnsupportedType(String),
    #[error("Storage quota exceeded")]
    QuotaExceeded(String),
    /// Optimistic concurrency: `If-Match` names an older version. `current`
    /// is sent back as the `ETag` header.
    #[error("The resource was changed by someone else")]
    VersionConflict { current: i64 },
    /// A conditional write was sent without `If-Match`.
    #[error("This request needs an If-Match header")]
    PreconditionRequired,
    /// A passkey ceremony's `challenge_id` is unknown, used or expired.
    #[error("The passkey request expired, start again")]
    ChallengeExpired,
    /// The authenticator's registration response failed verification.
    #[error("The passkey could not be verified")]
    PasskeyRejected,
    #[error("This passkey is already registered")]
    PasskeyExists,
    /// Deleting the account's only way to sign in.
    #[error("This is the account's last sign-in method")]
    LastCredential,
    /// `CANDELA_PUBLIC_URL` cannot be a WebAuthn relying party (e.g. an IP address).
    #[error("Passkeys are not available on this server")]
    PasskeysUnavailable,
    /// A WebSocket handshake from a web page whose origin is neither the
    /// server's own nor in `CANDELA_CORS_ORIGINS`.
    #[error("This origin may not connect to this server")]
    OriginNotAllowed,
    /// A native sign-in code is unknown, used or expired, or the PKCE
    /// `code_verifier` does not match its challenge.
    #[error("The sign-in code is invalid or expired")]
    InvalidGrant,
    #[error("Internal server error")]
    Internal(#[source] anyhow::Error),
}

impl ApiError {
    pub fn status(&self) -> StatusCode {
        match self {
            Self::Validation(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::BadRequest => StatusCode::BAD_REQUEST,
            Self::InvalidCredentials | Self::Unauthorized | Self::InvalidToken => {
                StatusCode::UNAUTHORIZED
            }
            Self::EmailNotVerified
            | Self::RegistrationClosed
            | Self::OriginNotAllowed
            | Self::Forbidden => StatusCode::FORBIDDEN,
            Self::UsernameTaken | Self::NameTaken | Self::PasskeyExists | Self::LastCredential => {
                StatusCode::CONFLICT
            }
            Self::ChallengeExpired | Self::PasskeyRejected | Self::InvalidGrant => {
                StatusCode::BAD_REQUEST
            }
            Self::PasskeysUnavailable => StatusCode::SERVICE_UNAVAILABLE,
            Self::LimitReached(_) | Self::InsufficientFunds | Self::OrderRejected(_) => {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            Self::TooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            Self::UnsupportedType(_) => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::QuotaExceeded(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::VersionConflict { .. } => StatusCode::PRECONDITION_FAILED,
            Self::PreconditionRequired => StatusCode::PRECONDITION_REQUIRED,
            Self::RateLimited { .. } => StatusCode::TOO_MANY_REQUESTS,
            Self::NotFound | Self::UnknownSymbol => StatusCode::NOT_FOUND,
            Self::Unsupported(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::ProviderUnauthorized => StatusCode::FORBIDDEN,
            Self::ProviderRateLimited => StatusCode::SERVICE_UNAVAILABLE,
            Self::Provider(_) => StatusCode::BAD_GATEWAY,
            Self::ByProvider { error, .. } => error.status(),
            Self::DatabentoBudgetExceeded(_) => StatusCode::PAYMENT_REQUIRED,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// Stable machine-readable code. Part of the API contract.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Validation(_) => "validation_failed",
            Self::BadRequest => "bad_request",
            Self::InvalidCredentials => "invalid_credentials",
            Self::Unauthorized => "unauthorized",
            Self::InvalidToken => "invalid_token",
            Self::EmailNotVerified => "email_not_verified",
            Self::RegistrationClosed => "registration_closed",
            Self::UsernameTaken => "username_taken",
            Self::RateLimited { .. } => "rate_limited",
            Self::NotFound => "not_found",
            Self::UnknownSymbol => "unknown_symbol",
            Self::Unsupported(_) => "unsupported",
            Self::ProviderUnauthorized => "provider_unauthorized",
            Self::ProviderRateLimited => "provider_rate_limited",
            Self::Provider(_) => "provider_error",
            Self::ByProvider { error, .. } => error.code(),
            Self::DatabentoBudgetExceeded(_) => "databento_budget_exceeded",
            Self::Forbidden => "forbidden",
            Self::NameTaken => "name_taken",
            Self::LimitReached(_) => "limit_reached",
            Self::InsufficientFunds => "insufficient_funds",
            Self::OrderRejected(_) => "order_rejected",
            Self::TooLarge(_) => "too_large",
            Self::UnsupportedType(_) => "unsupported_type",
            Self::QuotaExceeded(_) => "quota_exceeded",
            Self::VersionConflict { .. } => "version_conflict",
            Self::PreconditionRequired => "precondition_required",
            Self::ChallengeExpired => "challenge_expired",
            Self::PasskeyRejected => "passkey_rejected",
            Self::PasskeyExists => "passkey_exists",
            Self::LastCredential => "last_credential",
            Self::PasskeysUnavailable => "passkeys_unavailable",
            Self::InvalidGrant => "invalid_grant",
            Self::OriginNotAllowed => "origin_not_allowed",
            Self::Internal(_) => "internal",
        }
    }

    pub fn internal(err: impl Into<anyhow::Error>) -> Self {
        Self::Internal(err.into())
    }

    /// Occurrence-specific explanation sent as the problem's `detail`.
    pub fn detail(&self) -> Option<String> {
        match self {
            Self::Unsupported(msg)
            | Self::Provider(msg)
            | Self::DatabentoBudgetExceeded(msg)
            | Self::LimitReached(msg)
            | Self::OrderRejected(msg)
            | Self::TooLarge(msg)
            | Self::UnsupportedType(msg)
            | Self::QuotaExceeded(msg) => Some(msg.clone()),
            Self::ByProvider { error, .. } => error.detail(),
            Self::LastCredential => {
                Some("add another passkey or set a password (reset-password email) first".into())
            }
            Self::VersionConflict { current } => Some(format!(
                "the current version is {current}; fetch it, merge your changes and retry"
            )),
            _ => None,
        }
    }

    /// Names the provider in errors that are its fault; others stay as they are.
    pub fn from_provider(self, provider: &'static str) -> Self {
        match self {
            Self::Provider(_) | Self::ProviderRateLimited | Self::ProviderUnauthorized => {
                Self::ByProvider {
                    provider,
                    error: Box::new(self),
                }
            }
            other => other,
        }
    }

    /// Seconds a client should wait before retrying, if known.
    pub fn retry_after(&self) -> Option<u64> {
        match self {
            Self::RateLimited { retry_after_secs } => Some(*retry_after_secs),
            Self::ProviderRateLimited => Some(PROVIDER_RETRY_AFTER_SECS),
            Self::ByProvider { error, .. } => error.retry_after(),
            _ => None,
        }
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(err: sqlx::Error) -> Self {
        Self::internal(err)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match &self {
            Self::Internal(err) => tracing::error!(error = %format!("{err:#}"), "internal error"),
            Self::Provider(msg) => tracing::warn!(error = %msg, "market data provider failed"),
            Self::ByProvider { provider, error } => {
                tracing::warn!(provider, error = ?error, "market data provider failed");
            }
            _ => {}
        }
        let status = self.status();
        let problem = Problem {
            kind: "about:blank",
            title: self.to_string(),
            status: status.as_u16(),
            code: self.code(),
            detail: self.detail(),
            provider: match &self {
                Self::ByProvider { provider, .. } => Some(*provider),
                _ => None,
            },
            errors: match &self {
                Self::Validation(errors) => errors.clone(),
                _ => Vec::new(),
            },
        };
        let mut res = (status, Json(problem)).into_response();
        res.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/problem+json"),
        );
        if let Self::VersionConflict { current } = &self
            && let Ok(v) = HeaderValue::from_str(&format!("\"{current}\""))
        {
            res.headers_mut().insert(header::ETAG, v);
        }
        if let Some(secs) = self.retry_after()
            && let Ok(v) = HeaderValue::from_str(&secs.to_string())
        {
            res.headers_mut().insert(header::RETRY_AFTER, v);
        }
        res
    }
}

pub type ApiResult<T> = Result<T, ApiError>;
