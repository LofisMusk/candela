//! Alerts API and engine against a real PostgreSQL: CRUD and validation,
//! price and Pine alerts on mock market streams, restart warm-up, expiry,
//! WebSocket notices and delivery to a mocked ntfy server.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use axum::http::StatusCode;
use candela_model::Bar;
use common::{TestApp, eventually, now_ms};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio_tungstenite::tungstenite::Message;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

const ALERTS: &str = "/api/v1/alerts";
const MINUTE: i64 = 60_000;

fn minute_now() -> i64 {
    now_ms().div_euclid(MINUTE) * MINUTE
}

fn bar(time: i64, close: f64) -> Bar {
    Bar {
        time,
        open: close,
        high: close,
        low: close,
        close,
        volume: 1.0,
    }
}

/// `closes.len()` closed 1-minute bars ending one minute before `end`.
fn history(end: i64, closes: &[f64]) -> Vec<Bar> {
    let n = closes.len() as i64;
    closes
        .iter()
        .enumerate()
        .map(|(i, c)| bar(end - (n - i as i64) * MINUTE, *c))
        .collect()
}

async fn create(app: &TestApp, token: &str, body: Value) -> (StatusCode, Value) {
    app.post(ALERTS, token, body).await
}

fn price_alert(condition: Value) -> Value {
    json!({
        "symbol": "BINANCE:BTCUSDT",
        "timeframe": "1",
        "condition": condition,
        "frequency": "once_per_bar",
        "channels": [],
    })
}

/// Waits until the alert's task is subscribed (upstream open) and warmed up
/// (nothing else to wait for: the hub buffers updates during warm-up).
async fn wait_streaming(app: &TestApp, ticker: &str) {
    eventually("the upstream stream", || async {
        app.mocks.binance.streams(ticker).then_some(())
    })
    .await;
}

async fn triggers(app: &TestApp, token: &str, id: &str) -> Vec<Value> {
    let (status, page) = app.get(&format!("{ALERTS}/{id}/triggers"), token).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    page["triggers"].as_array().unwrap().clone()
}

