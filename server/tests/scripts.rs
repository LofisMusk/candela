//! Pine scripts sync and libraries against a real PostgreSQL (`DATABASE_URL`):
//! versions and tombstones, ownership, the web app's localStorage migration,
//! library publishing, visibility, immutable versions, import resolution,
//! community scripts, WebSocket notices and Pine alerts that import libraries.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use axum::{
    body::Body,
    http::{HeaderMap, Request, StatusCode, header},
};
use common::TestApp;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio_tungstenite::tungstenite::Message;

const INDICATOR: &str = "//@version=6\nindicator(\"Mine\")\nplot(close)\n";
const STRATEGY: &str =
    "//@version=6\nstrategy(\"Mine\")\nif close > open\n    strategy.entry(\"L\", strategy.long)\n";
const GEO_1: &str = "//@version=6\nlibrary(\"Geo\")\n\n//@function Midpoint of two values.\nexport mid(float a, float b) => (a + b) / 2\n";
const GEO_2: &str =
    "//@version=6\nlibrary(\"Geo\")\n\nexport mid(float a, float b) => (a + b) / 2 + 1\n";
const BANDS: &str = "//@version=6\nlibrary(\"Bands\")\nimport alice/Geo/1 as geo\n\nexport centre(float a, float b) => geo.mid(a, b)\n";
const USES_GEO: &str =
    "//@version=6\nindicator(\"Uses Geo\")\nimport alice/Geo/1 as geo\nplot(geo.mid(high, low))\n";

struct Res {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

impl Res {
    fn etag(&self) -> &str {
        self.headers
            .get(header::ETAG)
            .expect("ETag")
            .to_str()
            .unwrap()
    }

    fn code(&self) -> &str {
        self.body["code"].as_str().unwrap_or_default()
    }

    fn first_error(&self) -> &str {
        self.body["errors"][0]["message"]
            .as_str()
            .unwrap_or_default()
    }
}

async fn call(
    app: &TestApp,
    method: &str,
    path: &str,
    token: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> Res {
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"));
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let req = match body {
        Some(b) => req
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(b.to_string())),
        None => req.body(Body::empty()),
    }
    .unwrap();
    let (status, headers, bytes) = app.send(req).await;
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    Res {
        status,
        headers,
        body,
    }
}

async fn get(app: &TestApp, path: &str, token: &str) -> Res {
    call(app, "GET", path, token, &[], None).await
}

async fn put(app: &TestApp, token: &str, id: &str, if_match: &str, name: &str, src: &str) -> Res {
    call(
        app,
        "PUT",
        &format!("/api/v1/scripts/{id}"),
        token,
        &[("if-match", if_match)],
        Some(json!({ "name": name, "source": src })),
    )
    .await
}

async fn delete(app: &TestApp, token: &str, id: &str, if_match: &str) -> Res {
    call(
        app,
        "DELETE",
        &format!("/api/v1/scripts/{id}"),
        token,
        &[("if-match", if_match)],
        None,
    )
    .await
}

async fn publish(app: &TestApp, token: &str, id: &str, if_match: &str) -> Res {
    call(
        app,
        "POST",
        &format!("/api/v1/scripts/{id}/library-versions"),
        token,
        &[("if-match", if_match)],
        None,
    )
    .await
}

async fn set_published(app: &TestApp, token: &str, path: &str, published: bool) -> Res {
    call(
        app,
        "PATCH",
        &format!("/api/v1/libraries/{path}"),
        token,
        &[],
        Some(json!({ "published": published })),
    )
    .await
}

async fn resolve(app: &TestApp, token: &str, body: Value) -> Res {
    call(
        app,
        "POST",
        "/api/v1/libraries/resolve",
        token,
        &[],
        Some(body),
    )
    .await
}

async fn publish_script(
    app: &TestApp,
    token: &str,
    id: &str,
    if_match: &str,
    title: &str,
    description: &str,
) -> Res {
    call(
        app,
        "PUT",
        &format!("/api/v1/scripts/{id}/publication"),
        token,
        &[("if-match", if_match)],
        Some(json!({ "title": title, "description": description })),
    )
    .await
}

async fn unpublish_script(app: &TestApp, token: &str, id: &str) -> Res {
    call(
        app,
        "DELETE",
        &format!("/api/v1/scripts/{id}/publication"),
        token,
        &[],
        None,
    )
    .await
}

fn titles(page: &Value) -> Vec<&str> {
    page["scripts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["title"].as_str().unwrap())
        .collect()
}

/// Alice's library script `geo` with version 1 published (not visible to others).
async fn alice_geo(app: &TestApp, alice: &str) {
    let r = put(app, alice, "geo", "\"0\"", "Geo", GEO_1).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let r = publish(app, alice, "geo", "\"1\"").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
}

#[sqlx::test]
async fn crud_with_versions_and_tombstones(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;

    assert_eq!(
        get(&app, "/api/v1/scripts", &token).await.body,
        json!({ "scripts": [] })
    );
    let r = get(&app, "/api/v1/scripts/s1", &token).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Writes need If-Match.
    let r = call(
        &app,
        "PUT",
        "/api/v1/scripts/s1",
        &token,
        &[],
        Some(json!({ "name": "Mine", "source": INDICATOR })),
    )
    .await;
    assert_eq!(r.status, StatusCode::PRECONDITION_REQUIRED);

    // Create with version 0.
    let r = put(&app, &token, "s1", "\"0\"", "  Mine ", INDICATOR).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.etag(), "\"1\"");
    assert_eq!(r.body["name"], "Mine");
    assert_eq!(r.body["kind"], "indicator");
    assert_eq!(r.body["version"], 1);
    assert_eq!(r.body["deleted"], false);
    assert_eq!(r.body["library"], Value::Null);

    // Creating it again (another device) conflicts with the current version.
    let r = put(&app, &token, "s1", "\"0\"", "Other", INDICATOR).await;
    assert_eq!(r.status, StatusCode::PRECONDITION_FAILED);
    assert_eq!(r.code(), "version_conflict");
    assert_eq!(r.etag(), "\"1\"");

    // Update: the kind follows the declaration.
    let r = put(&app, &token, "s1", "\"1\"", "Mine", STRATEGY).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["kind"], "strategy");
    assert_eq!(r.body["version"], 2);
    let r = put(&app, &token, "s1", "\"1\"", "Stale", INDICATOR).await;
    assert_eq!(r.status, StatusCode::PRECONDITION_FAILED);
    assert_eq!(r.etag(), "\"2\"");

