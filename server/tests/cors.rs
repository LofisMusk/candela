//! Cross-origin web clients: CORS for the REST API (`CANDELA_CORS_ORIGINS`)
//! and the `Origin` check of the WebSocket handshake. Real PostgreSQL
//! (`DATABASE_URL`), like the other integration tests.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::{
    body::Body,
    http::{HeaderMap, Method, Request, StatusCode, header},
};
use common::TestApp;
use serde_json::Value;
use sqlx::PgPool;
use tokio_tungstenite::tungstenite::{self, client::IntoClientRequest};

const PAGES: &str = "https://lofismusk.github.io";
const EVIL: &str = "https://evil.example";
/// `CANDELA_PUBLIC_URL` of the test harness.
const OWN: &str = "https://candela.test";

fn pages_app(pool: PgPool) -> TestApp {
    TestApp::with_env(
        pool,
        &[
            ("CANDELA_CORS_ORIGINS", "https://lofismusk.github.io"),
            ("CANDELA_WEB_URL", "https://lofismusk.github.io/candela/"),
        ],
    )
}

fn get(headers: &HeaderMap, name: &str) -> Option<String> {
    headers.get(name).map(|v| v.to_str().unwrap().to_owned())
}

/// The list in a `Access-Control-Allow-*` header, lower-cased and sorted.
fn list(headers: &HeaderMap, name: &str) -> Vec<String> {
    let mut items: Vec<String> = get(headers, name)
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    items.sort();
    items
}

async fn preflight(
    app: &TestApp,
    path: &str,
    origin: &str,
    method: &str,
    headers: &str,
) -> (StatusCode, HeaderMap) {
    let req = Request::builder()
        .method(Method::OPTIONS)
        .uri(path)
        .header(header::ORIGIN, origin)
        .header(header::ACCESS_CONTROL_REQUEST_METHOD, method)
        .header(header::ACCESS_CONTROL_REQUEST_HEADERS, headers)
        .body(Body::empty())
        .unwrap();
    let (status, headers, _) = app.send(req).await;
    (status, headers)
}

async fn get_with_origin(
    app: &TestApp,
    path: &str,
    origin: &str,
    token: Option<&str>,
) -> (StatusCode, HeaderMap, Value) {
    let mut req = Request::builder().uri(path).header(header::ORIGIN, origin);
    if let Some(token) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let (status, headers, body) = app.send(req.body(Body::empty()).unwrap()).await;
    let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, headers, body)
}

#[sqlx::test]
async fn preflight_from_an_allowed_origin(pool: PgPool) {
    let app = pages_app(pool);
    let (status, h) = preflight(
        &app,
        "/api/v1/drawings/BINANCE:BTCUSDT",
        PAGES,
        "PUT",
        "authorization, content-type, if-match",
    )
    .await;
    assert!(status.is_success(), "{status}");
    assert_eq!(
        get(&h, "access-control-allow-origin").as_deref(),
        Some(PAGES)
    );
    assert_eq!(
        list(&h, "access-control-allow-methods"),
        ["delete", "get", "head", "patch", "post", "put"]
    );
    assert_eq!(
        list(&h, "access-control-allow-headers"),
        ["authorization", "content-type", "if-match", "if-none-match"]
    );
    assert_eq!(get(&h, "access-control-max-age").as_deref(), Some("86400"));
    // Bearer tokens, no cookies: credentials are never allowed.
    assert_eq!(get(&h, "access-control-allow-credentials"), None);
    assert!(
        list(&h, "vary").contains(&"origin".to_owned()),
        "{:?}",
        get(&h, "vary")
    );
}

#[sqlx::test]
async fn preflight_from_another_origin_is_not_allowed(pool: PgPool) {
    let app = pages_app(pool);
    for origin in [EVIL, "https://lofismusk.github.io.evil.example", "null"] {
        let (_, h) = preflight(&app, "/api/v1/auth/login", origin, "POST", "content-type").await;
        assert_eq!(get(&h, "access-control-allow-origin"), None, "{origin}");
    }
}

