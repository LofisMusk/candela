//! Native-app sign-in with passkeys: OAuth-style authorization code + PKCE.
//!
//! Native apps cannot run WebAuthn for a self-hosted domain (that needs
//! Associated Domains / Digital Asset Links bundled per domain), so they open
//! [`page`] in a system web-auth session (ASWebAuthenticationSession, Custom
//! Tabs, WebView2 or the system browser). The page runs the usual passkey
//! ceremonies on this origin and finishes sign-in with [`finish_login`], which
//! returns `redirect_uri?code=…&state=…`; the app exchanges the one-time code
//! and its `code_verifier` at [`exchange_token`] for the normal token pair.
//!
//! The page lives under `/api/v1` on purpose: the web app's service worker
//! answers every other same-origin navigation with the SPA shell, which would
//! replace this page wherever the PWA is installed in the same browser.
//!
//! See `docs/api-auth.md#native-apps`.

pub mod codes;
pub mod page;

use axum::{
    Json,
    extract::{Query, State, rejection::QueryRejection},
    http::{HeaderMap, StatusCode},
    response::Response,
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;
use webauthn_rs::prelude::PublicKeyCredential;

use super::{
    TokenResponse,
    handlers::{UserRow, start_session},
    passkeys::{PasskeyLoginRequest, verify_login, webauthn},
};
use crate::{
    AppState,
    config::Config,
    error::{ApiError, ApiResult, FieldError, Problem},
    extract::{ApiJson, ClientIp},
};
use codes::Grant;

/// Longest accepted `state`.
const STATE_MAX: usize = 512;

/// Query of the sign-in page, as the app builds it.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AuthorizeParams {
    /// Where to send the code: exactly one of `CANDELA_NATIVE_REDIRECT_URIS`
    /// (default `candela://auth`).
    #[param(example = "candela://auth")]
    pub redirect_uri: Option<String>,
    /// Opaque value the app checks on the redirect (CSRF): 1–512 visible
    /// ASCII characters.
    pub state: Option<String>,
    /// `BASE64URL(SHA-256(code_verifier))` without padding (43 characters).
    pub code_challenge: Option<String>,
    /// Must be `S256`.
    #[param(example = "S256")]
    pub code_challenge_method: Option<String>,
    /// The form the page opens with: `signin` (default) or `signup`.
    pub screen: Option<String>,
}

/// A validated authorization request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizeRequest {
    /// The configured redirect URI it matched.
    pub redirect_uri: String,
    pub state: String,
    pub code_challenge: String,
}

impl AuthorizeRequest {
    /// Checks the PKCE parameters against the configuration.
    pub fn validate(
        config: &Config,
        redirect_uri: Option<&str>,
        state: Option<&str>,
        code_challenge: Option<&str>,
        code_challenge_method: Option<&str>,
    ) -> Result<Self, Vec<FieldError>> {
        let mut errors = Vec::new();
        let redirect_uri = redirect_uri.and_then(|r| {
            config
                .native_redirect_uris
                .iter()
                .find(|allowed| allowed.as_str() == r)
        });
        if redirect_uri.is_none() {
            errors.push(FieldError {
                field: "redirect_uri",
                message: "is not a redirect URI this server allows".into(),
            });
        }
        let state = state.filter(|s| {
            (1..=STATE_MAX).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic())
        });
        if state.is_none() {
            errors.push(FieldError {
                field: "state",
                message: format!("must be 1–{STATE_MAX} visible ASCII characters"),
            });
        }
        let code_challenge = code_challenge.filter(|c| is_s256_challenge(c));
        if code_challenge.is_none() {
            errors.push(FieldError {
                field: "code_challenge",
                message: "must be BASE64URL(SHA-256(code_verifier)): 43 characters".into(),
            });
        }
        if code_challenge_method != Some("S256") {
            errors.push(FieldError {
                field: "code_challenge_method",
                message: "must be S256".into(),
            });
        }
        match (redirect_uri, state, code_challenge) {
            (Some(redirect_uri), Some(state), Some(code_challenge)) if errors.is_empty() => {
                Ok(Self {
                    redirect_uri: redirect_uri.clone(),
                    state: state.to_owned(),
                    code_challenge: code_challenge.to_owned(),
                })
            }
            _ => Err(errors),
        }
    }

    /// `redirect_uri` with `code` and `state` added to its query.
    fn redirect_url(&self, code: &str) -> ApiResult<String> {
        let mut url = url::Url::parse(&self.redirect_uri).map_err(ApiError::internal)?;
        url.query_pairs_mut()
            .append_pair("code", code)
            .append_pair("state", &self.state);
        Ok(url.into())
    }
}