    // Conditional GET.
    let r = call(
        &app,
        "GET",
        "/api/v1/scripts/s1",
        &token,
        &[("if-none-match", "\"2\"")],
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_MODIFIED);
    assert_eq!(r.etag(), "\"2\"");
    let r = get(&app, "/api/v1/scripts/s1", &token).await;
    assert_eq!(r.body["source"], STRATEGY);

    // Delete leaves a tombstone with a new version.
    let r = delete(&app, &token, "s1", "\"1\"").await;
    assert_eq!(r.status, StatusCode::PRECONDITION_FAILED);
    let r = delete(&app, &token, "s1", "\"2\"").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["deleted"], true);
    assert_eq!(r.body["source"], "");
    assert_eq!(r.body["version"], 3);
    let list = get(&app, "/api/v1/scripts", &token).await.body;
    assert_eq!(list["scripts"][0]["id"], "s1");
    assert_eq!(list["scripts"][0]["deleted"], true);
    assert_eq!(list["scripts"][0]["version"], 3);
    let r = delete(&app, &token, "nope", "\"1\"").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Writing on the tombstone's version restores it.
    let r = put(&app, &token, "s1", "\"3\"", "Back", INDICATOR).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["deleted"], false);
    assert_eq!(r.body["version"], 4);
}

