//! Watchlist and chart layout API integration tests against a real PostgreSQL
//! (`DATABASE_URL`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use common::TestApp;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio_tungstenite::tungstenite::Message;

const LISTS: &str = "/api/v1/watchlists";
const LIST: &str = "/api/v1/watchlists/default";
const LAYOUTS: &str = "/api/v1/layouts";
const LAYOUT: &str = "/api/v1/layouts/default";

/// Status, `ETag` and body. `version` goes into `If-None-Match` for `GET`, else `If-Match`.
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
        let name = if method == "GET" {
            header::IF_NONE_MATCH
        } else {
            header::IF_MATCH
        };
        req = req.header(name, format!("\"{v}\""));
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

async fn put(
    app: &TestApp,
    path: &str,
    token: &str,
    version: i64,
    body: &Value,
) -> (StatusCode, String, Value) {
    call(app, "PUT", path, token, Some(version), Some(body.clone())).await
}

fn items(symbols: &[&str]) -> Value {
    symbols
        .iter()
        .map(|s| json!({ "type": "symbol", "symbol": s }))
        .collect()
}

fn layout(symbol: &str) -> Value {
    json!({
        "version": 1,
        "grid": { "kind": "columns", "charts": ["default", "chart-2"] },
        "sync": { "symbol": false, "interval": false, "crosshair": true, "time": false },
        "charts": [
            { "id": "default", "symbol": symbol, "timeframe": "1D", "future": { "x": 1.5 },
              "indicators": [{ "uid": "$volume", "ref": { "kind": "volume" }, "visible": true }] },
            { "id": "chart-2", "symbol": "ALPACA:AAPL", "timeframe": "60" }
        ]
    })
}

