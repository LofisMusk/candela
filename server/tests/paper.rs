//! Paper trading API integration tests against a real PostgreSQL
//! (`DATABASE_URL`) with mock market data: no network.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use axum::http::StatusCode;
use common::{TestApp, eventually, now_ms};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio_tungstenite::tungstenite::Message;

const BTC: &str = "BINANCE:BTCUSDT";

/// A decimal string (or number) as `f64`, for comparisons.
fn num(v: &Value) -> f64 {
    match v {
        Value::String(s) => s.parse().unwrap(),
        Value::Number(n) => n.as_f64().unwrap(),
        other => panic!("not a number: {other}"),
    }
}

fn config(balance: &str) -> Value {
    json!({ "currency": "USD", "starting_balance": balance })
}

/// Creates an account and returns its id.
async fn account(app: &TestApp, token: &str, name: &str) -> String {
    let (status, body) = app
        .post(
            "/api/v1/paper/accounts",
            token,
            json!({ "name": name, "config": config("10000") }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_str().unwrap().to_owned()
}

fn market(side: &str, qty: &str) -> Value {
    json!({ "symbol": BTC, "side": side, "quantity": qty, "kind": { "type": "market" } })
}

fn limit(side: &str, qty: &str, price: &str) -> Value {
    json!({ "symbol": BTC, "side": side, "quantity": qty,
            "kind": { "type": "limit", "limit_price": price } })
}

/// Waits until the server has an upstream stream for BTCUSDT.
async fn wait_for_feed(app: &TestApp) {
    let binance = app.mocks.binance.clone();
    eventually("the BTCUSDT feed", || {
        let binance = binance.clone();
        async move { binance.streams("BTCUSDT").then_some(()) }
    })
    .await;
}

/// Waits until `GET path` satisfies `check`.
async fn wait_for(app: &TestApp, token: &str, path: &str, check: impl Fn(&Value) -> bool) -> Value {
    eventually(path, || async {
        let (status, body) = app.get(path, token).await;
        (status == StatusCode::OK && check(&body)).then_some(body)
    })
    .await
}

#[sqlx::test]
async fn account_lifecycle(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;

    // Create with every config field.
    let (status, acc) = app
        .post(
            "/api/v1/paper/accounts",
            &token,
            json!({
                "name": "  Swing  ",
                "config": {
                    "currency": "USD",
                    "starting_balance": "25000",
                    "commission": { "per_order": "1", "percent": "0.1", "maximum": "10" },
                    "leverage": "4",
                    "maintenance_margin": "0.4",
                    "allow_short": false,
                    "slippage": { "type": "ticks", "ticks": 2 },
                    "volume_limit": "0.5"
                }
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{acc}");
    let id = acc["id"].as_str().unwrap().to_owned();
    assert_eq!(acc["name"], "Swing");
    assert_eq!(acc["config"]["leverage"], "4");
    assert_eq!(
        acc["config"]["slippage"],
        json!({ "type": "ticks", "ticks": 2 })
    );
    assert_eq!(acc["config"]["commission"]["maximum"], "10");
    assert_eq!(num(&acc["summary"]["balance"]), 25000.0);
    assert_eq!(acc["summary"]["currency"], "USD");
    assert_eq!(acc["summary"]["margin_level"], Value::Null);
    assert_eq!(acc["positions"], json!([]));
    assert_eq!(acc["orders"], json!([]));
    assert!(acc["created_at"].as_i64().unwrap() > 0);

    // Name taken (case-insensitive), invalid inputs.
    let (status, body) = app
        .post(
            "/api/v1/paper/accounts",
            &token,
            json!({ "name": "swing", "config": config("1") }),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "name_taken");
    for (bad, field) in [
        (json!({ "name": "", "config": config("1") }), "name"),
        (
            json!({ "name": "x", "config": { "currency": "usd", "starting_balance": "1" } }),
            "config.currency",
        ),
        (
            json!({ "name": "x", "config": { "currency": "USD", "starting_balance": "1", "leverage": "0.5" } }),
            "config",
        ),
        (
            json!({ "name": "x", "config": { "currency": "USD", "starting_balance": "-1" } }),
            "config",
        ),
    ] {
        let (status, body) = app.post("/api/v1/paper/accounts", &token, bad).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body["code"], "validation_failed");
        assert_eq!(body["errors"][0]["field"], field);
    }
    let (status, body) = app
        .post(
            "/api/v1/paper/accounts",
            &token,
            json!({ "name": "x", "config": { "currency": "USD" } }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "bad_request");

    // List and get.
    let second = account(&app, &token, "Scalp").await;
    let (_, list) = app.get("/api/v1/paper/accounts", &token).await;
    let names: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Swing", "Scalp"]);
    let path = format!("/api/v1/paper/accounts/{id}");
    let (status, got) = app.get(&path, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(got, acc);

    // Rename (to its own name in another case is fine; to the other's is not).
    let (status, body) = app
        .call(
            "PATCH",
            &path,
            Some(&token),
            Some(json!({ "name": "scalp" })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let (status, body) = app
        .call(
            "PATCH",
            &path,
            Some(&token),
            Some(json!({ "name": "Long term" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["name"], "Long term");

    // Reconfigure.
    let (status, body) = app
        .call(
            "PATCH",
            &path,
            Some(&token),
            Some(json!({ "config": { "currency": "EUR", "starting_balance": "500" } })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["config"]["currency"], "EUR");
    assert_eq!(body["config"]["leverage"], "1");
    // The balance only changes on reset.
    assert_eq!(num(&body["summary"]["balance"]), 25000.0);

    // Deposit, withdraw.
    let (status, body) = app
        .post(
            &format!("{path}/deposit"),
            &token,
            json!({ "amount": "1000.5", "note": "bonus" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(num(&body["summary"]["balance"]), 26000.5);
    assert_eq!(num(&body["summary"]["stats"]["net_deposits"]), 1000.5);
    let (status, body) = app
        .post(
            &format!("{path}/withdraw"),
            &token,
            json!({ "amount": 500 }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(num(&body["summary"]["balance"]), 25500.5);
    let (status, body) = app
        .post(
            &format!("{path}/withdraw"),
            &token,
            json!({ "amount": "1000000" }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "insufficient_funds");
    let (status, body) = app
        .post(&format!("{path}/deposit"), &token, json!({ "amount": "0" }))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["errors"][0]["field"], "amount");

    // Reset: empty body -> configured starting balance; explicit balance.
    let (status, body) = app
        .call("POST", &format!("{path}/reset"), Some(&token), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(num(&body["summary"]["balance"]), 500.0);
    let (status, body) = app
        .post(
            &format!("{path}/reset"),
            &token,
            json!({ "starting_balance": "750" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(num(&body["summary"]["balance"]), 750.0);

    // The event log has everything, newest first.
    let (_, events) = app.get(&format!("{path}/events"), &token).await;
    let types: Vec<&str> = events["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["event"]["type"].as_str().unwrap())
        .collect();
    assert_eq!(
        types,
        [
            "account_reset",
            "account_reset",
            "balance_adjusted",
            "balance_adjusted",
            "config_changed",
            "account_opened"
        ]
    );
    assert_eq!(events["events"][0]["seq"], 6);
    assert!(events.get("next_before").is_none());
    let (_, page) = app.get(&format!("{path}/events?limit=2"), &token).await;
    assert_eq!(page["events"].as_array().unwrap().len(), 2);
    assert_eq!(page["next_before"], 5);
    let (_, page) = app
        .get(&format!("{path}/events?limit=2&before=5"), &token)
        .await;
    assert_eq!(page["events"][0]["seq"], 4);
    let (status, _) = app.get(&format!("{path}/events?limit=0"), &token).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Delete.
    let (status, _) = app.call("DELETE", &path, Some(&token), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = app.get(&path, &token).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "not_found");
    let (status, _) = app.call("DELETE", &path, Some(&token), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, list) = app.get("/api/v1/paper/accounts", &token).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["id"], second.as_str());

    // Unauthenticated.
    let (status, body) = app.call("GET", "/api/v1/paper/accounts", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["code"], "unauthorized");
}

#[sqlx::test]
async fn account_limit(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    for i in 0..20 {
        account(&app, &token, &format!("a{i}")).await;
    }
    let (status, body) = app
        .post(
            "/api/v1/paper/accounts",
            &token,
            json!({ "name": "one more", "config": config("1") }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "limit_reached");
    // Other users are not affected.
    let (_, bob) = app.user("bob").await;
    account(&app, &bob, "a0").await;
}

#[sqlx::test]
async fn trades_fill_orders(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let id = account(&app, &token, "Main").await;
    let path = format!("/api/v1/paper/accounts/{id}");
    assert_eq!(app.state.paper.feed_count(), 0);

    // A market order rests until the next trade.
    let (status, order) = app
        .post(&format!("{path}/orders"), &token, market("buy", "2"))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{order}");
    assert_eq!(order["id"], 1);
    assert_eq!(order["kind"], json!({ "type": "market" }));
    assert_eq!(order["time_in_force"], "gtc");
    assert_eq!(num(&order["filled_quantity"]), 0.0);
    assert_eq!(app.state.paper.feed_count(), 1);
    wait_for_feed(&app).await;

    app.mocks.binance.trade("BTCUSDT", 100.0);
    let acc = wait_for(&app, &token, &path, |a| {
        !a["positions"].as_array().unwrap().is_empty()
    })
    .await;
    let pos = &acc["positions"][0];
    assert_eq!(pos["position"]["symbol"], BTC);
    assert_eq!(num(&pos["position"]["quantity"]), 2.0);
    assert_eq!(num(&pos["position"]["average_price"]), 100.0);
    assert_eq!(num(&pos["mark_price"]), 100.0);
    assert_eq!(acc["orders"], json!([]));

    // The price moves: equity follows.
    app.mocks.binance.trade("BTCUSDT", 110.0);
    let acc = wait_for(&app, &token, &path, |a| {
        num(&a["summary"]["unrealized_pnl"]) == 20.0
    })
    .await;
    assert_eq!(num(&acc["summary"]["equity"]), 10020.0);
    assert_eq!(num(&acc["summary"]["margin_used"]), 220.0);

    // The fill is in the history, with its id for the journal.
    let (_, fills) = app.get(&format!("{path}/fills"), &token).await;
    let fill = &fills["fills"][0];
    assert_eq!(fill["fill"]["id"], 1);
    assert_eq!(fill["fill"]["order_id"], 1);
    assert_eq!(fill["fill"]["side"], "buy");
    assert_eq!(num(&fill["fill"]["price"]), 100.0);
    assert_eq!(num(&fill["fill"]["position_after"]), 2.0);
    assert!(fill["seq"].as_u64().unwrap() > 1);

    // Limit with bracket, modify, cancel.
    let mut entry = limit("buy", "1", "90.004");
    entry["bracket"] = json!({ "take_profit": "120", "stop_loss": "80" });
    entry["tag"] = json!("dip");
    let (status, order) = app.post(&format!("{path}/orders"), &token, entry).await;
    assert_eq!(status, StatusCode::CREATED, "{order}");
    let entry_id = order["id"].as_u64().unwrap();
    // Rounded to the instrument's tick size (0.01).
    assert_eq!(num(&order["kind"]["limit_price"]), 90.0);
    assert_eq!(num(&order["bracket"]["take_profit"]), 120.0);
    let (status, order) = app
        .call(
            "PATCH",
            &format!("{path}/orders/{entry_id}"),
            Some(&token),
            Some(json!({ "limit_price": "95", "quantity": "3" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{order}");
    assert_eq!(num(&order["kind"]["limit_price"]), 95.0);
    assert_eq!(num(&order["quantity"]), 3.0);
    let (status, body) = app
        .call(
            "PATCH",
            &format!("{path}/orders/{entry_id}"),
            Some(&token),
            Some(json!({ "stop_price": "95" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["errors"][0]["field"], "order");

    // The entry fills; its bracket legs appear.
    app.mocks.binance.trade("BTCUSDT", 95.0);
    let acc = wait_for(&app, &token, &path, |a| {
        a["orders"].as_array().unwrap().len() == 2
    })
    .await;
    let legs: Vec<&str> = acc["orders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["leg"].as_str().unwrap())
        .collect();
    assert_eq!(legs, ["take_profit", "stop_loss"]);
    assert_eq!(num(&acc["positions"][0]["position"]["quantity"]), 5.0);
    let tp = acc["orders"][0]["id"].as_u64().unwrap();
    let (status, _) = app
        .call("DELETE", &format!("{path}/orders/{tp}"), Some(&token), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = app
        .call("DELETE", &format!("{path}/orders/{tp}"), Some(&token), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "not_found");

    // OCO pair (reduce-only: cancelled once the position is flat).
    let mut a = limit("sell", "1", "130");
    a["reduce_only"] = json!(true);
    let mut b = limit("sell", "1", "140");
    b["reduce_only"] = json!(true);
    let (status, pair) = app
        .post(&format!("{path}/oco"), &token, json!({ "orders": [a, b] }))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{pair}");
    assert_eq!(pair[0]["oco_group"], pair[0]["id"]);
    assert_eq!(pair[1]["oco_group"], pair[0]["id"]);
    let (status, _) = app
        .post(
            &format!("{path}/oco"),
            &token,
            json!({ "orders": [limit("sell", "1", "130")] }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, orders) = app.get(&format!("{path}/orders"), &token).await;
    assert_eq!(orders.as_array().unwrap().len(), 3);

    // Close the position: the stop-loss and the OCO pair become pointless and
    // are cancelled once flat.
    let (status, close) = app
        .call(
            "POST",
            &format!("{path}/positions/{BTC}/close"),
            Some(&token),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{close}");
    assert_eq!(close["reduce_only"], true);
    assert_eq!(num(&close["quantity"]), 5.0);
    app.mocks.binance.trade("BTCUSDT", 100.0);
    let acc = wait_for(&app, &token, &path, |a| {
        a["positions"].as_array().unwrap().is_empty()
    })
    .await;
    assert_eq!(acc["orders"], json!([]));
    // 2 @ 100 and 3 @ 95 closed @ 100: +15.
    assert_eq!(num(&acc["summary"]["stats"]["realized_pnl"]), 15.0);
    assert_eq!(num(&acc["summary"]["balance"]), 10015.0);
    let (_, positions) = app.get(&format!("{path}/positions"), &token).await;
    assert_eq!(positions, json!([]));
    // Nothing to watch any more: the feed stops.
    assert_eq!(app.state.paper.feed_count(), 0);
    let (status, _) = app
        .call(
            "POST",
            &format!("{path}/positions/{BTC}/close"),
            Some(&token),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (_, fills) = app.get(&format!("{path}/fills?limit=2"), &token).await;
    assert_eq!(fills["fills"][0]["fill"]["id"], 3);
    assert_eq!(fills["fills"][1]["fill"]["id"], 2);
    let next = fills["next_before"].as_u64().unwrap();
    let (_, fills) = app
        .get(&format!("{path}/fills?before={next}"), &token)
        .await;
    assert_eq!(fills["fills"].as_array().unwrap().len(), 1);
    assert_eq!(fills["fills"][0]["fill"]["id"], 1);
}

#[sqlx::test]
async fn order_errors(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let id = account(&app, &token, "Main").await;
    let orders = format!("/api/v1/paper/accounts/{id}/orders");

    let mut unknown = market("buy", "1");
    unknown["symbol"] = json!("BINANCE:MISSING");
    let (status, body) = app.post(&orders, &token, unknown).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "unknown_symbol");

    let mut provider = market("buy", "1");
    provider["symbol"] = json!("NOPE:X");
    let (status, body) = app.post(&orders, &token, provider).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["errors"][0]["field"], "symbol");

    let mut bad = market("buy", "1");
    bad["symbol"] = json!("no-colon");
    let (status, body) = app.post(&orders, &token, bad).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "bad_request");

    let (status, body) = app.post(&orders, &token, market("buy", "0")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["errors"][0]["field"], "quantity");

    let mut reduce = market("sell", "1");
    reduce["reduce_only"] = json!(true);
    let (status, body) = app.post(&orders, &token, reduce).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "order_rejected");
    assert!(body["detail"].as_str().unwrap().contains("reduce-only"));

    let mut bracket = limit("buy", "1", "100");
    bracket["bracket"] = json!({ "take_profit": "90" });
    let (status, body) = app.post(&orders, &token, bracket).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["errors"][0]["field"], "bracket");

    let (status, _) = app
        .call(
            "PATCH",
            &format!("{orders}/99"),
            Some(&token),
            Some(json!({ "quantity": "2" })),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // Nothing was accepted.
    let (_, list) = app.get(&orders, &token).await;
    assert_eq!(list, json!([]));
}

#[sqlx::test]
async fn day_orders_expire_at_session_end(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let id = account(&app, &token, "Main").await;
    let path = format!("/api/v1/paper/accounts/{id}");
    let mut day = limit("buy", "1", "50");
    day["time_in_force"] = json!("day");
    let (_, day) = app.post(&format!("{path}/orders"), &token, day).await;
    let (_, gtc) = app
        .post(&format!("{path}/orders"), &token, limit("buy", "1", "50"))
        .await;

    // Not yet: the session (24x7, UTC) ends at the next midnight.
    app.state.paper.expire_due(now_ms()).await;
    let (_, orders) = app.get(&format!("{path}/orders"), &token).await;
    assert_eq!(orders.as_array().unwrap().len(), 2);

    app.state
        .paper
        .expire_due(now_ms() + 2 * 24 * 3_600_000)
        .await;
    let (_, orders) = app.get(&format!("{path}/orders"), &token).await;
    assert_eq!(orders.as_array().unwrap().len(), 1);
    assert_eq!(orders[0]["id"], gtc["id"]);
    let (_, events) = app.get(&format!("{path}/events?limit=1"), &token).await;
    assert_eq!(
        events["events"][0]["event"],
        json!({ "type": "order_cancelled", "order_id": day["id"], "reason": "expired" })
    );
    // Expired at midnight UTC.
    assert_eq!(
        events["events"][0]["time"].as_i64().unwrap() % 86_400_000,
        0
    );
}

#[sqlx::test]
async fn state_survives_a_restart(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let (_, token) = app.user("alice").await;
    let id = account(&app, &token, "Main").await;
    let path = format!("/api/v1/paper/accounts/{id}");
    app.post(
        &format!("{path}/deposit"),
        &token,
        json!({ "amount": "100" }),
    )
    .await;
    app.post(&format!("{path}/orders"), &token, market("buy", "3"))
        .await;
    wait_for_feed(&app).await;
    app.mocks.binance.trade("BTCUSDT", 100.0);
    wait_for(&app, &token, &path, |a| {
        !a["positions"].as_array().unwrap().is_empty()
    })
    .await;
    // A resting order that only the restarted server will fill.
    let (_, resting) = app
        .post(&format!("{path}/orders"), &token, limit("buy", "1", "90"))
        .await;
    let (_, before) = app.get(&path, &token).await;
    let (_, events_before) = app.get(&format!("{path}/events"), &token).await;
    drop(app);

    let app = TestApp::new(pool);
    let (status, after) = app.get(&path, &token).await;
    assert_eq!(status, StatusCode::OK);
    // The ledger is identical; the last price is not part of it, so equity is
    // at the average price until the next trade (which equals it here).
    assert_eq!(after, before);
    let (_, events_after) = app.get(&format!("{path}/events"), &token).await;
    assert_eq!(events_after, events_before);

    // The restarted server watches the symbol again and fills the order.
    wait_for_feed(&app).await;
    app.mocks.binance.trade("BTCUSDT", 90.0);
    let acc = wait_for(&app, &token, &path, |a| a["orders"] == json!([])).await;
    assert_eq!(num(&acc["positions"][0]["position"]["quantity"]), 4.0);
    // 3 @ 100 + 1 @ 90 (the limit price).
    assert_eq!(num(&acc["positions"][0]["position"]["average_price"]), 97.5);
    let (_, fills) = app.get(&format!("{path}/fills"), &token).await;
    assert_eq!(fills["fills"][0]["fill"]["id"], 2);
    assert_eq!(fills["fills"][0]["fill"]["order_id"], resting["id"]);
}

#[sqlx::test]
async fn users_are_isolated(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;
    let id = account(&app, &alice, "Mine").await;
    let path = format!("/api/v1/paper/accounts/{id}");
    app.post(&format!("{path}/orders"), &alice, limit("buy", "1", "50"))
        .await;

    let (_, list) = app.get("/api/v1/paper/accounts", &bob).await;
    assert_eq!(list, json!([]));
    // Bob may reuse Alice's account name.
    account(&app, &bob, "Mine").await;

    let reqs: Vec<(&str, String, Option<Value>)> = vec![
        ("GET", path.clone(), None),
        ("PATCH", path.clone(), Some(json!({ "name": "hijacked" }))),
        ("POST", format!("{path}/reset"), None),
        (
            "POST",
            format!("{path}/deposit"),
            Some(json!({ "amount": "1" })),
        ),
        (
            "POST",
            format!("{path}/withdraw"),
            Some(json!({ "amount": "1" })),
        ),
        ("GET", format!("{path}/orders"), None),
        ("POST", format!("{path}/orders"), Some(market("buy", "1"))),
        (
            "POST",
            format!("{path}/oco"),
            Some(json!({ "orders": [market("buy", "1"), market("buy", "1")] })),
        ),
        (
            "PATCH",
            format!("{path}/orders/1"),
            Some(json!({ "quantity": "5" })),
        ),
        ("DELETE", format!("{path}/orders/1"), None),
        ("GET", format!("{path}/positions"), None),
        ("POST", format!("{path}/positions/{BTC}/close"), None),
        ("GET", format!("{path}/fills"), None),
        ("GET", format!("{path}/events"), None),
        ("DELETE", path.clone(), None),
    ];
    for (method, uri, body) in reqs {
        let (status, res) = app.call(method, &uri, Some(&bob), body).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method} {uri}: {res}");
        assert_eq!(res["code"], "not_found");
    }
    // Alice's account is untouched.
    let (status, acc) = app.get(&path, &alice).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(acc["name"], "Mine");
    assert_eq!(acc["orders"].as_array().unwrap().len(), 1);
    assert_eq!(num(&acc["summary"]["balance"]), 10000.0);

    // Nor over the WebSocket.
    let url = app.serve().await;
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    send(&mut ws, json!({ "op": "auth", "token": bob })).await;
    recv(&mut ws).await;
    send(
        &mut ws,
        json!({ "op": "account_subscribe", "id": 1, "account": id }),
    )
    .await;
    let err = recv(&mut ws).await;
    assert_eq!(err["type"], "error");
    assert_eq!(err["code"], "not_found");
    assert_eq!(err["account"], id.as_str());
}

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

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
            return serde_json::from_str(&text).unwrap();
        }
    }
}

/// The next message of `kind`, skipping others.
async fn recv_type(ws: &mut Ws, kind: &str) -> Value {
    loop {
        let msg = recv(ws).await;
        if msg["type"] == kind {
            return msg;
        }
    }
}

#[sqlx::test]
async fn websocket_pushes_account_updates(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let id = account(&app, &token, "Main").await;
    let other = account(&app, &token, "Other").await;
    let path = format!("/api/v1/paper/accounts/{id}");
    let url = app.serve().await;

    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    send(&mut ws, json!({ "op": "auth", "token": token })).await;
    assert_eq!(recv(&mut ws).await["type"], "ready");
    send(
        &mut ws,
        json!({ "op": "account_subscribe", "id": 7, "account": id }),
    )
    .await;
    assert_eq!(
        recv(&mut ws).await,
        json!({ "type": "account_subscribed", "id": 7, "account": id })
    );
    let snapshot = recv(&mut ws).await;
    assert_eq!(snapshot["type"], "account");
    assert_eq!(snapshot["account"]["id"], id.as_str());
    assert_eq!(snapshot["account"]["name"], "Main");

    // A change of another account is not sent.
    app.post(
        &format!("/api/v1/paper/accounts/{other}/deposit"),
        &token,
        json!({ "amount": "1" }),
    )
    .await;

    // Placing an order: its event, then the new state.
    app.post(&format!("{path}/orders"), &token, market("buy", "1"))
        .await;
    let events = recv(&mut ws).await;
    assert_eq!(events["type"], "account_events", "{events}");
    assert_eq!(events["account"], id.as_str());
    let types: Vec<&str> = events["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["event"]["type"].as_str().unwrap())
        .collect();
    assert_eq!(types, ["symbol_registered", "order_accepted"]);
    let state = recv(&mut ws).await;
    assert_eq!(state["type"], "account");
    assert_eq!(state["account"]["orders"].as_array().unwrap().len(), 1);

    // A trade fills it.
    wait_for_feed(&app).await;
    app.mocks.binance.trade("BTCUSDT", 100.0);
    let events = recv_type(&mut ws, "account_events").await;
    let fill = &events["events"][0]["event"];
    assert_eq!(fill["type"], "filled");
    assert_eq!(fill["fill"]["id"], 1);
    let state = recv_type(&mut ws, "account").await;
    assert_eq!(state["account"]["positions"][0]["position"]["symbol"], BTC);

    // Unsubscribe, delete.
    send(
        &mut ws,
        json!({ "op": "account_subscribe", "account": other }),
    )
    .await;
    recv_type(&mut ws, "account").await;
    send(
        &mut ws,
        json!({ "op": "account_unsubscribe", "id": 8, "account": id }),
    )
    .await;
    assert_eq!(
        recv_type(&mut ws, "account_unsubscribed").await,
        json!({ "type": "account_unsubscribed", "id": 8, "account": id })
    );
    let (status, _) = app
        .call(
            "DELETE",
            &format!("/api/v1/paper/accounts/{other}"),
            Some(&token),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        recv(&mut ws).await,
        json!({ "type": "account_deleted", "account": other })
    );
    send(
        &mut ws,
        json!({ "op": "account_unsubscribe", "id": 9, "account": other }),
    )
    .await;
    assert_eq!(recv(&mut ws).await["code"], "not_subscribed");
}

#[sqlx::test]
async fn openapi_documents_paper_and_journal(pool: PgPool) {
    let app = TestApp::new(pool);
    let (status, doc) = app.call("GET", "/api/v1/openapi.json", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let paths = doc["paths"].as_object().unwrap();
    for p in [
        "/api/v1/paper/accounts",
        "/api/v1/paper/accounts/{id}",
        "/api/v1/paper/accounts/{id}/reset",
        "/api/v1/paper/accounts/{id}/deposit",
        "/api/v1/paper/accounts/{id}/withdraw",
        "/api/v1/paper/accounts/{id}/orders",
        "/api/v1/paper/accounts/{id}/oco",
        "/api/v1/paper/accounts/{id}/orders/{order_id}",
        "/api/v1/paper/accounts/{id}/positions",
        "/api/v1/paper/accounts/{id}/positions/{symbol}/close",
        "/api/v1/paper/accounts/{id}/fills",
        "/api/v1/paper/accounts/{id}/events",
        "/api/v1/journal/entries",
        "/api/v1/journal/entries/{id}",
    ] {
        assert!(paths.contains_key(p), "{p} missing from OpenAPI");
    }
    let schemas = doc["components"]["schemas"].as_object().unwrap();
    for s in [
        "PaperAccount",
        "PaperOrder",
        "PaperOrderRequest",
        "PaperEvent",
        "PaperEventRecord",
        "PaperFill",
        "PaperPosition",
        "JournalEntry",
        "JournalEntryInput",
    ] {
        assert!(schemas.contains_key(s), "schema {s} missing");
    }
}

#[sqlx::test]
async fn a_journal_note_follows_the_trade(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let id = account(&app, &token, "Main").await;
    let path = format!("/api/v1/paper/accounts/{id}");

    // A bad note places nothing.
    let mut bad = market("buy", "1");
    bad["journal"] = json!({ "title": " " });
    let (status, body) = app.post(&format!("{path}/orders"), &token, bad).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["errors"][0]["field"], "journal.title");
    let (_, list) = app.get(&format!("{path}/orders"), &token).await;
    assert_eq!(list, json!([]));

    // Entry with a bracket and a note: the entry fills, then its take profit.
    let mut entry = market("buy", "2");
    entry["bracket"] = json!({ "take_profit": "120", "stop_loss": "80" });
    entry["journal"] = json!({ "notes": "Breakout retest" });
    let (status, order) = app.post(&format!("{path}/orders"), &token, entry).await;
    assert_eq!(status, StatusCode::CREATED, "{order}");
    let (_, page) = app.get("/api/v1/journal/entries", &token).await;
    let e = &page["entries"][0];
    assert_eq!(e["title"], "Buy 2 BTCUSDT");
    assert_eq!(e["notes"], "Breakout retest");
    assert_eq!(e["side"], "long");
    assert_eq!(e["symbol"], BTC);
    assert_eq!(e["account_id"], id.as_str());
    assert_eq!(e["fill_ids"], json!([]));

    wait_for_feed(&app).await;
    app.mocks.binance.trade("BTCUSDT", 100.0);
    wait_for(&app, &token, "/api/v1/journal/entries", |p| {
        p["entries"][0]["fill_ids"] == json!([1])
    })
    .await;
    app.mocks.binance.trade("BTCUSDT", 121.0);
    wait_for(&app, &token, "/api/v1/journal/entries", |p| {
        p["entries"][0]["fill_ids"] == json!([1, 2])
    })
    .await;

    // An order without a note writes nothing.
    let (status, _) = app
        .post(&format!("{path}/orders"), &token, market("buy", "1"))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, page) = app.get("/api/v1/journal/entries", &token).await;
    assert_eq!(page["total"], 1);
    assert_eq!(page["entries"][0]["fill_ids"], json!([1, 2]));
}

#[sqlx::test]
async fn an_order_beyond_the_margin_is_refused(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let id = account(&app, &token, "Main").await;
    let orders = format!("/api/v1/paper/accounts/{id}/orders");
    // Without a price the order is accepted, and the fill decides.
    let (status, _) = app.post(&orders, &token, market("buy", "1")).await;
    assert_eq!(status, StatusCode::CREATED);
    wait_for_feed(&app).await;
    app.mocks.binance.trade("BTCUSDT", 100.0);
    wait_for(&app, &token, &format!("/api/v1/paper/accounts/{id}"), |a| {
        a["positions"].as_array().unwrap().len() == 1
    })
    .await;

    // 101 more at 100 would need 10 200 of margin with 10 000 of equity.
    let (status, body) = app.post(&orders, &token, market("buy", "101")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["code"], "order_rejected");
    assert!(
        body["detail"].as_str().unwrap().contains("margin"),
        "{body}"
    );
    let (status, body) = app.post(&orders, &token, limit("buy", "200", "60")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let (status, _) = app.post(&orders, &token, limit("buy", "90", "100")).await;
    assert_eq!(status, StatusCode::CREATED);
}