#[sqlx::test]
async fn validation_and_limits(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;

    let r = put(&app, &token, "bad.id", "\"0\"", "x", INDICATOR).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["errors"][0]["field"], "id");
    let r = put(&app, &token, &"a".repeat(65), "\"0\"", "x", INDICATOR).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = put(&app, &token, "s", "\"0\"", "   ", INDICATOR).await;
    assert_eq!(r.body["errors"][0]["field"], "name");
    let r = put(&app, &token, "s", "\"0\"", &"n".repeat(101), INDICATOR).await;
    assert_eq!(r.body["errors"][0]["field"], "name");
    let big = format!(
        "//@version=6\nindicator(\"x\")\n//{}\n",
        "x".repeat(256 * 1024)
    );
    let r = put(&app, &token, "s", "\"0\"", "Big", &big).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    let r = put(&app, &token, "s", "\"abc\"", "x", INDICATOR).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Sources that do not compile are still stored (drafts sync too).
    let r = put(&app, &token, "draft", "\"0\"", "Draft", "plot(close +").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["kind"], "indicator");

    // At most 500 live scripts; tombstones do not count, restoring one does.
    sqlx::query(
        "INSERT INTO pine_scripts (user_id, id, name, kind, source, version)
         SELECT u.id, 'x' || g, 'x', 'indicator', '', 1
         FROM users u, generate_series(1, 499) g WHERE u.username = 'alice'",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    let r = put(&app, &token, "one-more", "\"0\"", "x", INDICATOR).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.code(), "limit_reached");
    assert_eq!(
        delete(&app, &token, "x1", "\"1\"").await.status,
        StatusCode::OK
    );
    let r = put(&app, &token, "one-more", "\"0\"", "x", INDICATOR).await;
    assert_eq!(r.status, StatusCode::OK);
    let r = put(&app, &token, "x1", "\"2\"", "x", INDICATOR).await;
    assert_eq!(r.code(), "limit_reached");
}

