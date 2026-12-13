//! Accounts and authentication: `/api/v1/auth/*`.
//!
//! Flow: register → verify email (link) → login → short-lived JWT access token
//! plus rotating refresh token. See `docs/api-auth.md` for the client contract.

pub mod challenges;
mod handlers;
pub mod native;
pub mod passkeys;
pub mod password;
pub mod tokens;
pub mod validate;

use axum::{
    Router,
    extract::FromRequestParts,
    http::{header, request::Parts},
    routing::{get, patch, post},
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

pub use handlers::*;

use crate::{AppState, error::ApiError};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/register", post(handlers::register))
        .route("/verify-email", post(handlers::verify_email))
        .route("/resend-verification", post(handlers::resend_verification))
        .route("/login", post(handlers::login))
        .route("/refresh", post(handlers::refresh))
        .route("/logout", post(handlers::logout))
        .route("/forgot-password", post(handlers::forgot_password))
        .route("/reset-password", post(handlers::reset_password))
        .route("/me", get(handlers::me))
        .route("/passkeys", get(passkeys::list))
        .route(
            "/passkeys/{id}",
            patch(passkeys::rename).delete(passkeys::delete),
        )
        .route(
            "/passkeys/register/options",
            post(passkeys::start_registration),
        )
        .route("/passkeys/register", post(passkeys::finish_registration))
        .route("/passkeys/login/options", post(passkeys::start_login))
        .route("/passkeys/login", post(passkeys::finish_login))
        .route("/passkeys/signup/options", post(passkeys::start_signup))
        .route("/passkeys/signup", post(passkeys::finish_signup))
        .route("/native/passkey", get(native::page))
        .route("/native/passkey/login", post(native::finish_login))
        .route("/native/token", post(native::exchange_token))
}

// ---- Request and response bodies (part of the API contract) ----

#[derive(Debug, Deserialize, ToSchema)]
pub struct RegisterRequest {
    #[schema(example = "trader@example.com")]
    pub email: String,
    /// 3–32 characters: letters, digits, `_`, `.`, `-`; starts with a letter or digit.
    #[schema(example = "trader_1")]
    pub username: String,
    /// 8–256 characters.
    pub password: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct LoginRequest {
    /// Email address or username.
    #[schema(example = "trader_1")]
    pub identifier: String,
    pub password: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RefreshRequest {
    pub refresh_token: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TokenRequest {
    /// The token from the emailed link.
    pub token: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct EmailRequest {
    #[schema(example = "trader@example.com")]
    pub email: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ResetPasswordRequest {
    /// The token from the emailed link.
    pub token: String,
    /// The new password, 8–256 characters.
    pub password: String,
}

/// Generic acknowledgement for requests whose outcome is deliberately not revealed.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Accepted {
    #[schema(example = "If the address can receive email, a message has been sent.")]
    pub message: String,
}

impl Accepted {
    fn email_sent() -> Self {
        Self {
            message: "If the address can receive email, a message has been sent.".into(),
        }
    }
}

/// The signed-in user.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct UserResponse {
    pub id: Uuid,
    pub email: String,
    pub username: String,
    pub email_verified: bool,
    /// `false` for passwordless accounts (passkeys only); they can set one
    /// through the reset-password email.
    pub has_password: bool,
    /// Unix epoch milliseconds (UTC).
    pub created_at: i64,
}

/// Issued by login and refresh.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct TokenResponse {
    /// JWT for `Authorization: Bearer <token>`.
    pub access_token: String,
    /// Always `Bearer`.
    pub token_type: String,
    /// Seconds until `access_token` expires.
    pub expires_in: i64,
    /// Opaque, single-use; send it to `/auth/refresh` to get a new pair.
    pub refresh_token: String,
    /// Seconds until `refresh_token` expires.
    pub refresh_expires_in: i64,
    pub user: UserResponse,
}

pub(crate) fn epoch_millis(t: OffsetDateTime) -> i64 {
    i64::try_from(t.unix_timestamp_nanos() / 1_000_000).unwrap_or(i64::MAX)
}

// ---- Authenticated requests ----

/// A request carrying a valid access token (`Authorization: Bearer …`).
///
/// Access tokens are stateless: after logout they stay valid until they expire
/// (at most [`tokens::ACCESS_TOKEN_TTL`]).
#[derive(Debug, Clone, Copy)]
pub struct AuthUser {
    pub user_id: Uuid,
    pub session_id: Uuid,
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| {
                v.strip_prefix("Bearer ")
                    .or_else(|| v.strip_prefix("bearer "))
            })
            .ok_or(ApiError::Unauthorized)?;
        let claims = state
            .jwt
            .verify(token.trim())
            .ok_or(ApiError::Unauthorized)?;
        Ok(Self {
            user_id: claims.sub,
            session_id: claims.sid,
        })
    }
}
