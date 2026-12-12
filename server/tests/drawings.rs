//! Drawings sync API integration tests against a real PostgreSQL (`DATABASE_URL`).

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

const BTC: &str = "/api/v1/drawings/BINANCE:BTCUSDT";

fn trend(id: &str, price: f64) -> Value {
    json!({
        "version": 1, "id": id, "kind": "trend_line",
        "points": [{ "time": 1_765_152_000_000_i64, "price": price }, { "time": 1_765_173_600_000_i64, "price": price + 2.5 }],
        "style": { "color": "#F23645FF", "lineStyle": "dashed" }, "locked": false, "visible": true
    })
}

fn hline(id: &str) -> Value {
    json!({ "id": id, "kind": "horizontal_line", "points": [{ "time": 1_765_152_000_000_i64, "price": 99 }], "style": {} })
}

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
}

async fn call(
    app: &TestApp,
    method: &str,
    path: &str,
    token: Option<&str>,
    headers: &[(&str, &str)],
    body: Option<String>,
) -> Res {
    let mut req = Request::builder().method(method).uri(path);
    if let Some(t) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let req = match body {
        Some(b) => req
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(b)),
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
    call(app, "GET", path, Some(token), &[], None).await
}

async fn put(app: &TestApp, path: &str, token: &str, if_match: &str, drawings: Value) -> Res {
    let body = json!({ "drawings": drawings }).to_string();
    call(
        app,
        "PUT",
        path,
        Some(token),
        &[("if-match", if_match)],
        Some(body),
    )
    .await
}

async fn delete(app: &TestApp, path: &str, token: &str, if_match: &str) -> Res {
    call(
        app,
        "DELETE",
        path,
        Some(token),
        &[("if-match", if_match)],
        None,
    )
    .await
}