#[sqlx::test]
async fn crud_and_validation(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;

    let (status, a) = create(
        &app,
        &alice,
        json!({
            "name": " BTC breakout ",
            "symbol": "binance:BTCUSDT",
            "timeframe": "60",
            "condition": { "type": "crossing_up", "value": 100000 },
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{a}");
    assert_eq!(a["name"], "BTC breakout");
    assert_eq!(a["symbol"], "BINANCE:BTCUSDT");
    assert_eq!(a["frequency"], "once");
    assert_eq!(a["state"], "active");
    assert_eq!(
        a["channels"],
        json!(["ntfy", "web_push", "unified_push", "email"])
    );
    assert_eq!(a["error"], Value::Null);
    assert_eq!(a["trigger_count"], 0);
    let id = a["id"].as_str().unwrap().to_owned();
    let url = format!("{ALERTS}/{id}");

    // Bad inputs.
    let bad = [
        (
            json!({ "symbol": "nope", "timeframe": "1", "condition": { "type": "greater_than", "value": 1 } }),
            "symbol",
        ),
        (
            json!({ "symbol": "BINANCE:BTCUSDT", "timeframe": "7X", "condition": { "type": "greater_than", "value": 1 } }),
            "timeframe",
        ),
        (
            json!({ "symbol": "BINANCE:BTCUSDT", "timeframe": "1", "condition": { "type": "entering_channel", "lower": 2, "upper": 1 } }),
            "condition.upper",
        ),
        (
            json!({ "symbol": "BINANCE:BTCUSDT", "timeframe": "1", "condition": { "type": "moving_up", "percent": 1, "bars": 0 } }),
            "condition.bars",
        ),
        (
            json!({ "symbol": "BINANCE:BTCUSDT", "timeframe": "1", "condition": { "type": "less_than", "value": 1 }, "expires_at": 1 }),
            "expires_at",
        ),
        (
            json!({ "symbol": "BINANCE:BTCUSDT", "timeframe": "1", "condition": { "type": "less_than", "value": 1 }, "name": "x".repeat(101) }),
            "name",
        ),
        (
            json!({ "symbol": "BINANCE:BTCUSDT", "timeframe": "1", "condition": { "type": "pine", "source": "//@version=6\nindicator(\"x\")\nplot(close +)\n", "trigger": { "type": "any_alert_call" } } }),
            "condition.source",
        ),
        (
            json!({ "symbol": "BINANCE:BTCUSDT", "timeframe": "1", "condition": { "type": "pine", "source": "//@version=6\nindicator(\"x\")\nplot(close)\n", "trigger": { "type": "any_alert_call" } } }),
            "condition.source",
        ),
        (
            json!({ "symbol": "BINANCE:BTCUSDT", "timeframe": "1", "condition": { "type": "pine", "source": "//@version=6\nindicator(\"x\")\nalertcondition(close > open)\n", "trigger": { "type": "alert_condition", "id": 1 } } }),
            "condition.trigger.id",
        ),
    ];
    for (body, field) in bad {
        let (status, err) = create(&app, &alice, body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{err}");
        assert_eq!(err["errors"][0]["field"], field, "{err}");
    }
    let (status, err) = create(
        &app,
        &alice,
        json!({ "symbol": "BINANCE:MISSING", "timeframe": "1", "condition": { "type": "less_than", "value": 1 } }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(err["code"], "unknown_symbol");
    let (status, _) = create(
        &app,
        &alice,
        json!({ "symbol": "BINANCE:BTCUSDT", "timeframe": "1", "condition": { "type": "less_than", "value": 1 }, "extra": 1 }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Read.
    let (status, list) = app.get(ALERTS, &alice).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["alerts"].as_array().unwrap().len(), 1);
    assert_eq!(app.get(&url, &alice).await.1, a);
    assert_eq!(app.get(&url, &bob).await.0, StatusCode::NOT_FOUND);
    assert_eq!(app.get(ALERTS, &bob).await.1["alerts"], json!([]));

    // Update: only the named fields change.
    let expires = now_ms() + 3_600_000;
    let (status, u) = app
        .call(
            "PATCH",
            &url,
            Some(&alice),
            Some(json!({
                "condition": { "type": "moving_down", "percent": 2.5, "bars": 10 },
                "frequency": "once_per_minute",
                "channels": ["email", "ntfy", "email"],
                "message": "{{ticker}} dropped to {{close}}",
                "expires_at": expires,
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{u}");
    assert_eq!(u["name"], "BTC breakout");
    assert_eq!(u["timeframe"], "60");
    assert_eq!(
        u["condition"],
        json!({ "type": "moving_down", "percent": 2.5, "bars": 10 })
    );
    assert_eq!(u["frequency"], "once_per_minute");
    assert_eq!(u["channels"], json!(["ntfy", "email"]));
    assert_eq!(u["expires_at"], expires);
    let (status, u) = app
        .call(
            "PATCH",
            &url,
            Some(&alice),
            Some(json!({ "expires_at": null })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(u["expires_at"], Value::Null);
    let (status, _) = app
        .call("PATCH", &url, Some(&bob), Some(json!({ "name": "mine" })))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, err) = app
        .call(
            "PATCH",
            &url,
            Some(&alice),
            Some(json!({ "symbol": "BINANCE:MISSING" })),
        )
        .await;
    assert_eq!(
        (status, err["code"].as_str()),
        (StatusCode::NOT_FOUND, Some("unknown_symbol"))
    );

    // Pause and resume (both idempotent).
    let (status, p) = app.post(&format!("{url}/pause"), &alice, json!({})).await;
    assert_eq!(
        (status, p["state"].as_str()),
        (StatusCode::OK, Some("paused"))
    );
    let (_, p) = app.post(&format!("{url}/pause"), &alice, json!({})).await;
    assert_eq!(p["state"], "paused");
    let (status, r) = app.post(&format!("{url}/resume"), &alice, json!({})).await;
    assert_eq!(
        (status, r["state"].as_str()),
        (StatusCode::OK, Some("active"))
    );
    let (_, r) = app.post(&format!("{url}/resume"), &alice, json!({})).await;
    assert_eq!(r["state"], "active");
    assert_eq!(
        app.post(&format!("{url}/pause"), &bob, json!({})).await.0,
        StatusCode::NOT_FOUND
    );

    // A passed expiry blocks resume until it is changed.
    sqlx::query("UPDATE alerts SET state = 'expired', expires_at = now() - interval '1 minute'")
        .execute(&app.pool)
        .await
        .unwrap();
    let (status, err) = app.post(&format!("{url}/resume"), &alice, json!({})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(err["errors"][0]["field"], "expires_at");
    // Other changes still work with the old expiry in place.
    let (status, _) = app
        .call("PATCH", &url, Some(&alice), Some(json!({ "name": "old" })))
        .await;
    assert_eq!(status, StatusCode::OK);

    // Delete.
    assert_eq!(
        app.call("DELETE", &url, Some(&bob), None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.call("DELETE", &url, Some(&alice), None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(app.get(&url, &alice).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        app.call("DELETE", &url, Some(&alice), None).await.0,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test]
async fn trigger_log_pages(pool: PgPool) {
    let app = TestApp::new(pool);
    let (user, token) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;
    let mut ids = Vec::new();
    for value in [1, 2] {
        let (status, a) = create(
            &app,
            &token,
            json!({ "symbol": "BINANCE:BTCUSDT", "timeframe": "1D", "condition": { "type": "greater_than", "value": value }, "channels": [] }),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let id: uuid::Uuid = a["id"].as_str().unwrap().parse().unwrap();
        // Paused so the engine does not write meanwhile.
        app.post(&format!("{ALERTS}/{id}/pause"), &token, json!({}))
            .await;
        ids.push(id);
    }
    for i in 0..5_i64 {
        sqlx::query(
            "INSERT INTO alert_triggers (alert_id, user_id, fired_at, bar_time, price, message)
             VALUES ($1, $2, now(), $3, $4, $5)",
        )
        .bind(ids[(i % 2) as usize])
        .bind(user)
        .bind(i)
        .bind(i as f64)
        .bind(format!("m{i}"))
        .execute(&app.pool)
        .await
        .unwrap();
    }
    let first = format!("{ALERTS}/{}/triggers", ids[0]);
    let (_, page) = app.get(&format!("{first}?limit=2"), &token).await;
    let msgs: Vec<&str> = page["triggers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["message"].as_str().unwrap())
        .collect();
    assert_eq!(msgs, ["m4", "m2"]);
    let before = page["next_before"].as_i64().unwrap();
    let (_, page) = app
        .get(&format!("{first}?limit=2&before={before}"), &token)
        .await;
    assert_eq!(page["triggers"][0]["message"], "m0");
    assert_eq!(page["triggers"][0]["delivery"], Value::Null);
    assert!(page.get("next_before").is_none());

    let (_, log) = app.get(&format!("{ALERTS}/log?limit=10"), &token).await;
    assert_eq!(log["triggers"].as_array().unwrap().len(), 5);
    assert_eq!(log["triggers"][0]["message"], "m4");
    assert_eq!(log["triggers"][1]["alert_id"], ids[1].to_string());
    let (_, log) = app.get(&format!("{ALERTS}/log"), &bob).await;
    assert_eq!(log["triggers"], json!([]));
    assert_eq!(app.get(&first, &bob).await.0, StatusCode::NOT_FOUND);
    let (status, _) = app.get(&format!("{ALERTS}/log?limit=0"), &token).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test]
async fn price_alert_fires_once_per_bar_and_delivers(pool: PgPool) {
    let mock = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "x" })))
        .mount(&mock)
        .await;
    let ntfy = format!("{}/", mock.uri());
    let app = TestApp::with_env(pool, &[("CANDELA_NTFY_URL", ntfy.as_str())]);
    let (_, token) = app.user("alice").await;
    // Creates the user's ntfy topic.
    let (_, settings) = app.get("/api/v1/notifications/settings", &token).await;
    let topic = settings["ntfy"]["topic"].as_str().unwrap().to_owned();

    let now = minute_now();
    // The previous close is 99.
    app.mocks
        .binance
        .set_history("BTCUSDT", history(now, &[95.0, 97.0, 99.0]));
    let mut body = price_alert(json!({ "type": "crossing_up", "value": 100 }));
    body["channels"] = json!(["ntfy"]);
    let (status, a) = create(&app, &token, body).await;
    assert_eq!(status, StatusCode::CREATED, "{a}");
    let id = a["id"].as_str().unwrap().to_owned();
    wait_streaming(&app, "BTCUSDT").await;

    let b = &app.mocks.binance;
    b.minute("BTCUSDT", bar(now, 99.5)); // below
    b.minute("BTCUSDT", bar(now, 100.5)); // crosses: fires
    b.minute("BTCUSDT", bar(now, 101.0)); // same bar: no
    b.minute("BTCUSDT", bar(now + MINUTE, 102.0)); // previous close 101: no cross

    let fired = eventually("one trigger", || async {
        let t = triggers(&app, &token, &id).await;
        (!t.is_empty()).then_some(t)
    })
    .await;
    assert_eq!(fired.len(), 1);
    assert_eq!(fired[0]["price"], 100.5);
    assert_eq!(fired[0]["bar_time"], now);
    assert_eq!(fired[0]["message"], "Crossing Up 100 at 100.5");

    let delivery = eventually("the delivery report", || async {
        let t = triggers(&app, &token, &id).await;
        let d = t[0]["delivery"].clone();
        (!d.is_null()).then_some(d)
    })
    .await;
    assert_eq!(delivery["channels"][0]["channel"], "ntfy");
    assert_eq!(delivery["channels"][0]["status"], "sent");
    let requests = mock.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    let published: Value = serde_json::from_slice(&requests[0].body).unwrap();
    assert_eq!(published["topic"], topic.as_str());
    assert_eq!(published["title"], "BINANCE:BTCUSDT: Crossing Up 100");
    assert_eq!(published["message"], "Crossing Up 100 at 100.5");

    // Nothing more fires; the alert stays active and counts the trigger.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(triggers(&app, &token, &id).await.len(), 1);
    let (_, a) = app.get(&format!("{ALERTS}/{id}"), &token).await;
    assert_eq!(a["state"], "active");
    assert_eq!(a["trigger_count"], 1);
    assert!(a["last_triggered_at"].as_i64().is_some());
}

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

#[sqlx::test]
async fn once_alert_triggers_stops_and_notifies(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let url = app.serve().await;
    let mut ws = connect(&url, &token).await;
    send(&mut ws, json!({ "op": "alerts_subscribe", "id": 1 })).await;
    assert_eq!(
        recv(&mut ws).await,
        json!({ "type": "alerts_subscribed", "id": 1 })
    );

    let mut body = price_alert(json!({ "type": "greater_than", "value": 10 }));
    body["frequency"] = json!("once");
    body["message"] = json!("{{ticker}} at {{close}} on {{interval}}");
    let (_, a) = create(&app, &token, body).await;
    let id = a["id"].as_str().unwrap().to_owned();
    let created = recv(&mut ws).await;
    assert_eq!(created["type"], "alert_state");
    assert_eq!(created["alert"], a);

    wait_streaming(&app, "BTCUSDT").await;
    let now = minute_now();
    app.mocks.binance.minute("BTCUSDT", bar(now, 9.0));
    app.mocks.binance.minute("BTCUSDT", bar(now, 11.0));
    app.mocks.binance.minute("BTCUSDT", bar(now, 12.0));

    let fired = recv(&mut ws).await;
    assert_eq!(fired["type"], "alert_triggered", "{fired}");
    assert_eq!(fired["alert_id"], id.as_str());
    assert_eq!(fired["trigger"]["message"], "BTCUSDT at 11 on 1");
    assert_eq!(fired["trigger"]["delivery"], Value::Null);
    let state = recv(&mut ws).await;
    assert_eq!(state["type"], "alert_state");
    assert_eq!(state["alert"]["state"], "triggered");
    assert_eq!(state["alert"]["trigger_count"], 1);

    eventually("the task to stop", || async {
        (app.state.alerts.running() == 0).then_some(())
    })
    .await;
    assert_eq!(triggers(&app, &token, &id).await.len(), 1);

    // Deleting tells the socket too.
    app.call("DELETE", &format!("{ALERTS}/{id}"), Some(&token), None)
        .await;
    assert_eq!(
        recv(&mut ws).await,
        json!({ "type": "alert_deleted", "alert_id": id })
    );
}

const BREAKOUT: &str = "//@version=6
indicator(\"Breakout\")
alertcondition(close > ta.highest(high, 5)[1], \"Breakout\", \"{{ticker}} broke out at {{close}} on {{interval}}\")
";

#[sqlx::test]
async fn pine_alert_warms_up_from_history_after_a_restart(pool: PgPool) {
    let now = minute_now();
    // The highest high of the last five bars is 120 (three bars ago).
    let past = history(now, &[100.0, 100.0, 100.0, 120.0, 100.0, 100.0]);
    let body = json!({
        "symbol": "BINANCE:BTCUSDT",
        "timeframe": "1",
        "condition": { "type": "pine", "source": BREAKOUT, "trigger": { "type": "alert_condition", "id": 0 } },
        "frequency": "once_per_bar_close",
        "channels": [],
    });

    let first = TestApp::new(pool.clone());
    let (_, token) = first.user("alice").await;
    first.mocks.binance.set_history("BTCUSDT", past.clone());
    let (status, a) = create(&first, &token, body).await;
    assert_eq!(status, StatusCode::CREATED, "{a}");
    let id = a["id"].as_str().unwrap().to_owned();
    wait_streaming(&first, "BTCUSDT").await;
    drop(first);

    // The restarted server loads the alert and warms it from history.
    let app = TestApp::new(pool);
    app.mocks.binance.set_history("BTCUSDT", past);
    eventually("the alert to start", || async {
        (app.state.alerts.running() == 1).then_some(())
    })
    .await;
    wait_streaming(&app, "BTCUSDT").await;
    let b = &app.mocks.binance;
    // 115 is below the 120 from history: nothing at this close.
    b.minute("BTCUSDT", bar(now, 115.0));
    // The next bar breaks out on a tick, but fires only when it closes.
    b.minute("BTCUSDT", bar(now + MINUTE, 125.0));
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(triggers(&app, &token, &id).await.is_empty());
    b.minute("BTCUSDT", bar(now + 2 * MINUTE, 90.0));

    let fired = eventually("the breakout", || async {
        let t = triggers(&app, &token, &id).await;
        (!t.is_empty()).then_some(t)
    })
    .await;
    assert_eq!(fired.len(), 1);
    assert_eq!(fired[0]["bar_time"], now + MINUTE);
    assert_eq!(fired[0]["message"], "BTCUSDT broke out at 125 on 1");
}

#[sqlx::test]
async fn runaway_pine_script_is_paused_with_an_error(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let source = "//@version=6
indicator(\"Spin\")
var n = 0
if close > 100
    while true
        n += 1
alertcondition(n > 0, \"Spun\")
";
    let (status, a) = create(
        &app,
        &token,
        json!({
            "symbol": "BINANCE:BTCUSDT",
            "timeframe": "1",
            "condition": { "type": "pine", "source": source, "trigger": { "type": "alert_condition", "id": 0 } },
            "channels": [],
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{a}");
    let id = a["id"].as_str().unwrap().to_owned();
    let url = format!("{ALERTS}/{id}");
    wait_streaming(&app, "BTCUSDT").await;
    app.mocks
        .binance
        .minute("BTCUSDT", bar(minute_now(), 101.0));

    let paused = eventually("the alert to pause", || async {
        let (_, a) = app.get(&url, &token).await;
        (a["state"] == "paused").then_some(a)
    })
    .await;
    let error = paused["error"].as_str().unwrap();
    assert!(error.starts_with("Pine runtime error on bar 0:"), "{error}");
    assert!(triggers(&app, &token, &id).await.is_empty());

    let (_, resumed) = app.post(&format!("{url}/resume"), &token, json!({})).await;
    assert_eq!(resumed["state"], "active");
    assert_eq!(resumed["error"], Value::Null);
}

#[sqlx::test]
async fn alerts_expire(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let mut body = price_alert(json!({ "type": "greater_than", "value": 1e9 }));
    body["expires_at"] = json!(now_ms() + 300);
    let (status, a) = create(&app, &token, body).await;
    assert_eq!(status, StatusCode::CREATED, "{a}");
    let url = format!("{ALERTS}/{}", a["id"].as_str().unwrap());
    eventually("the alert to expire", || async {
        let (_, a) = app.get(&url, &token).await;
        (a["state"] == "expired").then_some(())
    })
    .await;
    eventually("the task to stop", || async {
        (app.state.alerts.running() == 0).then_some(())
    })
    .await;
    // Resuming needs a new expiry; then it runs again.
    let (status, _) = app.post(&format!("{url}/resume"), &token, json!({})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    app.call(
        "PATCH",
        &url,
        Some(&token),
        Some(json!({ "expires_at": null })),
    )
    .await;
    let (_, a) = app.post(&format!("{url}/resume"), &token, json!({})).await;
    assert_eq!(a["state"], "active");
    assert_eq!(app.state.alerts.running(), 1);
}

#[sqlx::test]
async fn update_restarts_the_alert_with_the_new_condition(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let (_, a) = create(
        &app,
        &token,
        price_alert(json!({ "type": "greater_than", "value": 1000 })),
    )
    .await;
    let id = a["id"].as_str().unwrap().to_owned();
    wait_streaming(&app, "BTCUSDT").await;
    let now = minute_now();
    app.mocks.binance.minute("BTCUSDT", bar(now, 50.0));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(triggers(&app, &token, &id).await.is_empty());

    let (status, _) = app
        .call(
            "PATCH",
            &format!("{ALERTS}/{id}"),
            Some(&token),
            Some(json!({ "condition": { "type": "less_than", "value": 60 } })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(app.state.alerts.running(), 1);
    // The new task warms up (no history) and evaluates the next update.
    let fired = eventually("the new condition to fire", || async {
        app.mocks.binance.minute("BTCUSDT", bar(now, 55.0));
        let t = triggers(&app, &token, &id).await;
        (!t.is_empty()).then_some(t)
    })
    .await;
    assert_eq!(fired[0]["message"], "Less Than 60 at 55");
}

fn pine_alert(source: &str) -> Value {
    json!({
        "symbol": "BINANCE:BTCUSDT",
        "timeframe": "1",
        "condition": { "type": "pine", "source": source, "trigger": { "type": "alert_condition", "id": 0 } },
        "frequency": "once_per_bar",
        "channels": [],
    })
}

#[sqlx::test]
async fn pine_alert_uses_requested_symbols(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let now = minute_now();
    let b = &app.mocks.binance;
    b.set_history("BTCUSDT", history(now, &[100.0, 101.0, 102.0]));
    b.set_history("ETHUSDT", history(now, &[1900.0, 1950.0, 1990.0]));
    let source = "//@version=6
indicator(\"Other symbol\")
eth = request.security(\"BINANCE:ETHUSDT\", \"1\", close)
plot(eth)
alertcondition(eth > 2000 or close == 103, \"ETH\", \"ETH at {{plot_0}} while {{ticker}} is {{close}}\")
";
    let (status, a) = create(&app, &token, pine_alert(source)).await;
    assert_eq!(status, StatusCode::CREATED, "{a}");
    let id = a["id"].as_str().unwrap().to_owned();
    wait_streaming(&app, "BTCUSDT").await;
    wait_streaming(&app, "ETHUSDT").await;

    // The first trigger shows that the warm-up is over. An open stream does
    // not: updates that arrive during the warm-up wait and run together.
    b.minute("BTCUSDT", bar(now, 103.0));
    let fired = eventually("the first trigger", || async {
        let t = triggers(&app, &token, &id).await;
        (!t.is_empty()).then_some(t)
    })
    .await;
    assert_eq!(fired.len(), 1);
    assert_eq!(fired[0]["message"], "ETH at 1990 while BTCUSDT is 103");

    // ETH moves first in the next minute; the chart's next tick sees it
    // (lookahead_off on a realtime bar shows the requested forming bar).
    let next = now + MINUTE;
    b.minute("ETHUSDT", bar(next, 2100.0));
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(
        triggers(&app, &token, &id).await.len(),
        1,
        "requested updates alone do not evaluate"
    );
    let fired = eventually("the second trigger", || async {
        // Repeated: the two symbols' updates take separate ways to the alert.
        b.minute("BTCUSDT", bar(next, 104.0));
        let t = triggers(&app, &token, &id).await;
        (t.len() > 1).then_some(t)
    })
    .await;
    assert_eq!(fired.len(), 2);
    let second = fired.iter().find(|t| t["bar_time"] == next).unwrap();
    assert_eq!(second["message"], "ETH at 2100 while BTCUSDT is 104");
}

#[sqlx::test]
async fn pine_alert_with_an_unknown_requested_symbol(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let now = minute_now();
    let b = &app.mocks.binance;
    b.set_history("BTCUSDT", history(now, &[100.0, 101.0]));
    // With ignore_invalid_symbol the value is na and the script runs.
    let tolerant = "//@version=6
indicator(\"Tolerant\")
x = request.security(\"BINANCE:MISSING\", \"1\", close, ignore_invalid_symbol = true)
alertcondition(na(x) and close > 100, \"na\")
";
    let (status, a) = create(&app, &token, pine_alert(tolerant)).await;
    assert_eq!(status, StatusCode::CREATED, "{a}");
    let tolerant_id = a["id"].as_str().unwrap().to_owned();
    // Without it the alert is paused with the reason.
    let strict = "//@version=6
indicator(\"Strict\")
x = request.security(\"BINANCE:MISSING\", \"1\", close)
alertcondition(x > 0, \"x\")
";
    let (status, a) = create(&app, &token, pine_alert(strict)).await;
    assert_eq!(status, StatusCode::CREATED, "{a}");
    let strict_url = format!("{ALERTS}/{}", a["id"].as_str().unwrap());

    let paused = eventually("the strict alert to pause", || async {
        let (_, a) = app.get(&strict_url, &token).await;
        (a["state"] == "paused").then_some(a)
    })
    .await;
    let error = paused["error"].as_str().unwrap();
    assert!(error.contains("cannot load BINANCE:MISSING (1)"), "{error}");

    wait_streaming(&app, "BTCUSDT").await;
    b.minute("BTCUSDT", bar(now, 103.0));
    let fired = eventually("the tolerant trigger", || async {
        let t = triggers(&app, &token, &tolerant_id).await;
        (!t.is_empty()).then_some(t)
    })
    .await;
    assert_eq!(fired.len(), 1);
}

#[sqlx::test]
async fn pine_alert_request_limit(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let calls: String = (1..=9)
        .map(|i| format!("plot(request.security(\"BINANCE:T{i}USDT\", \"1\", close))\n"))
        .collect();
    let source =
        format!("//@version=6\nindicator(\"Many\")\n{calls}alertcondition(close > 0, \"x\")\n");
    let (status, a) = create(&app, &token, pine_alert(&source)).await;
    assert_eq!(status, StatusCode::CREATED, "{a}");
    let url = format!("{ALERTS}/{}", a["id"].as_str().unwrap());
    let paused = eventually("the alert to pause", || async {
        let (_, a) = app.get(&url, &token).await;
        (a["state"] == "paused").then_some(a)
    })
    .await;
    let error = paused["error"].as_str().unwrap();
    assert!(error.contains("alerts allow at most 8"), "{error}");
}

#[sqlx::test]
async fn pine_alert_loads_requests_found_while_running(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let now = minute_now();
    let b = &app.mocks.binance;
    b.set_history("BTCUSDT", history(now, &[100.0, 101.0, 102.0]));
    b.set_history("ETHUSDT", history(now, &[1900.0, 2050.0]));
    // The first-bar discovery never reaches the request (its prices are 1).
    let source = "//@version=6
indicator(\"Late\")
eth = 0.0
if close > 102
    eth := request.security(\"BINANCE:ETHUSDT\", \"1\", close)
alertcondition(eth > 2000, \"ETH\")
";
    let (status, a) = create(&app, &token, pine_alert(source)).await;
    assert_eq!(status, StatusCode::CREATED, "{a}");
    let id = a["id"].as_str().unwrap().to_owned();
    wait_streaming(&app, "BTCUSDT").await;
    assert!(!b.streams("ETHUSDT"));

    // This tick reaches the request without data: the task starts over and
    // loads the series.
    b.minute("BTCUSDT", bar(now, 103.0));
    wait_streaming(&app, "ETHUSDT").await;
    let (_, a) = app.get(&format!("{ALERTS}/{id}"), &token).await;
    assert_eq!(a["state"], "active", "{a}");
    tokio::time::sleep(Duration::from_millis(100)).await;
    b.minute("BTCUSDT", bar(now, 104.0));
    let fired = eventually("the trigger", || async {
        let t = triggers(&app, &token, &id).await;
        (!t.is_empty()).then_some(t)
    })
    .await;
    assert_eq!(fired.len(), 1);
}
