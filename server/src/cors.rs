//! Cross-origin access for a web app served elsewhere (e.g. GitHub Pages).
//!
//! `CANDELA_CORS_ORIGINS` lists the exact origins allowed; without it the
//! server sends no CORS headers, so only same-origin pages can read its
//! responses. Clients authenticate with bearer tokens, never cookies, so
//! credentials are not allowed. The WebSocket does not use CORS: `ws::handler`
//! checks its `Origin` header with [`Config::is_allowed_origin`].

use std::time::Duration;

use axum::http::{HeaderName, HeaderValue, Method, header};
use tower_http::cors::{AllowOrigin, CorsLayer};

use crate::config::Config;

/// How long browsers may cache a preflight answer. Browsers cap it (Chromium
/// at 2 h, Firefox at 24 h).
pub const PREFLIGHT_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// Request headers the API reads besides the CORS-safelisted ones.
pub const ALLOWED_HEADERS: [HeaderName; 4] = [
    header::AUTHORIZATION,
    header::CONTENT_TYPE,
    header::IF_MATCH,
    header::IF_NONE_MATCH,
];

/// Response headers clients read besides the CORS-safelisted ones
/// (`Content-Type`, `Content-Length`, … are always readable).
pub const EXPOSED_HEADERS: [HeaderName; 3] = [
    header::ETAG,
    header::RETRY_AFTER,
    header::CONTENT_DISPOSITION,
];

/// The CORS layer for `CANDELA_CORS_ORIGINS`, `None` when it is empty.
pub fn layer(config: &Config) -> Option<CorsLayer> {
    let origins: Vec<HeaderValue> = config
        .cors_origins
        .iter()
        .filter_map(|o| HeaderValue::from_str(o).ok())
        .collect();
    if origins.is_empty() {
        return None;
    }
    Some(
        CorsLayer::new()
            .allow_origin(AllowOrigin::list(origins))
            .allow_methods([
                Method::GET,
                Method::HEAD,
                Method::POST,
                Method::PUT,
                Method::PATCH,
                Method::DELETE,
            ])
            .allow_headers(ALLOWED_HEADERS)
            .expose_headers(EXPOSED_HEADERS)
            .max_age(PREFLIGHT_MAX_AGE),
    )
}
