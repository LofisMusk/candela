//! The web app served by the real router (`CANDELA_WEB_DIR`): routes and the
//! API keep working, everything else gets the app. Real PostgreSQL
//! (`DATABASE_URL`), like the other integration tests. File-level behaviour
//! (caching, MIME types, precompressed files) is unit-tested in `src/web.rs`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::{fs, path::PathBuf};

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use common::TestApp;
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

const INDEX: &str = "<!doctype html><title>Candela test shell</title>";

/// A fake web build, removed on drop.
struct Build(PathBuf);

impl Build {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("candela-web-{}", Uuid::new_v4()));
        fs::create_dir_all(dir.join("assets")).unwrap();
        fs::write(dir.join("index.html"), INDEX).unwrap();
        fs::write(dir.join("assets/engine-abc.wasm"), b"\0asm").unwrap();
        Self(dir)
    }
}

impl Drop for Build {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn app(pool: PgPool, build: &Build) -> TestApp {
    TestApp::with_env(pool, &[("CANDELA_WEB_DIR", build.0.to_str().unwrap())])
}

async fn get(app: &TestApp, path: &str) -> (StatusCode, header::HeaderMap, String) {
    let req = Request::builder()
        .method(Method::GET)
        .uri(path)
        .header(header::ACCEPT, "text/html,*/*")
        .body(Body::empty())
        .unwrap();
    let (status, headers, body) = app.send(req).await;
    (status, headers, String::from_utf8_lossy(&body).into_owned())
}

#[sqlx::test]
async fn serves_the_app_beside_the_api(pool: PgPool) {
    let build = Build::new();
    let app = app(pool, &build);

    // The app at / and at its routes.
    for path in ["/", "/verify-email", "/settings/notifications"] {
        let (status, headers, body) = get(&app, path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(body, INDEX, "{path}");
        assert!(headers.contains_key(header::CONTENT_SECURITY_POLICY));
    }
    let (status, headers, _) = get(&app, "/assets/engine-abc.wasm").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "application/wasm");

    // The API is not shadowed: routes answer as before …
    let (status, _, body) = get(&app, "/healthz").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["status"],
        "ok"
    );
    let (status, _, body) = get(&app, "/api/v1/openapi.json").await;
    assert_eq!(status, StatusCode::OK);
    assert!(serde_json::from_str::<Value>(&body).unwrap()["paths"].is_object());
    let (status, headers, _) = get(&app, "/api/v1/auth/me").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(headers[header::CONTENT_TYPE], "application/problem+json");
    // … the WebSocket route is still the WebSocket (no upgrade → not the app) …
    let (status, _, body) = get(&app, "/api/v1/ws").await;
    assert_ne!(status, StatusCode::OK);
    assert_ne!(body, INDEX);
    // … and unknown API paths stay a plain 404.
    for path in ["/api/v1/nope", "/api/v2/auth/me", "/api", "/healthz/extra"] {
        let (status, _, body) = get(&app, path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(body.is_empty(), "{path}");
    }
    // Unknown methods on API routes keep axum's 405.
    let (status, _) = app.call("DELETE", "/healthz", None, None).await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
}

#[sqlx::test]
async fn without_web_dir_nothing_is_served(pool: PgPool) {
    let app = TestApp::new(pool);
    assert!(app.state.web.is_none());
    let (status, _, body) = get(&app, "/").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.is_empty());
}

#[sqlx::test]
async fn pages_may_load_elbstream_logos_unless_switched_off(pool: PgPool) {
    let build = Build::new();
    let dir = ("CANDELA_WEB_DIR", build.0.to_str().unwrap());
    let off = |name| vec![dir, (name, "false")];
    for (env, images) in [
        (
            vec![dir],
            "img-src 'self' data: blob: https://api.elbstream.com;",
        ),
        (
            off("CANDELA_ELBSTREAM_LOGOS"),
            "img-src 'self' data: blob:;",
        ),
        (off("CANDELA_LOGOS"), "img-src 'self' data: blob:;"),
    ] {
        let app = TestApp::with_env(pool.clone(), &env);
        let (_, headers, _) = get(&app, "/").await;
        let csp = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
        assert!(csp.contains(images), "{env:?}: {csp}");
    }
}