#[sqlx::test]
async fn scripts_belong_to_their_owner(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;

    put(&app, &alice, "shared-id", "\"0\"", "Alice's", INDICATOR).await;
    assert_eq!(
        get(&app, "/api/v1/scripts/shared-id", &bob).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&app, "/api/v1/scripts", &bob).await.body["scripts"],
        json!([])
    );
    assert_eq!(
        delete(&app, &bob, "shared-id", "\"1\"").await.status,
        StatusCode::NOT_FOUND
    );
    // The same id is a different script for another user.
    let r = put(&app, &bob, "shared-id", "\"0\"", "Bob's", STRATEGY).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["version"], 1);
    let r = get(&app, "/api/v1/scripts/shared-id", &alice).await;
    assert_eq!(r.body["name"], "Alice's");
    assert_eq!(
        publish(&app, &bob, "shared-id", "\"1\"").await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

/// The web app uploads `candela.pine.v1` scripts on first sign-in: each one
/// with its local id and `If-Match: "0"`. A retry after a partial upload
/// (or a second device with the same data) must neither duplicate nor lose
/// scripts.
#[sqlx::test]
async fn local_storage_scripts_migrate_without_loss(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let local = json!({
        "version": 1,
        "scripts": [
            { "id": "5b0f8a3e-8f1c-4d0e-9b7a-2f6a1c3d4e5f", "name": "My RSI", "source": INDICATOR, "created": 1, "updated": 2 },
            { "id": "c0ffee00-1111-4222-8333-444455556666", "name": "Breakout", "source": STRATEGY, "created": 3, "updated": 4 },
            { "id": "0d6e2b51-aaaa-4bbb-8ccc-ddddeeeeffff", "name": "Geo", "source": GEO_1, "created": 5, "updated": 5 }
        ],
        "charts": {}
    });
    let scripts = local["scripts"].as_array().unwrap();

    // First upload stops after one script (network error).
    let s = &scripts[0];
    let r = put(
        &app,
        &token,
        s["id"].as_str().unwrap(),
        "\"0\"",
        s["name"].as_str().unwrap(),
        s["source"].as_str().unwrap(),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);

    // The retry sends everything again: the uploaded one answers 412 with
    // the same content on the server, so the client keeps it as is.
    for s in scripts {
        let id = s["id"].as_str().unwrap();
        let r = put(
            &app,
            &token,
            id,
            "\"0\"",
            s["name"].as_str().unwrap(),
            s["source"].as_str().unwrap(),
        )
        .await;
        if id == scripts[0]["id"] {
            assert_eq!(r.status, StatusCode::PRECONDITION_FAILED);
            let server = get(&app, &format!("/api/v1/scripts/{id}"), &token).await;
            assert_eq!(server.body["source"], s["source"]);
        } else {
            assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        }
    }
    let list = get(&app, "/api/v1/scripts", &token).await.body;
    let names: Vec<&str> = list["scripts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Breakout", "Geo", "My RSI"]);
    let kinds: Vec<&str> = list["scripts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["strategy", "library", "indicator"]);
    // Library scripts say which library they publish to.
    assert_eq!(
        list["scripts"][1]["library"],
        json!({ "name": "Geo", "latest_version": null, "published": false })
    );
}

#[sqlx::test]
async fn publishing_library_versions(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;

    put(&app, &alice, "geo", "\"0\"", "Geo", GEO_1).await;
    let r = publish(&app, &alice, "geo", "\"1\"").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["path"], "alice/Geo/1");
    assert_eq!(r.body["version"], 1);
    assert_eq!(r.body["source"], GEO_1);
    assert_eq!(
        r.body["exports"],
        json!([{ "kind": "function", "name": "mid", "signature": "mid(float a, float b)", "doc": "Midpoint of two values." }])
    );

    // The same source again is refused; a stale script version too.
    let r = publish(&app, &alice, "geo", "\"1\"").await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        r.first_error().contains("unchanged since version 1"),
        "{}",
        r.body
    );
    put(&app, &alice, "geo", "\"1\"", "Geo", GEO_2).await;
    let r = publish(&app, &alice, "geo", "\"1\"").await;
    assert_eq!(r.status, StatusCode::PRECONDITION_FAILED);
    assert_eq!(r.etag(), "\"2\"");
    let r = publish(&app, &alice, "geo", "\"2\"").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["path"], "alice/Geo/2");
    let r = publish(&app, &alice, "geo", "\"2\"").await;
    assert!(r.first_error().contains("unchanged since version 2"));

    // Every version stays readable with its own source.
    let v1 = get(&app, "/api/v1/libraries/alice/Geo/1", &alice).await;
    assert_eq!(v1.body["source"], GEO_1);
    let v2 = get(&app, "/api/v1/libraries/ALICE/Geo/2", &alice).await;
    assert_eq!(v2.body["source"], GEO_2);
    let detail = get(&app, "/api/v1/libraries/alice/Geo", &alice).await.body;
    assert_eq!(detail["library"]["latest_version"], 2);
    assert_eq!(detail["library"]["mine"], true);
    assert_eq!(detail["library"]["published"], false);
    let versions: Vec<i64> = detail["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["version"].as_i64().unwrap())
        .collect();
    assert_eq!(versions, [2, 1]);
    let script = get(&app, "/api/v1/scripts/geo", &alice).await.body;
    assert_eq!(
        script["library"],
        json!({ "name": "Geo", "latest_version": 2, "published": false })
    );

    // Versions are immutable, even for SQL that bypasses the API.
    let err = sqlx::query("UPDATE pine_library_versions SET source = 'x'")
        .execute(&app.pool)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("immutable"), "{err}");

    // Deleting the script keeps its published versions.
    delete(&app, &alice, "geo", "\"2\"").await;
    assert_eq!(
        get(&app, "/api/v1/libraries/alice/Geo/2", &alice)
            .await
            .status,
        StatusCode::OK
    );

    // Only library scripts that compile can be published.
    put(&app, &alice, "ind", "\"0\"", "Ind", INDICATOR).await;
    let r = publish(&app, &alice, "ind", "\"1\"").await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r.first_error().contains("library("), "{}", r.body);
    let broken = "//@version=6\nlibrary(\"Broken\")\nexport f(float x) => nope\n";
    put(&app, &alice, "broken", "\"0\"", "Broken", broken).await;
    let r = publish(&app, &alice, "broken", "\"1\"").await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(r.body["errors"][0]["field"], "source");
    assert!(r.first_error().starts_with("3:"), "{}", r.body);
    let missing =
        "//@version=6\nlibrary(\"Missing\")\nimport bob/Nope/1 as n\nexport f(float x) => n.g(x)\n";
    put(&app, &alice, "missing", "\"0\"", "Missing", missing).await;
    let r = publish(&app, &alice, "missing", "\"1\"").await;
    assert!(
        r.first_error().contains("cannot import 'bob/Nope/1'"),
        "{}",
        r.body
    );
    assert_eq!(
        publish(&app, &alice, "nope", "\"1\"").await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test]