#[sqlx::test]
async fn crud_with_versions(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;

    // A symbol without drawings is the empty document at version 0.
    let r = get(&app, BTC, &token).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.etag(), "\"0\"");
    assert_eq!(
        r.body,
        json!({ "symbol": "BINANCE:BTCUSDT", "version": 0, "updated_at": null, "drawings": [] })
    );
    assert_eq!(
        get(&app, "/api/v1/drawings", &token).await.body,
        json!({ "symbols": [] })
    );

    // Create: stored exactly as sent (unknown fields included).
    let mut first = trend("a1-1", 100.0);
    first["future_field"] = json!({ "kept": true });
    let r = put(
        &app,
        BTC,
        &token,
        "\"0\"",
        json!([first.clone(), hline("a1-2")]),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.etag(), "\"1\"");
    assert_eq!(r.body["version"], 1);
    assert!(r.body["updated_at"].as_i64().unwrap() > 1_700_000_000_000);
    let r = get(&app, BTC, &token).await;
    assert_eq!(r.etag(), "\"1\"");
    assert_eq!(r.body["drawings"], json!([first, hline("a1-2")]));

    // Conditional GET.
    let r = call(
        &app,
        "GET",
        BTC,
        Some(&token),
        &[("if-none-match", "\"1\"")],
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_MODIFIED);
    assert_eq!(r.etag(), "\"1\"");
    assert_eq!(r.body, Value::Null);
    let r = call(
        &app,
        "GET",
        BTC,
        Some(&token),
        &[("if-none-match", "\"0\"")],
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);

    // Update.
    let r = put(&app, BTC, &token, "\"1\"", json!([trend("a1-1", 105.0)])).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["version"], 2);
    assert_eq!(r.body["drawings"][0]["points"][0]["price"], 105.0);

    // A second symbol, addressed in lower case and URL-encoded.
    let r = put(
        &app,
        "/api/v1/drawings/yahoo%3AAAPL",
        &token,
        "\"0\"",
        json!([hline("x")]),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["symbol"], "YAHOO:AAPL");
    assert_eq!(
        get(&app, "/api/v1/drawings/YAHOO:AAPL", &token).await.body["version"],
        1
    );

    let list = get(&app, "/api/v1/drawings", &token).await.body;
    let summary: Vec<(String, i64, i64)> = list["symbols"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            assert!(s["updated_at"].as_i64().is_some());
            (
                s["symbol"].as_str().unwrap().to_owned(),
                s["version"].as_i64().unwrap(),
                s["count"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("BINANCE:BTCUSDT".to_owned(), 2, 1),
            ("YAHOO:AAPL".to_owned(), 1, 1)
        ]
    );

    // Delete clears the symbol but the version keeps growing.
    let r = delete(&app, BTC, &token, "\"2\"").await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.etag(), "\"3\"");
    assert_eq!(r.body["drawings"], json!([]));
    let r = get(&app, BTC, &token).await;
    assert_eq!(
        (r.body["version"].clone(), r.body["drawings"].clone()),
        (json!(3), json!([]))
    );
    let list = get(&app, "/api/v1/drawings", &token).await.body;
    assert_eq!(list["symbols"][0]["count"], 0);
    assert_eq!(list["symbols"][0]["version"], 3);

    // Drawing again continues from there.
    let r = put(&app, BTC, &token, "\"3\"", json!([hline("again")])).await;
    assert_eq!(r.body["version"], 4);

    // Writing nothing to a symbol that never had drawings stores nothing.
    let eth = "/api/v1/drawings/BINANCE:ETHUSDT";
    let r = put(&app, eth, &token, "\"0\"", json!([])).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["version"], 0);
    let r = delete(&app, eth, &token, "\"0\"").await;
    assert_eq!((r.status, r.etag()), (StatusCode::OK, "\"0\""));
    assert_eq!(
        get(&app, "/api/v1/drawings", &token).await.body["symbols"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[sqlx::test]
async fn stale_writes_conflict(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    put(&app, BTC, &token, "\"0\"", json!([hline("base")])).await;

    // Two devices read version 1; the laptop saves first.
    let laptop = put(
        &app,
        BTC,
        &token,
        "\"1\"",
        json!([hline("base"), hline("laptop")]),
    )
    .await;
    assert_eq!(laptop.body["version"], 2);
    let phone = put(
        &app,
        BTC,
        &token,
        "\"1\"",
        json!([hline("base"), hline("phone")]),
    )
    .await;
    assert_eq!(phone.status, StatusCode::PRECONDITION_FAILED);
    assert_eq!(phone.code(), "version_conflict");
    assert_eq!(phone.etag(), "\"2\"");
    assert!(
        phone.body["detail"]
            .as_str()
            .unwrap()
            .contains("version is 2")
    );
    // Nothing was overwritten.
    let r = get(&app, BTC, &token).await;
    assert_eq!(r.body["drawings"], json!([hline("base"), hline("laptop")]));

    // The phone merges and retries on the current version.
    let r = put(
        &app,
        BTC,
        &token,
        "\"2\"",
        json!([hline("base"), hline("laptop"), hline("phone")]),
    )
    .await;
    assert_eq!(r.body["version"], 3);

    // A stale delete conflicts too, and so does "create" on an existing symbol.
    let r = delete(&app, BTC, &token, "\"2\"").await;
    assert_eq!(
        (r.status, r.etag()),
        (StatusCode::PRECONDITION_FAILED, "\"3\"")
    );
    let r = put(&app, BTC, &token, "\"0\"", json!([hline("new")])).await;
    assert_eq!(
        (r.status, r.etag()),
        (StatusCode::PRECONDITION_FAILED, "\"3\"")
    );
    let r = put(&app, BTC, &token, "\"0\"", json!([])).await;
    assert_eq!(
        (r.status, r.etag()),
        (StatusCode::PRECONDITION_FAILED, "\"3\"")
    );
    // A version from the future on a symbol without drawings.
    let r = put(
        &app,
        "/api/v1/drawings/YAHOO:SPY",
        &token,
        "\"5\"",
        json!([hline("x")]),
    )
    .await;
    assert_eq!(
        (r.status, r.etag()),
        (StatusCode::PRECONDITION_FAILED, "\"0\"")
    );

    // If-Match is required and must be one quoted version.
    let r = call(
        &app,
        "PUT",
        BTC,
        Some(&token),
        &[],
        Some(json!({ "drawings": [] }).to_string()),
    )
    .await;
    assert_eq!(
        (r.status, r.code()),
        (StatusCode::PRECONDITION_REQUIRED, "precondition_required")
    );
    let r = call(&app, "DELETE", BTC, Some(&token), &[], None).await;
    assert_eq!(r.status, StatusCode::PRECONDITION_REQUIRED);
    for bad in ["3", "*", "W/\"3\"", "\"abc\""] {
        let r = put(&app, BTC, &token, bad, json!([])).await;
        assert_eq!(
            (r.status, r.code()),
            (StatusCode::UNPROCESSABLE_ENTITY, "validation_failed"),
            "{bad}"
        );
        assert_eq!(r.body["errors"][0]["field"], "If-Match");
    }
    assert_eq!(get(&app, BTC, &token).await.body["version"], 3);
}

#[sqlx::test]
async fn concurrent_writes_on_one_version_let_exactly_one_win(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    put(&app, BTC, &token, "\"0\"", json!([hline("base")])).await;

    let writes = (0..8).map(|i| {
        let app = &app;
        let token = &token;
        async move { put(app, BTC, token, "\"1\"", json!([hline(&format!("d{i}"))])).await }
    });
    let results = futures_util::future::join_all(writes).await;
    let ok = results
        .iter()
        .filter(|r| r.status == StatusCode::OK)
        .count();
    let conflicts = results
        .iter()
        .filter(|r| r.status == StatusCode::PRECONDITION_FAILED)
        .count();
    assert_eq!((ok, conflicts), (1, 7));
    assert_eq!(get(&app, BTC, &token).await.body["version"], 2);

    // Concurrent creates of a new symbol: one wins as well.
    let spy = "/api/v1/drawings/YAHOO:SPY";
    let creates = (0..4).map(|i| {
        let app = &app;
        let token = &token;
        async move { put(app, spy, token, "\"0\"", json!([hline(&format!("c{i}"))])).await }
    });
    let results = futures_util::future::join_all(creates).await;
    assert_eq!(
        results
            .iter()
            .filter(|r| r.status == StatusCode::OK)
            .count(),
        1
    );
}

#[sqlx::test]
async fn validation_and_limits(pool: PgPool) {
    let app = TestApp::new(pool);
    let (alice, token) = app.user("alice").await;

    // Bad drawings are reported by index; nothing is stored.
    let r = put(
        &app,
        BTC,
        &token,
        "\"0\"",
        json!([
            trend("ok", 1.0),
            { "id": "short", "kind": "ray", "points": [{ "time": 1, "price": 1 }] },
            trend("ok", 2.0),
        ]),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let messages: Vec<&str> = r.body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            assert_eq!(e["field"], "drawings");
            e["message"].as_str().unwrap()
        })
        .collect();
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(messages[0].starts_with("drawing 1: "), "{}", messages[0]);
    assert!(
        messages[1].starts_with("drawing 2: duplicate id"),
        "{}",
        messages[1]
    );
    assert_eq!(get(&app, BTC, &token).await.body["version"], 0);

    // Drawings of a newer format version and unknown kinds are kept as sent.
    let newer = json!({ "version": 2, "id": "v2", "anchors": [1, 2, 3] });
    let r = put(&app, BTC, &token, "\"0\"", json!([newer.clone()])).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["drawings"], json!([newer]));

    // Bad symbols, bodies and sizes.
    let r = get(&app, "/api/v1/drawings/BTCUSDT", &token).await;
    assert_eq!(
        (r.status, r.code()),
        (StatusCode::UNPROCESSABLE_ENTITY, "validation_failed")
    );
    assert_eq!(r.body["errors"][0]["field"], "symbol");
    let r = call(
        &app,
        "PUT",
        BTC,
        Some(&token),
        &[("if-match", "\"1\"")],
        Some("{\"drawings\": [".into()),
    )
    .await;
    assert_eq!(
        (r.status, r.code()),
        (StatusCode::BAD_REQUEST, "bad_request")
    );
    let r = put(&app, BTC, &token, "\"1\"", json!({ "not": "a list" })).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    let mut big = trend("big", 1.0);
    big["style"]["text"] = json!("x".repeat(600 * 1024));
    let r = put(&app, BTC, &token, "\"1\"", json!([big])).await;
    assert_eq!(
        (r.status, r.code()),
        (StatusCode::PAYLOAD_TOO_LARGE, "too_large")
    );
    let mut fits_body_not_document = trend("big", 1.0);
    fits_body_not_document["style"]["text"] = json!("x".repeat(520 * 1024));
    let r = put(&app, BTC, &token, "\"1\"", json!([fits_body_not_document])).await;
    assert_eq!(
        (r.status, r.code()),
        (StatusCode::PAYLOAD_TOO_LARGE, "too_large")
    );

    let many: Vec<Value> = (0..1001).map(|i| hline(&format!("h{i}"))).collect();
    let r = put(&app, BTC, &token, "\"1\"", json!(many)).await;
    assert_eq!(
        (r.status, r.code()),
        (StatusCode::UNPROCESSABLE_ENTITY, "limit_reached")
    );
    let fine: Vec<Value> = (0..1000).map(|i| hline(&format!("h{i}"))).collect();
    let r = put(&app, BTC, &token, "\"1\"", json!(fine)).await;
    assert_eq!(r.status, StatusCode::OK);

    // At most 2000 symbols with drawings; empty documents do not count.
    sqlx::query(
        "INSERT INTO chart_drawings (user_id, symbol, version, drawings)
         SELECT $1, 'TEST:S' || n, 1, '[{\"id\":\"x\"}]'::jsonb FROM generate_series(1, 1999) n",
    )
    .bind(alice)
    .execute(&app.pool)
    .await
    .unwrap();
    let spy = "/api/v1/drawings/YAHOO:SPY";
    let r = put(&app, spy, &token, "\"0\"", json!([hline("x")])).await;
    assert_eq!(
        (r.status, r.code()),
        (StatusCode::UNPROCESSABLE_ENTITY, "limit_reached")
    );
    // Existing symbols can still be changed.
    let r = put(&app, BTC, &token, "\"2\"", json!([hline("y")])).await;
    assert_eq!(r.status, StatusCode::OK);
    // Clearing one frees a slot.
    let r = delete(&app, "/api/v1/drawings/TEST:S1", &token, "\"1\"").await;
    assert_eq!(r.status, StatusCode::OK);
    let r = put(&app, spy, &token, "\"0\"", json!([hline("x")])).await;
    assert_eq!(r.status, StatusCode::OK);
}