/// 43 base64url characters: SHA-256 output without padding.
fn is_s256_challenge(c: &str) -> bool {
    c.len() == 43
        && c.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// RFC 7636: 43–128 characters of `A-Z a-z 0-9 - . _ ~`.
fn is_verifier(v: &str) -> bool {
    (43..=128).contains(&v.len())
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'))
}

// ---- The page ----

/// The sign-in page native apps open in a system web-auth session.
///
/// Returns HTML. Invalid parameters give an HTML error page (`400`) that
/// never redirects. The page signs in or creates a passwordless account with
/// the passkey endpoints, and after a sign-in navigates to
/// `redirect_uri?code=…&state=…`.
#[utoipa::path(get, path = "/api/v1/auth/native/passkey", tag = "auth",
    operation_id = "native_passkey_page",
    params(AuthorizeParams),
    responses(
        (status = 200, description = "Sign-in page", body = String, content_type = "text/html"),
        (status = 400, description = "Invalid request (HTML page, no redirect)", body = String, content_type = "text/html"),
        (status = 429, description = "Rate limited (HTML page)", body = String, content_type = "text/html"),
        (status = 503, description = "Passkeys unavailable on this server (HTML page)", body = String, content_type = "text/html"),
    ))]
pub async fn page(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    query: Result<Query<AuthorizeParams>, QueryRejection>,
) -> Response {
    if let Err(err) = state.limiter.check("token_ip", &ip, state.quotas.token_ip) {
        let mut res = page::error(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many requests",
            "Wait a minute, then go back to the app and try again.",
            &[],
        );
        if let Some(secs) = err.retry_after()
            && let Ok(v) = secs.to_string().parse()
        {
            res.headers_mut().insert(axum::http::header::RETRY_AFTER, v);
        }
        return res;
    }
    if webauthn(&state).is_err() {
        return page::error(
            StatusCode::SERVICE_UNAVAILABLE,
            "Passkeys are not available",
            "This server cannot use passkeys at its current address. Sign in with your password in the app.",
            &[],
        );
    }
    let Query(params) = query.unwrap_or_default();
    let screen = match params.screen.as_deref() {
        None | Some("signin") => Some(page::Screen::SignIn),
        Some("signup") => Some(page::Screen::SignUp),
        Some(_) => None,
    };
    let req = AuthorizeRequest::validate(
        &state.config,
        params.redirect_uri.as_deref(),
        params.state.as_deref(),
        params.code_challenge.as_deref(),
        params.code_challenge_method.as_deref(),
    );
    match (req, screen) {
        (Ok(req), Some(screen)) => {
            let host = state.config.public_url.host_str().unwrap_or_default();
            page::sign_in(&req, host, screen)
        }
        (req, screen) => {
            let mut details: Vec<String> = req
                .err()
                .unwrap_or_default()
                .into_iter()
                .map(|e| format!("{} {}", e.field, e.message))
                .collect();
            if screen.is_none() {
                details.push("screen must be signin or signup".into());
            }
            page::error(
                StatusCode::BAD_REQUEST,
                "This sign-in link is not valid",
                "Go back to the app and start signing in again.",
                &details,
            )
        }
    }
}

// ---- Finishing the sign-in on the page ----

/// Finishes a passkey sign-in started on the native page.
#[derive(Debug, Deserialize, ToSchema)]
pub struct NativePasskeyLoginRequest {
    /// From `POST /auth/passkeys/login/options`.
    pub challenge_id: Uuid,
    /// `PublicKeyCredential.toJSON()` of the result of `navigator.credentials.get()`.
    #[schema(value_type = Object)]
    pub credential: PublicKeyCredential,
    /// The page's query parameters, unchanged.
    pub redirect_uri: String,
    pub state: String,
    pub code_challenge: String,
    #[schema(example = "S256")]
    pub code_challenge_method: String,
}