async fn published_libraries_are_visible_to_other_users(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;
    alice_geo(&app, &alice).await;

    // Unpublished: invisible to bob, without revealing that it exists.
    assert_eq!(
        get(&app, "/api/v1/libraries", &bob).await.body,
        json!({ "libraries": [] })
    );
    for path in [
        "/api/v1/libraries/alice/Geo",
        "/api/v1/libraries/alice/Geo/1",
    ] {
        assert_eq!(get(&app, path, &bob).await.status, StatusCode::NOT_FOUND);
    }
    let r = resolve(&app, &bob, json!({ "imports": ["alice/Geo/1"] })).await;
    assert_eq!(
        r.body,
        json!({ "libraries": [], "errors": [{ "path": "alice/Geo/1", "message": "not found, or not published by its owner" }] })
    );
    // Only the owner changes visibility.
    assert_eq!(
        set_published(&app, &bob, "alice/Geo", true).await.status,
        StatusCode::NOT_FOUND
    );

    let r = set_published(&app, &alice, "alice/Geo", true).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["published"], true);
    let list = get(&app, "/api/v1/libraries", &bob).await.body;
    assert_eq!(list["libraries"][0]["owner"], "alice");
    assert_eq!(list["libraries"][0]["name"], "Geo");
    assert_eq!(list["libraries"][0]["mine"], false);
    assert_eq!(list["libraries"][0]["latest_version"], 1);
    assert_eq!(list["libraries"][0]["exports"][0]["name"], "mid");
    assert_eq!(
        get(&app, "/api/v1/libraries/alice/Geo/1", &bob).await.body["source"],
        GEO_1
    );

    // Bob builds on it: resolving his library lists Geo first.
    put(&app, &bob, "bands", "\"0\"", "Bands", BANDS).await;
    let r = publish(&app, &bob, "bands", "\"1\"").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let r = resolve(&app, &bob, json!({ "imports": ["bob/Bands/1"] })).await;
    let paths: Vec<&str> = r.body["libraries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["alice/Geo/1", "bob/Bands/1"]);
    assert_eq!(r.body["errors"], json!([]));
    // Imports can also come from a source; malformed paths are refused.
    let r = resolve(&app, &bob, json!({ "source": USES_GEO })).await;
    assert_eq!(r.body["libraries"][0]["source"], GEO_1);
    let r = resolve(&app, &bob, json!({ "imports": ["alice/Geo"] })).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Unpublishing hides it again; alice still sees her own.
    set_published(&app, &alice, "alice/Geo", false).await;
    let r = resolve(&app, &bob, json!({ "imports": ["alice/Geo/1"] })).await;
    assert_eq!(r.body["errors"][0]["path"], "alice/Geo/1");
    let r = resolve(&app, &alice, json!({ "imports": ["alice/Geo/1"] })).await;
    assert_eq!(r.body["libraries"][0]["path"], "alice/Geo/1");
}

