//! Drawing template API integration tests against a real PostgreSQL (`DATABASE_URL`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use candela_server::drawing_templates::MAX_TEMPLATES;
use common::TestApp;
use serde_json::{Value, json};
use sqlx::PgPool;

const LIST: &str = "/api/v1/drawing-templates";
const ONE: &str = "/api/v1/drawing-templates/t-1";

/// Status, `ETag` and body.
async fn call(
    app: &TestApp,
    method: &str,
    path: &str,
    token: &str,
    version: Option<i64>,
    body: Option<Value>,
) -> (StatusCode, String, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    if let Some(v) = version {
        req = req.header(header::IF_MATCH, format!("\"{v}\""));
    }
    let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
    let (status, headers, bytes) = app.send(req.body(body).unwrap()).await;
    let etag = headers
        .get(header::ETAG)
        .map(|v| v.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, etag, body)
}

fn red() -> Value {
    json!({ "style": { "color": "#F23645FF", "width": 2, "newer": { "a": [1] } }, "later": true })
}

/// The templates `path` lists, as `name kind version`.
async fn names(app: &TestApp, path: &str, token: &str) -> Vec<String> {
    let (status, _, body) = call(app, "GET", path, token, None, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let list = body["templates"].as_array().unwrap();
    list.iter()
        .map(|t| {
            let s = |k: &str| t[k].as_str().unwrap().to_owned();
            format!("{} {} {}", s("name"), s("kind"), t["version"])
        })
        .collect()
}

#[sqlx::test]
async fn create_rename_overwrite_delete(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let put = async |version, body| call(&app, "PUT", ONE, &alice, Some(version), Some(body)).await;
    assert!(names(&app, LIST, &alice).await.is_empty());

    let input = json!({ "name": "  Support ", "kind": "trend_line", "settings": red() });
    let (status, etag, body) = put(0, input.clone()).await;
    assert_eq!((status, etag.as_str()), (StatusCode::OK, "\"1\""), "{body}");
    assert_eq!(body["name"], "Support");
    assert_eq!(body["kind"], "trend_line");
    // Unknown fields come back as they were sent.
    assert_eq!(body["settings"], red());

    // Creating it again does not overwrite.
    let (status, etag, body) = put(0, input).await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED);
    assert_eq!(etag, "\"1\"");
    assert_eq!(body["code"], "version_conflict");

    // Without settings the stored ones stay.
    let rename = json!({ "name": "Level" });
    let (status, etag, body) = put(1, rename.clone()).await;
    assert_eq!((status, etag.as_str()), (StatusCode::OK, "\"2\""));
    assert_eq!(body["settings"], red());
    assert_eq!(body["kind"], "trend_line");

    // Another device still has version 1: neither write nor delete goes through.
    let plain = json!({ "name": "Level", "kind": "trend_line", "settings": { "style": {} } });
    let (status, etag, body) = put(1, plain.clone()).await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED);
    assert_eq!(etag, "\"2\"");
    assert_eq!(body["code"], "version_conflict");
    let (status, etag, _) = call(&app, "DELETE", ONE, &alice, Some(1), None).await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED);
    assert_eq!(etag, "\"2\"");
    let (status, _, body) = put(2, plain).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["settings"], json!({ "style": {} }));

    // The kind never changes.
    let other = json!({ "name": "Level", "kind": "ray", "settings": { "style": {} } });
    let (status, _, body) = put(3, other).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "validation_failed");

    let (status, _, _) = call(&app, "DELETE", ONE, &alice, Some(3), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, _) = put(3, rename).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn templates_are_private_and_listed_by_kind(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;
    for (id, name, kind) in [
        ("a", "beta", "ray"),
        ("b", "Alpha", "ray"),
        ("c", "Box", "rectangle"),
    ] {
        let input = json!({ "name": name, "kind": kind, "settings": red() });
        let path = format!("{LIST}/{id}");
        let (status, _, _) = call(&app, "PUT", &path, &alice, Some(0), Some(input)).await;
        assert_eq!(status, StatusCode::OK);
    }
    let rays = format!("{LIST}?kind=ray");
    let all = ["Alpha ray 1", "beta ray 1", "Box rectangle 1"];
    assert_eq!(names(&app, LIST, &alice).await, all);
    assert_eq!(names(&app, &rays, &alice).await, all[..2]);
    let bad = format!("{LIST}?kind=No");
    let (status, _, _) = call(&app, "GET", &bad, &alice, None, None).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Another user neither sees nor changes them, and may use the same id.
    let path = format!("{LIST}/a");
    assert!(names(&app, LIST, &bob).await.is_empty());
    for body in [
        json!({ "name": "Mine" }),
        json!({ "name": "Mine", "kind": "ray", "settings": red() }),
    ] {
        let (status, _, _) = call(&app, "PUT", &path, &bob, Some(1), Some(body)).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    let (status, _, _) = call(&app, "DELETE", &path, &bob, Some(1), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let own = json!({ "name": "Bob's", "kind": "text", "settings": { "style": {} } });
    let (status, _, _) = call(&app, "PUT", &path, &bob, Some(0), Some(own)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(names(&app, LIST, &alice).await, all);

    let (status, _, _) = call(&app, "GET", LIST, "nobody", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn refuses_bad_requests(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let (alice_id, alice) = app.user("alice").await;
    let input = json!({ "name": "Support", "kind": "trend_line", "settings": red() });
    let put = async |version, body| call(&app, "PUT", ONE, &alice, version, Some(body)).await;

    let (status, _, _) = put(None, input.clone()).await;
    assert_eq!(status, StatusCode::PRECONDITION_REQUIRED);
    for (key, value) in [
        ("name", json!(" ")),
        ("kind", json!("Trend line")),
        ("kind", Value::Null),
        ("settings", Value::Null),
        ("settings", json!({})),
        ("settings", json!({ "style": { "color": "\u{0}" } })),
    ] {
        let mut bad = input.clone();
        bad[key] = value;
        let (status, _, body) = put(Some(0), bad.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
        assert_eq!(body["code"], "validation_failed", "{bad}");
    }
    let mut big = input.clone();
    big["settings"]["style"]["x"] = json!("x".repeat(20_000));
    let (status, _, body) = put(Some(0), big).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body["code"], "too_large");

    sqlx::query(
        "INSERT INTO drawing_templates (user_id, id, kind, name, version, settings)
         SELECT $1, 'x' || i, 'ray', 'x', 1, '{}' FROM generate_series(1, $2) i",
    )
    .bind(alice_id)
    .bind(MAX_TEMPLATES)
    .execute(&pool)
    .await
    .unwrap();
    let (status, _, body) = put(Some(0), input).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "limit_reached");
}
