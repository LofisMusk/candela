//! Indicator template API integration tests against a real PostgreSQL (`DATABASE_URL`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use common::TestApp;
use serde_json::{Value, json};
use sqlx::PgPool;

const LIST: &str = "/api/v1/indicator-templates";
const ONE: &str = "/api/v1/indicator-templates/t-1";

/// Status, `ETag` and body.
async fn call(
    app: &TestApp,
    method: &str,
    path: &str,
    token: &str,
    if_match: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, String, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    if let Some(v) = if_match {
        req = req.header(header::IF_MATCH, v);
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

fn indicators() -> Value {
    json!([
        { "ref": { "kind": "volume" }, "visible": false },
        { "ref": { "kind": "script", "scriptId": "gone", "source": "//@version=6\nindicator(\"x\")" },
          "inputs": { "0": 21 }, "visible": true }
    ])
}

#[sqlx::test]
async fn create_apply_rename_overwrite_delete(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;

    let (status, _, body) = call(&app, "GET", LIST, &alice, None, None).await;
    assert_eq!((status, body), (StatusCode::OK, json!({ "templates": [] })));

    let input = json!({ "name": "  Trend ", "indicators": indicators() });
    let (status, etag, body) =
        call(&app, "PUT", ONE, &alice, Some("\"0\""), Some(input.clone())).await;
    assert_eq!((status, etag.as_str()), (StatusCode::OK, "\"1\""), "{body}");
    assert_eq!(body["name"], "Trend");
    assert_eq!(body["indicators"], indicators());

    // Creating it again does not overwrite.
    let (status, etag, body) = call(&app, "PUT", ONE, &alice, Some("\"0\""), Some(input)).await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED);
    assert_eq!(
        (etag.as_str(), &body["code"]),
        ("\"1\"", &json!("version_conflict"))
    );

    // Without `indicators` the stored ones stay.
    let rename = json!({ "name": "Swing" });
    let (status, etag, body) = call(
        &app,
        "PUT",
        ONE,
        &alice,
        Some("\"1\""),
        Some(rename.clone()),
    )
    .await;
    assert_eq!((status, etag.as_str()), (StatusCode::OK, "\"2\""));
    assert_eq!(body["indicators"], indicators());
    let (status, _, _) = call(
        &app,
        "PUT",
        ONE,
        &alice,
        Some("\"1\""),
        Some(rename.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED);

    let volume = json!([{ "ref": { "kind": "volume" }, "visible": true }]);
    let over = json!({ "name": "Swing", "indicators": volume });
    let (status, _, _) = call(&app, "PUT", ONE, &alice, Some("\"2\""), Some(over)).await;
    assert_eq!(status, StatusCode::OK);
    let (_, etag, body) = call(&app, "GET", ONE, &alice, None, None).await;
    assert_eq!((etag.as_str(), &body["indicators"]), ("\"3\"", &volume));
    let (_, _, body) = call(&app, "GET", LIST, &alice, None, None).await;
    assert_eq!(body["templates"][0]["count"], 1);
    assert_eq!(body["templates"][0]["version"], 3);

    // Templates are private.
    let (status, _, _) = call(&app, "GET", ONE, &bob, None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = call(&app, "PUT", ONE, &bob, Some("\"3\""), Some(rename)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = call(&app, "DELETE", ONE, &bob, Some("\"3\""), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _, _) = call(&app, "DELETE", ONE, &alice, Some("\"2\""), None).await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED);
    let (status, _, _) = call(&app, "DELETE", ONE, &alice, Some("\"3\""), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _, _) = call(&app, "GET", ONE, &alice, None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn refuses_bad_requests(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let input = json!({ "name": "Trend", "indicators": indicators() });

    let (status, _, _) = call(&app, "PUT", ONE, &alice, None, Some(input.clone())).await;
    assert_eq!(status, StatusCode::PRECONDITION_REQUIRED);
    for bad in [
        json!({ "name": " ", "indicators": indicators() }),
        json!({ "name": "Trend" }),
        json!({ "name": "Trend", "indicators": [] }),
        json!({ "name": "Trend", "indicators": [{ "inputs": {} }] }),
    ] {
        let (status, _, body) =
            call(&app, "PUT", ONE, &alice, Some("\"0\""), Some(bad.clone())).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
        assert_eq!(body["code"], "validation_failed", "{bad}");
    }
    let path = format!("{LIST}/a.b");
    let (status, _, _) = call(&app, "PUT", &path, &alice, Some("\"0\""), Some(input)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _, _) = call(&app, "DELETE", ONE, &alice, Some("\"1\""), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