#[sqlx::test]
async fn watchlists_are_versioned_and_private(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;

    let (status, _, _) = call(&app, "GET", LIST, &alice, None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, _, body) = call(&app, "GET", LISTS, &alice, None, None).await;
    assert_eq!(body, json!({ "watchlists": [] }));

    let first = json!([
        { "type": "section", "title": "Crypto" },
        { "type": "symbol", "symbol": "BINANCE:BTCUSDT", "color": "red" },
        { "type": "note", "text": "newer" }
    ]);
    let input = json!({ "items": first });
    let (status, etag, body) = put(&app, LIST, &alice, 0, &input).await;
    assert_eq!((status, etag.as_str()), (StatusCode::OK, "\"1\""), "{body}");
    assert_eq!((&body["name"], &body["items"]), (&json!("Default"), &first));
    assert_eq!(body["deleted"], false);

    // A second device that thinks there is nothing yet.
    let (status, etag, body) = put(&app, LIST, &alice, 0, &input).await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED);
    assert_eq!(
        (etag.as_str(), &body["code"]),
        ("\"1\"", &json!("version_conflict"))
    );

    let second = json!({ "name": "Main", "items": items(&["A:B"]) });
    let (status, etag, _) = put(&app, LIST, &alice, 1, &second).await;
    assert_eq!((status, etag.as_str()), (StatusCode::OK, "\"2\""));
    let empty = json!({ "items": [] });
    let (status, _, _) = put(&app, LIST, &alice, 1, &empty).await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED);

    let (status, _, _) = call(&app, "GET", LIST, &alice, Some(2), None).await;
    assert_eq!(status, StatusCode::NOT_MODIFIED);
    let (_, etag, body) = call(&app, "GET", LIST, &alice, Some(1), None).await;
    assert_eq!((etag.as_str(), &body["name"]), ("\"2\"", &json!("Main")));

    // An empty list is a list; the name stays.
    let (_, _, body) = put(&app, LIST, &alice, 2, &empty).await;
    assert_eq!(
        (&body["name"], &body["items"]),
        (&json!("Main"), &json!([]))
    );

    // Bob sees nothing of it and has his own `default`.
    let (status, _, _) = call(&app, "GET", LIST, &bob, None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let bobs = json!({ "items": items(&["C:D"]) });
    let (status, etag, _) = put(&app, LIST, &bob, 3, &bobs).await;
    assert_eq!(
        (status, etag.as_str()),
        (StatusCode::PRECONDITION_FAILED, "\"0\"")
    );
    let (status, _, _) = put(&app, LIST, &bob, 0, &bobs).await;
    assert_eq!(status, StatusCode::OK);
    let (_, _, body) = call(&app, "GET", LIST, &alice, None, None).await;
    assert_eq!(body["items"], json!([]));
    let (status, _, _) = call(&app, "GET", LIST, "nonsense", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn layouts_come_back_as_written(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;

    let doc = layout("BINANCE:BTCUSDT");
    let input = json!({ "name": "Layout", "layout": doc });
    let (status, etag, body) = put(&app, LAYOUT, &alice, 0, &input).await;
    assert_eq!((status, etag.as_str()), (StatusCode::OK, "\"1\""), "{body}");
    let (_, _, body) = call(&app, "GET", LAYOUT, &alice, None, None).await;
    assert_eq!(body["layout"], doc);
    // The two kinds do not share ids.
    let (status, _, _) = call(&app, "GET", LIST, &alice, None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = call(&app, "GET", LAYOUT, &bob, None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A newer format is kept, whatever is in it.
    let newer = json!({ "version": 9, "tabs": [{ "a": null }] });
    let (status, _, body) = put(&app, LAYOUT, &alice, 1, &json!({ "layout": newer })).await;
    assert_eq!((status, &body["layout"]), (StatusCode::OK, &newer));
}

#[sqlx::test]
async fn several_documents_deletes_and_limits(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;
    let one = json!({ "layout": layout("A:B") });
    let work = format!("{LAYOUTS}/work");
    put(&app, LAYOUT, &alice, 0, &one).await;
    put(&app, &work, &alice, 0, &one).await;

    // Not the one every app shows.
    let (status, _, _) = call(&app, "DELETE", LAYOUT, &alice, Some(1), None).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _, _) = call(&app, "DELETE", &work, &bob, Some(1), None).await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED);
    let (status, _, _) = call(&app, "DELETE", &work, &alice, Some(7), None).await;
    assert_eq!(status, StatusCode::PRECONDITION_FAILED);
    let (status, etag, body) = call(&app, "DELETE", &work, &alice, Some(1), None).await;
    assert_eq!((status, etag.as_str()), (StatusCode::OK, "\"2\""));
    assert_eq!(
        (&body["deleted"], &body["layout"]),
        (&json!(true), &json!({}))
    );
    let (_, _, body) = call(&app, "GET", LAYOUTS, &alice, None, None).await;
    assert_eq!(body["layouts"][0]["id"], "default");
    assert_eq!(body["layouts"][1]["id"], "work");
    assert_eq!(body["layouts"][1]["deleted"], true);

    // Deleted: no rename, no second delete, but writing it brings it back.
    let rename = json!({ "name": "Work" });
    let (status, _, _) = put(&app, &work, &alice, 2, &rename).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = call(&app, "DELETE", &work, &alice, Some(2), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, body) = put(&app, &work, &alice, 2, &one).await;
    assert_eq!(
        (status, &body["deleted"], &body["version"]),
        (StatusCode::OK, &json!(false), &json!(3))
    );
    let (_, _, body) = put(&app, &work, &alice, 3, &rename).await;
    assert_eq!(
        (&body["name"], &body["layout"]),
        (&json!("Work"), &one["layout"])
    );

    // Two exist; the 51st is refused, a change of an old one is not.
    for i in 2..50 {
        let (status, _, _) = put(&app, &format!("{LAYOUTS}/l{i}"), &alice, 0, &one).await;
        assert_eq!(status, StatusCode::OK, "{i}");
    }
    let (status, _, body) = put(&app, &format!("{LAYOUTS}/more"), &alice, 0, &one).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "limit_reached");
    let (status, _, _) = put(&app, LAYOUT, &alice, 1, &one).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = put(&app, LIST, &alice, 0, &json!({ "items": [] })).await;
    assert_eq!(status, StatusCode::OK, "watchlists count on their own");
}

#[sqlx::test]
async fn refuses_bad_requests(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let good = json!({ "items": items(&["A:B"]) });

    let (status, _, _) = call(&app, "PUT", LIST, &alice, None, Some(good.clone())).await;
    assert_eq!(status, StatusCode::PRECONDITION_REQUIRED);
    let (status, _, _) = put(&app, &format!("{LISTS}/a.b"), &alice, 0, &good).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    for (path, bad) in [
        (LIST, json!({})),
        (LIST, json!({ "name": " ", "items": [] })),
        (LIST, json!({ "items": [{ "symbol": "A:B" }] })),
        (LIST, json!({ "items": items(&["A:B", "A:B"]) })),
        (LAYOUT, json!({ "layout": { "version": 1 } })),
        (LAYOUT, json!({ "layout": [] })),
    ] {
        let (status, _, body) = put(&app, path, &alice, 0, &bad).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
        assert_eq!(body["code"], "validation_failed", "{bad}");
    }
    let (status, _, _) = put(&app, LIST, &alice, 0, &json!({ "items": 1 })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Over the size of a document, and over that of the whole request.
    for size in [512 * 1024, 600 * 1024] {
        let big = json!({ "items": [{ "type": "note", "text": "x".repeat(size) }] });
        let (status, _, body) = put(&app, LIST, &alice, 0, &big).await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(body["code"], "too_large");
    }
}

#[sqlx::test]
async fn one_of_two_concurrent_writes_wins(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (a, b) = (
        json!({ "items": items(&["A:A"]) }),
        json!({ "items": items(&["B:B"]) }),
    );
    for version in [0, 1] {
        let (x, y) = tokio::join!(
            put(&app, LIST, &alice, version, &a),
            put(&app, LIST, &alice, version, &b)
        );
        let mut both = [x.0, y.0];
        both.sort();
        assert_eq!(both, [StatusCode::OK, StatusCode::PRECONDITION_FAILED]);
    }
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
async fn websocket_notifies_the_users_subscribed_connections(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;
    let url = app.serve().await;
    let mut laptop = connect(&url, &alice).await;
    let mut phone = connect(&url, &alice).await;
    let mut other = connect(&url, &bob).await;
    for ws in [&mut laptop, &mut other] {
        send(ws, json!({ "op": "workspace_subscribe", "id": 1 })).await;
        assert_eq!(
            recv(ws).await,
            json!({ "type": "workspace_subscribed", "id": 1 })
        );
    }

    let list = json!({ "items": items(&["A:B"]) });
    put(&app, LIST, &alice, 0, &list).await;
    assert_eq!(
        recv(&mut laptop).await,
        json!({ "type": "workspace_changed", "kind": "watchlist", "id": "default", "version": 1, "deleted": false })
    );
    let work = format!("{LAYOUTS}/work");
    put(&app, &work, &alice, 0, &json!({ "layout": layout("A:B") })).await;
    assert_eq!(recv(&mut laptop).await["kind"], "layout");
    call(&app, "DELETE", &work, &alice, Some(1), None).await;
    assert_eq!(
        recv(&mut laptop).await,
        json!({ "type": "workspace_changed", "kind": "layout", "id": "work", "version": 2, "deleted": true })
    );
    // Failed writes notify nobody.
    put(&app, LIST, &alice, 0, &list).await;
    for ws in [&mut laptop, &mut phone, &mut other] {
        assert_quiet(ws).await;
    }

    send(
        &mut laptop,
        json!({ "op": "workspace_unsubscribe", "id": 2 }),
    )
    .await;
    assert_eq!(
        recv(&mut laptop).await,
        json!({ "type": "workspace_unsubscribed", "id": 2 })
    );
    put(&app, LIST, &alice, 1, &list).await;
    assert_quiet(&mut laptop).await;
    send(
        &mut laptop,
        json!({ "op": "workspace_unsubscribe", "id": 3 }),
    )
    .await;
    assert_eq!(recv(&mut laptop).await["code"], "not_subscribed");
}