#[sqlx::test]
async fn drawings_are_private(pool: PgPool) {
    let app = TestApp::new(pool);
    let (alice, alice_token) = app.user("alice").await;
    let (_, bob_token) = app.user("bob").await;
    put(&app, BTC, &alice_token, "\"0\"", json!([hline("mine")])).await;

    let r = get(&app, BTC, &bob_token).await;
    assert_eq!(
        (r.body["version"].clone(), r.body["drawings"].clone()),
        (json!(0), json!([]))
    );
    assert_eq!(
        get(&app, "/api/v1/drawings", &bob_token).await.body,
        json!({ "symbols": [] })
    );
    // Bob's own write does not touch Alice's document.
    put(&app, BTC, &bob_token, "\"0\"", json!([hline("his")])).await;
    assert_eq!(
        get(&app, BTC, &alice_token).await.body["drawings"],
        json!([hline("mine")])
    );

    for (method, path) in [("GET", "/api/v1/drawings"), ("GET", BTC), ("DELETE", BTC)] {
        let r = call(&app, method, path, None, &[("if-match", "\"1\"")], None).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{method} {path}");
    }

    // Deleting the user deletes their drawings.
    sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(alice)
        .execute(&app.pool)
        .await
        .unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM chart_drawings")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(left, 1);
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

/// Asserts that nothing else is queued: a ping is answered first.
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
        send(ws, json!({ "op": "drawings_subscribe", "id": 1 })).await;
        assert_eq!(
            recv(ws).await,
            json!({ "type": "drawings_subscribed", "id": 1 })
        );
    }

    put(&app, BTC, &alice, "\"0\"", json!([hline("a"), hline("b")])).await;
    assert_eq!(
        recv(&mut laptop).await,
        json!({ "type": "drawings_changed", "symbol": "BINANCE:BTCUSDT", "version": 1, "count": 2 })
    );
    delete(&app, BTC, &alice, "\"1\"").await;
    assert_eq!(
        recv(&mut laptop).await,
        json!({ "type": "drawings_changed", "symbol": "BINANCE:BTCUSDT", "version": 2, "count": 0 })
    );
    // Not subscribed, or another user: nothing.
    assert_quiet(&mut phone).await;
    assert_quiet(&mut other).await;
    // Failed writes notify nobody.
    put(&app, BTC, &alice, "\"1\"", json!([hline("stale")])).await;
    assert_quiet(&mut laptop).await;

    // After unsubscribing, writes are silent again.
    send(
        &mut laptop,
        json!({ "op": "drawings_unsubscribe", "id": 2 }),
    )
    .await;
    assert_eq!(
        recv(&mut laptop).await,
        json!({ "type": "drawings_unsubscribed", "id": 2 })
    );
    put(&app, BTC, &alice, "\"2\"", json!([hline("c")])).await;
    assert_quiet(&mut laptop).await;
    send(
        &mut laptop,
        json!({ "op": "drawings_unsubscribe", "id": 3 }),
    )
    .await;
    let err = recv(&mut laptop).await;
    assert_eq!(
        (err["type"].clone(), err["code"].clone()),
        (json!("error"), json!("not_subscribed"))
    );

    // Subscribing again works (the channel was dropped when nobody listened).
    send(&mut phone, json!({ "op": "drawings_subscribe" })).await;
    assert_eq!(
        recv(&mut phone).await,
        json!({ "type": "drawings_subscribed" })
    );
    put(&app, BTC, &alice, "\"3\"", json!([])).await;
    assert_eq!(recv(&mut phone).await["version"], 4);
}