#[sqlx::test]
async fn pine_alerts_keep_the_library_versions_they_were_created_with(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;
    alice_geo(&app, &alice).await;
    let source = "//@version=6\nindicator(\"Above mid\")\nimport alice/Geo/1 as geo\nalertcondition(close > geo.mid(high, low), \"Above mid\")\n";
    let alert = json!({
        "symbol": "BINANCE:BTCUSDT",
        "timeframe": "1",
        "condition": { "type": "pine", "source": source, "trigger": { "type": "alert_condition", "id": 0 } },
        "channels": [],
    });

    // Not published yet: bob cannot import it.
    let (status, body) = app.post("/api/v1/alerts", &bob, alert.clone()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["errors"][0]["field"], "condition.source");
    assert!(
        body["errors"][0]["message"]
            .as_str()
            .unwrap()
            .contains("cannot import 'alice/Geo/1'")
    );

    set_published(&app, &alice, "alice/Geo", true).await;
    let (status, created) = app.post("/api/v1/alerts", &bob, alert.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["libraries"], json!(["alice/Geo/1"]));
    let id = created["id"].as_str().unwrap();
    let stored: Value = sqlx::query_scalar("SELECT libraries FROM alerts WHERE id = $1::uuid")
        .bind(id)
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(stored, json!({ "alice/Geo/1": GEO_1 }));

    // Alice unpublishes: bob's alert keeps working and can still be edited,
    // but a new alert cannot import the library any more.
    set_published(&app, &alice, "alice/Geo", false).await;
    let r = call(
        &app,
        "PATCH",
        &format!("/api/v1/alerts/{id}"),
        &bob,
        &[],
        Some(json!({ "name": "Renamed" })),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["libraries"], json!(["alice/Geo/1"]));
    assert_eq!(r.body["state"], "active");
    let (status, _) = app.post("/api/v1/alerts", &bob, alert).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // A restarted server compiles the alert from the stored sources.
    let restarted = TestApp::new(app.pool.clone());
    common::eventually("the alert to start", || async {
        (restarted.state.alerts.running() == 1).then_some(())
    })
    .await;
    let (_, view) = restarted.get(&format!("/api/v1/alerts/{id}"), &bob).await;
    assert_eq!(view["state"], "active");
    assert_eq!(view["error"], Value::Null);

    // Price alerts import nothing.
    let (status, price) = app
        .post(
            "/api/v1/alerts",
            &bob,
            json!({ "symbol": "BINANCE:BTCUSDT", "timeframe": "1", "condition": { "type": "greater_than", "value": 1.0 }, "channels": [] }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{price}");
    assert_eq!(price["libraries"], json!([]));
}

// ---- WebSocket ----

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn connect(url: &str, token: &str) -> Ws {
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    send(&mut ws, json!({ "op": "auth", "token": token })).await;
    assert_eq!(recv(&mut ws).await["type"], "ready");
    ws
}

async fn send(ws: &mut Ws, msg: Value) {
    ws.send(Message::text(msg.to_string())).await.unwrap();
}

async fn recv(ws: &mut Ws) -> Value {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("timed out waiting for a message")
            .expect("socket closed")
            .unwrap();
        if let Message::Text(text) = msg {
            return serde_json::from_str(text.as_str()).unwrap();
        }
    }
}

async fn assert_quiet(ws: &mut Ws) {
    send(ws, json!({ "op": "ping", "id": 99 })).await;
    assert_eq!(recv(ws).await, json!({ "type": "pong", "id": 99 }));
}

#[sqlx::test]
async fn websocket_notifies_subscribed_connections(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;
    let url = app.serve().await;

    let mut laptop = connect(&url, &alice).await;
    let mut phone = connect(&url, &alice).await;
    let mut other = connect(&url, &bob).await;
    for ws in [&mut laptop, &mut other] {
        send(ws, json!({ "op": "scripts_subscribe", "id": 1 })).await;
        assert_eq!(
            recv(ws).await,
            json!({ "type": "scripts_subscribed", "id": 1 })
        );
    }

    put(&app, &alice, "s1", "\"0\"", "Mine", INDICATOR).await;
    assert_eq!(
        recv(&mut laptop).await,
        json!({ "type": "scripts_changed", "id": "s1", "version": 1, "deleted": false })
    );
    delete(&app, &alice, "s1", "\"1\"").await;
    assert_eq!(
        recv(&mut laptop).await,
        json!({ "type": "scripts_changed", "id": "s1", "version": 2, "deleted": true })
    );
    assert_quiet(&mut phone).await;
    assert_quiet(&mut other).await;
    // Failed writes notify nobody.
    put(&app, &alice, "s1", "\"1\"", "Stale", INDICATOR).await;
    assert_quiet(&mut laptop).await;

    send(&mut laptop, json!({ "op": "scripts_unsubscribe", "id": 2 })).await;
    assert_eq!(
        recv(&mut laptop).await,
        json!({ "type": "scripts_unsubscribed", "id": 2 })
    );
    put(&app, &alice, "s1", "\"2\"", "Back", INDICATOR).await;
    assert_quiet(&mut laptop).await;
    send(&mut laptop, json!({ "op": "scripts_unsubscribe", "id": 3 })).await;
    assert_eq!(recv(&mut laptop).await["code"], "not_subscribed");
}

#[sqlx::test]
async fn community_scripts_are_open_to_every_user(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;
    put(&app, &alice, "s1", "\"0\"", "Draft name", INDICATOR).await;

    // Never published.
    let own = "/api/v1/scripts/s1/publication";
    assert_eq!(get(&app, own, &alice).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        unpublish_script(&app, &alice, "s1").await.status,
        StatusCode::NOT_FOUND
    );

    let r = publish_script(&app, &alice, "s1", "\"1\"", " Closes ", "Plots the close.").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["title"], "Closes");
    assert_eq!(r.body["description"], "Plots the close.");
    assert_eq!(r.body["author"], "alice");
    assert_eq!(r.body["kind"], "indicator");
    assert_eq!(r.body["version"], 1);
    assert_eq!(r.body["published"], true);
    assert_eq!(r.body["mine"], true);
    assert_eq!(r.body["script_id"], "s1");
    assert_eq!(r.body["source"], INDICATOR);
    let id = r.body["id"].as_str().unwrap().to_owned();
    let one = format!("/api/v1/community/scripts/{id}");

    // Bob sees it, with its source but nothing private about alice.
    let list = get(&app, "/api/v1/community/scripts", &bob).await.body;
    assert_eq!(list["total"], 1);
    let mut keys: Vec<&str> = list["scripts"][0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "author",
            "created_at",
            "description",
            "id",
            "kind",
            "mine",
            "title",
            "updated_at",
            "version"
        ]
    );
    let r = get(&app, &one, &bob).await;
    assert_eq!(r.body["source"], INDICATOR);
    assert_eq!(r.body["mine"], false);
    assert_eq!(r.body["script_id"], Value::Null);
    assert!(!r.body.to_string().contains("example.com"), "{}", r.body);
    // Signed-out visitors see nothing.
    for path in ["/api/v1/community/scripts", one.as_str()] {
        let (status, _) = app.call("GET", path, None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    // The script id is the author's: bob has no script "s1" to publish or withdraw.
    let r = publish_script(&app, &bob, "s1", "\"1\"", "Hijack", "").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(
        unpublish_script(&app, &bob, "s1").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(get(&app, own, &bob).await.status, StatusCode::NOT_FOUND);

    // Saving the script does not touch what is published.
    put(&app, &alice, "s1", "\"1\"", "Draft name", STRATEGY).await;
    assert_eq!(get(&app, &one, &bob).await.body["source"], INDICATOR);

    // Same source: only the texts change. New source: a new version.
    let r = publish_script(&app, &alice, "s1", "\"1\"", "Stale", "").await;
    assert_eq!(r.status, StatusCode::PRECONDITION_FAILED);
    assert_eq!(r.etag(), "\"2\"");
    let r = publish_script(&app, &alice, "s1", "\"2\"", "Longs", "").await;
    assert_eq!(r.body["version"], 2, "{}", r.body);
    assert_eq!(r.body["kind"], "strategy");
    assert_eq!(r.body["id"], id.as_str());
    let r = publish_script(&app, &alice, "s1", "\"2\"", "Longs", "Buys up bars.").await;
    assert_eq!(r.body["version"], 2);
    let r = get(&app, &one, &bob).await;
    assert_eq!(r.body["source"], STRATEGY);
    assert_eq!(r.body["description"], "Buys up bars.");

    // Deleting the script keeps it published; it can still be unpublished.
    delete(&app, &alice, "s1", "\"2\"").await;
    assert_eq!(get(&app, &one, &bob).await.status, StatusCode::OK);
    let r = unpublish_script(&app, &alice, "s1").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["published"], false);
    assert_eq!(r.body["source"], "");
    assert_eq!(
        unpublish_script(&app, &alice, "s1").await.status,
        StatusCode::OK
    );
    for token in [&alice, &bob] {
        assert_eq!(get(&app, &one, token).await.status, StatusCode::NOT_FOUND);
        let list = get(&app, "/api/v1/community/scripts", token).await.body;
        assert_eq!(list, json!({ "scripts": [], "total": 0 }));
    }
    let stored: String = sqlx::query_scalar("SELECT source FROM pine_publications")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(stored, "");
    let r = publish_script(&app, &alice, "s1", "\"3\"", "Gone", "").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Restored and published again: the same entry with a newer version.
    put(&app, &alice, "s1", "\"3\"", "Back", STRATEGY).await;
    let r = publish_script(&app, &alice, "s1", "\"4\"", "Longs", "").await;
    assert_eq!(r.body["version"], 3, "{}", r.body);
    assert_eq!(r.body["id"], id.as_str());
}

#[sqlx::test]
async fn only_sound_scripts_are_published(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;

    put(&app, &alice, "ok", "\"0\"", "Ok", INDICATOR).await;
    let r = call(
        &app,
        "PUT",
        "/api/v1/scripts/ok/publication",
        &alice,
        &[],
        Some(json!({ "title": "x" })),
    )
    .await;
    assert_eq!(r.status, StatusCode::PRECONDITION_REQUIRED);
    let r = publish_script(&app, &alice, "ok", "\"1\"", "  ", "").await;
    assert_eq!(r.body["errors"][0]["field"], "title");
    let r = publish_script(&app, &alice, "ok", "\"1\"", "x", &"d".repeat(2001)).await;
    assert_eq!(r.body["errors"][0]["field"], "description");
    let r = publish_script(&app, &alice, "nope", "\"1\"", "x", "").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    let broken = "//@version=6\nindicator(\"B\")\nplot(nope)\n";
    for (id, source, message) in [
        ("broken", broken, "3:"),
        ("lib", GEO_1, "libraries are published"),
        ("bare", "plot(close)", "indicator() or strategy()"),
    ] {
        put(&app, &alice, id, "\"0\"", id, source).await;
        let r = publish_script(&app, &alice, id, "\"1\"", "x", "").await;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{id}");
        assert_eq!(r.body["errors"][0]["field"], "source");
        assert!(r.first_error().contains(message), "{id}: {}", r.body);
    }

    // The author can import their unpublished library, but nobody else could.
    alice_geo(&app, &alice).await;
    put(&app, &alice, "uses", "\"0\"", "Uses", USES_GEO).await;
    let r = publish_script(&app, &alice, "uses", "\"1\"", "Uses Geo", "").await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        r.first_error().contains("cannot import 'alice/Geo/1'"),
        "{}",
        r.body
    );
    set_published(&app, &alice, "alice/Geo", true).await;
    let r = publish_script(&app, &alice, "uses", "\"1\"", "Uses Geo", "").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    // At most 100 published at once; updating one of them still works.
    sqlx::query(
        "INSERT INTO pine_publications (author_id, script_id, title, kind, source)
         SELECT u.id, 'x' || g, 'x', 'indicator', 'x'
         FROM users u, generate_series(1, 99) g WHERE u.username = 'alice'",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    let r = publish_script(&app, &alice, "ok", "\"1\"", "One more", "").await;
    assert_eq!(r.code(), "limit_reached", "{}", r.body);
    let r = publish_script(&app, &alice, "uses", "\"1\"", "Renamed", "").await;
    assert_eq!(r.body["title"], "Renamed", "{}", r.body);
    unpublish_script(&app, &alice, "x1").await;
    let r = publish_script(&app, &alice, "ok", "\"1\"", "One more", "").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    // The limit is per user.
    put(&app, &bob, "ok", "\"0\"", "Ok", INDICATOR).await;
    let r = publish_script(&app, &bob, "ok", "\"1\"", "Bob's", "").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
}