/// Where the page sends the browser next.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct NativeRedirect {
    /// `redirect_uri?code=…&state=…`; the code is single-use and expires
    /// after 60 seconds.
    #[schema(example = "candela://auth?code=…&state=…")]
    pub redirect_url: String,
}

/// Finish a passkey sign-in for a native app: verifies the passkey like
/// `POST /auth/passkeys/login`, but answers with a redirect carrying a
/// one-time code instead of tokens. Used by the native sign-in page.
#[utoipa::path(post, path = "/api/v1/auth/native/passkey/login", tag = "auth",
    operation_id = "finish_native_passkey_login",
    request_body = NativePasskeyLoginRequest,
    responses(
        (status = 200, description = "Signed in; navigate to `redirect_url`", body = NativeRedirect),
        (status = 400, description = "`challenge_expired`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`invalid_credentials`", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`email_not_verified`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed` (redirect URI, state or PKCE parameters)", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "`rate_limited`", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "`passkeys_unavailable`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn finish_login(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    ApiJson(req): ApiJson<NativePasskeyLoginRequest>,
) -> ApiResult<Json<NativeRedirect>> {
    let authorize = AuthorizeRequest::validate(
        &state.config,
        Some(&req.redirect_uri),
        Some(&req.state),
        Some(&req.code_challenge),
        Some(&req.code_challenge_method),
    )
    .map_err(ApiError::Validation)?;
    let login = PasskeyLoginRequest {
        challenge_id: req.challenge_id,
        credential: req.credential,
    };
    let user = verify_login(&state, &ip, &login).await?;
    let code = state.native_codes.issue(Grant {
        user_id: user.id,
        code_challenge: authorize.code_challenge.clone(),
    })?;
    tracing::info!(user_id = %user.id, "native sign-in code issued");
    Ok(Json(NativeRedirect {
        redirect_url: authorize.redirect_url(&code)?,
    }))
}

// ---- The app's exchange ----

#[derive(Debug, Deserialize, ToSchema)]
pub struct NativeTokenRequest {
    /// The `code` from the redirect.
    pub code: String,
    /// The PKCE verifier the app generated: 43–128 characters of
    /// `A-Z a-z 0-9 - . _ ~`.
    pub code_verifier: String,
}

/// Exchange a native sign-in code and its PKCE verifier for a token pair
/// (a new session, same body as `POST /auth/login`).
///
/// A code works once: an exchange with a wrong verifier uses it up too.
/// Unknown, used, expired codes and wrong verifiers all give
/// `400 invalid_grant`; start the sign-in again.
#[utoipa::path(post, path = "/api/v1/auth/native/token", tag = "auth",
    operation_id = "exchange_native_code",
    request_body = NativeTokenRequest,
    responses(
        (status = 200, description = "Signed in", body = TokenResponse),
        (status = 400, description = "`invalid_grant`", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`email_not_verified`", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "`rate_limited`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn exchange_token(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    ApiJson(req): ApiJson<NativeTokenRequest>,
) -> ApiResult<Json<TokenResponse>> {
    state
        .limiter
        .check("token_ip", &ip, state.quotas.token_ip)?;
    let Some(grant) = state.native_codes.take(req.code.trim())? else {
        tracing::info!("native code exchange: unknown, used or expired code");
        return Err(ApiError::InvalidGrant);
    };
    if !is_verifier(&req.code_verifier) || !grant.verifies(&req.code_verifier) {
        tracing::warn!(user_id = %grant.user_id, "native code exchange: wrong code_verifier");
        return Err(ApiError::InvalidGrant);
    }
    let user = sqlx::query_as!(
        UserRow,
        "SELECT id, email, username, password_hash, email_verified_at, created_at
         FROM users WHERE id = $1",
        grant.user_id
    )
    .fetch_optional(&state.db)
    .await?
    .ok_or(ApiError::InvalidGrant)?;
    if user.email_verified_at.is_none() {
        return Err(ApiError::EmailNotVerified);
    }
    Ok(Json(start_session(&state, user, &headers).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(uris: &[&str]) -> Config {
        let uris = uris.join(",");
        Config::from_lookup(|k| {
            match k {
                "CANDELA_PUBLIC_URL" => Some("https://candela.test"),
                "DATABASE_URL" => Some("postgres://unused"),
                "CANDELA_JWT_SECRET" => Some("0123456789abcdef0123456789abcdef"),
                "CANDELA_SECRET_KEY" => Some("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8="),
                "CANDELA_NATIVE_REDIRECT_URIS" => Some(uris.as_str()),
                _ => None,
            }
            .map(str::to_owned)
        })
        .unwrap()
    }

    const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

    fn validate(
        config: &Config,
        redirect: &str,
        state: &str,
        challenge: &str,
        method: &str,
    ) -> Result<AuthorizeRequest, Vec<&'static str>> {
        AuthorizeRequest::validate(
            config,
            Some(redirect),
            Some(state),
            Some(challenge),
            Some(method),
        )
        .map_err(|errs| errs.into_iter().map(|e| e.field).collect())
    }

    #[test]
    fn accepts_a_valid_request() {
        let cfg = config(&["candela://auth"]);
        let req = validate(&cfg, "candela://auth", "xyz-123", CHALLENGE, "S256").unwrap();
        assert_eq!(
            req.redirect_url("abc").unwrap(),
            "candela://auth?code=abc&state=xyz-123"
        );
    }

    #[test]
    fn redirect_uri_must_match_exactly() {
        let cfg = config(&["candela://auth", "http://127.0.0.1:47123/cb?app=1"]);
        for bad in [
            "candela://auth/",
            "candela://auth?x=1",
            "CANDELA://auth",
            "candela://auth.evil.example",
            "https://evil.example",
            "",
        ] {
            assert_eq!(
                validate(&cfg, bad, "s", CHALLENGE, "S256").unwrap_err(),
                ["redirect_uri"],
                "{bad}"
            );
        }
        let req = validate(
            &cfg,
            "http://127.0.0.1:47123/cb?app=1",
            "a b&c",
            CHALLENGE,
            "S256",
        );
        assert_eq!(req.unwrap_err(), ["state"], "spaces are not visible ASCII");
        let req = validate(
            &cfg,
            "http://127.0.0.1:47123/cb?app=1",
            "a&c=",
            CHALLENGE,
            "S256",
        );
        assert_eq!(
            req.unwrap().redirect_url("k").unwrap(),
            "http://127.0.0.1:47123/cb?app=1&code=k&state=a%26c%3D"
        );
    }

    #[test]
    fn rejects_bad_pkce_and_state() {
        let cfg = config(&["candela://auth"]);
        assert_eq!(
            validate(&cfg, "candela://auth", "s", CHALLENGE, "plain").unwrap_err(),
            ["code_challenge_method"]
        );
        assert_eq!(
            validate(&cfg, "candela://auth", "s", &CHALLENGE[1..], "S256").unwrap_err(),
            ["code_challenge"]
        );
        assert_eq!(
            validate(
                &cfg,
                "candela://auth",
                "s",
                &CHALLENGE.replace('-', "+"),
                "S256"
            )
            .unwrap_err(),
            ["code_challenge"]
        );
        assert_eq!(
            validate(&cfg, "candela://auth", "", CHALLENGE, "S256").unwrap_err(),
            ["state"]
        );
        assert_eq!(
            validate(&cfg, "candela://auth", &"s".repeat(513), CHALLENGE, "S256").unwrap_err(),
            ["state"]
        );
        let all = AuthorizeRequest::validate(&cfg, None, None, None, None).unwrap_err();
        assert_eq!(all.len(), 4);
    }

    #[test]
    fn verifier_format() {
        assert!(is_verifier(&"a".repeat(43)));
        assert!(is_verifier(&"-._~".repeat(32)));
        assert!(!is_verifier(&"a".repeat(42)));
        assert!(!is_verifier(&"a".repeat(129)));
        assert!(!is_verifier(&format!("{}+", "a".repeat(43))));
    }
}