#[sqlx::test]
async fn requests_from_allowed_and_other_origins(pool: PgPool) {
    let app = pages_app(pool);
    let (_, token) = app.user("alice").await;

    // An authenticated read: the browser may read the body and the exposed headers.
    let (status, h, _) = get_with_origin(&app, "/api/v1/drawings", PAGES, Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        get(&h, "access-control-allow-origin").as_deref(),
        Some(PAGES)
    );
    assert_eq!(
        list(&h, "access-control-expose-headers"),
        ["content-disposition", "etag", "retry-after"]
    );

    // Errors carry the headers too, so the web app can read problem documents.
    let (status, h, body) = get_with_origin(&app, "/api/v1/drawings", PAGES, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["code"], "unauthorized");
    assert_eq!(
        get(&h, "access-control-allow-origin").as_deref(),
        Some(PAGES)
    );
    let (_, h, _) = get_with_origin(&app, "/healthz", PAGES, None).await;
    assert_eq!(
        get(&h, "access-control-allow-origin").as_deref(),
        Some(PAGES)
    );

    // Another origin: the server still answers (CORS is enforced by the
    // browser), but without `Access-Control-Allow-Origin` a page cannot read
    // it (tower-http sends `Expose-Headers` anyway; alone it grants nothing).
    let (status, h, _) = get_with_origin(&app, "/api/v1/drawings", EVIL, Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(get(&h, "access-control-allow-origin"), None);
    assert_eq!(get(&h, "access-control-allow-credentials"), None);
}

#[sqlx::test]
async fn no_cors_headers_without_configured_origins(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, h, _) = get_with_origin(&app, "/healthz", PAGES, None).await;
    assert_eq!(get(&h, "access-control-allow-origin"), None);
    let (_, h) = preflight(&app, "/api/v1/auth/login", PAGES, "POST", "content-type").await;
    assert_eq!(get(&h, "access-control-allow-origin"), None);
}

/// Opens the WebSocket with an optional `Origin`; the handshake's HTTP status.
async fn ws_status(url: &str, origin: Option<&str>) -> StatusCode {
    let mut req = url.into_client_request().unwrap();
    if let Some(origin) = origin {
        req.headers_mut()
            .insert(header::ORIGIN, origin.parse().unwrap());
    }
    match tokio_tungstenite::connect_async(req).await {
        Ok((_, res)) => StatusCode::from_u16(res.status().as_u16()).unwrap(),
        Err(tungstenite::Error::Http(res)) => {
            let status = StatusCode::from_u16(res.status().as_u16()).unwrap();
            if status == StatusCode::FORBIDDEN {
                let body: Value = serde_json::from_slice(res.body().as_deref().unwrap()).unwrap();
                assert_eq!(body["code"], "origin_not_allowed");
            }
            status
        }
        Err(err) => panic!("handshake failed: {err}"),
    }
}

#[sqlx::test]
async fn websocket_checks_the_origin(pool: PgPool) {
    let app = pages_app(pool);
    let url = app.serve().await;
    assert_eq!(
        ws_status(&url, Some(PAGES)).await,
        StatusCode::SWITCHING_PROTOCOLS
    );
    assert_eq!(
        ws_status(&url, Some(OWN)).await,
        StatusCode::SWITCHING_PROTOCOLS
    );
    // Native clients send no Origin.
    assert_eq!(ws_status(&url, None).await, StatusCode::SWITCHING_PROTOCOLS);
    for origin in [EVIL, "http://lofismusk.github.io", "null", "not a url"] {
        assert_eq!(
            ws_status(&url, Some(origin)).await,
            StatusCode::FORBIDDEN,
            "{origin}"
        );
    }
}

#[sqlx::test]
async fn websocket_is_same_origin_by_default(pool: PgPool) {
    let app = TestApp::new(pool);
    let url = app.serve().await;
    assert_eq!(
        ws_status(&url, Some(OWN)).await,
        StatusCode::SWITCHING_PROTOCOLS
    );
    assert_eq!(ws_status(&url, None).await, StatusCode::SWITCHING_PROTOCOLS);
    assert_eq!(ws_status(&url, Some(PAGES)).await, StatusCode::FORBIDDEN);
}