#[sqlx::test]
async fn searching_and_paging_community_scripts(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;
    let mut ids = Vec::new();
    for (token, id, title, description) in [
        (&alice, "a", "Range Filter", "Trend by range"),
        (&alice, "b", "100% RSI", "Momentum_x"),
        (&bob, "c", "Alice in chains", ""),
    ] {
        put(&app, token, id, "\"0\"", id, INDICATOR).await;
        let r = publish_script(&app, token, id, "\"1\"", title, description).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        ids.push(r.body["id"].as_str().unwrap().to_owned());
    }
    let find = async |params: &str| {
        let path = format!("/api/v1/community/scripts?{params}");
        get(&app, &path, &bob).await
    };

    // Last published first.
    let all = ["Alice in chains", "100% RSI", "Range Filter"];
    assert_eq!(titles(&find("").await.body), all);
    // Title, description and author; case-insensitive; no wildcards.
    assert_eq!(titles(&find("query=TREND").await.body), ["Range Filter"]);
    assert_eq!(titles(&find("query=%25").await.body), ["100% RSI"]);
    assert_eq!(titles(&find("query=_").await.body), ["100% RSI"]);
    assert_eq!(titles(&find("query=nothing").await.body), [""; 0]);
    // Title matches come before author matches, however old they are.
    assert_eq!(titles(&find("query=alice").await.body), all);
    let r = publish_script(&app, &alice, "a", "\"1\"", "Range Filter", "").await;
    assert_eq!(r.body["version"], 1);
    assert_eq!(
        titles(&find("query=alice").await.body),
        ["Alice in chains", "Range Filter", "100% RSI"]
    );

    let page = find("limit=1&offset=1").await.body;
    assert_eq!(titles(&page), ["Alice in chains"]);
    assert_eq!(page["total"], 3);
    let page = find(&format!("ids={},{}", ids[0], ids[1])).await.body;
    assert_eq!(titles(&page), ["Range Filter", "100% RSI"]);
    assert_eq!(find("ids=").await.body["total"], 0);

    for bad in ["limit=0", "limit=101", "offset=-1", "ids=x"] {
        assert_eq!(
            find(bad).await.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{bad}"
        );
    }
    assert_eq!(find("limit=x").await.status, StatusCode::BAD_REQUEST);
}
