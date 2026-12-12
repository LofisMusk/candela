//! Journal API integration tests against a real PostgreSQL (`DATABASE_URL`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::StatusCode;
use common::{TestApp, eventually};
use serde_json::{Value, json};
use sqlx::PgPool;

/// An account with two fills (buy 2 @ 100, sell 2 @ 110) and its id.
async fn traded_account(app: &TestApp, token: &str) -> String {
    account_with_fills(app, token, &[("buy", "2", 100.0), ("sell", "2", 110.0)]).await
}

/// An account with one market fill per `(side, quantity, price)`, in order
/// (fill ids 1, 2, …), and its id.
async fn account_with_fills(app: &TestApp, token: &str, fills: &[(&str, &str, f64)]) -> String {
    let (_, acc) = app
        .post(
            "/api/v1/paper/accounts",
            token,
            json!({ "name": "Main", "config": { "currency": "USD", "starting_balance": "1000" } }),
        )
        .await;
    let id = acc["id"].as_str().unwrap().to_owned();
    let path = format!("/api/v1/paper/accounts/{id}");
    for &(side, quantity, price) in fills {
        app.post(
            &format!("{path}/orders"),
            token,
            json!({ "symbol": "BINANCE:BTCUSDT", "side": side, "quantity": quantity, "kind": { "type": "market" } }),
        )
        .await;
        let binance = app.mocks.binance.clone();
        eventually("the feed", || {
            let binance = binance.clone();
            async move { binance.streams("BTCUSDT").then_some(()) }
        })
        .await;
        app.mocks.binance.trade("BTCUSDT", price);
        eventually("the fill", || async {
            let (_, acc) = app.get(&path, token).await;
            (acc["orders"] == json!([])).then_some(())
        })
        .await;
    }
    id
}

fn entry(title: &str) -> Value {
    json!({ "title": title })
}

#[sqlx::test]
async fn entry_crud(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;

    let (status, e) = app
        .post(
            "/api/v1/journal/entries",
            &token,
            json!({
                "title": "  Breakout retest ",
                "notes": "## Plan\n- wait for the retest",
                "symbol": "BINANCE:BTCUSDT",
                "side": "long",
                "tags": ["Breakout", "btc", "breakout", " BTC "],
                "rating": 4,
                "setup": "Bull flag",
                "mistakes": ["Moved stop", "Moved stop", "Late entry"]
            }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{e}");
    let id = e["id"].as_str().unwrap().to_owned();
    assert_eq!(e["title"], "Breakout retest");
    assert_eq!(e["notes"], "## Plan\n- wait for the retest");
    assert_eq!(e["tags"], json!(["breakout", "btc"]));
    assert_eq!(e["mistakes"], json!(["Moved stop", "Late entry"]));
    assert_eq!(e["rating"], 4);
    assert_eq!(e["side"], "long");
    assert_eq!(e["account_id"], Value::Null);
    assert_eq!(e["fill_ids"], json!([]));
    assert_eq!(e["created_at"], e["updated_at"]);

    let path = format!("/api/v1/journal/entries/{id}");
    let (status, got) = app.get(&path, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(got, e);

    // PUT replaces everything.
    let (status, updated) = app
        .call(
            "PUT",
            &path,
            Some(&token),
            Some(json!({ "title": "Renamed", "rating": 2 })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["title"], "Renamed");
    assert_eq!(updated["tags"], json!([]));
    assert_eq!(updated["symbol"], Value::Null);
    assert_eq!(updated["created_at"], e["created_at"]);
    assert!(updated["updated_at"].as_i64() >= e["updated_at"].as_i64());

    for (bad, field) in [
        (json!({ "title": "" }), "title"),
        (json!({ "title": "x", "rating": 6 }), "rating"),
        (json!({ "title": "x", "rating": 0 }), "rating"),
        (json!({ "title": "x", "symbol": "BTCUSDT" }), "symbol"),
        (json!({ "title": "x", "tags": [""] }), "tags"),
        (json!({ "title": "x", "tags": ["a".repeat(41)] }), "tags"),
        (
            json!({ "title": "x", "mistakes": (0..21).map(|i| i.to_string()).collect::<Vec<_>>() }),
            "mistakes",
        ),
        (json!({ "title": "x", "fill_ids": [1] }), "fill_ids"),
        (
            json!({ "title": "x", "notes": "n".repeat(50_001) }),
            "notes",
        ),
        (
            json!({ "title": "x", "account_id": "00000000-0000-0000-0000-000000000000" }),
            "account_id",
        ),
    ] {
        let (status, body) = app
            .post("/api/v1/journal/entries", &token, bad.clone())
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {body}");
        assert_eq!(body["code"], "validation_failed");
        assert_eq!(body["errors"][0]["field"], field, "{bad}");
    }
    let (status, _) = app
        .post(
            "/api/v1/journal/entries",
            &token,
            json!({ "title": "x", "side": "up" }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = app.call("DELETE", &path, Some(&token), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = app.get(&path, &token).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "not_found");
    let (status, _) = app.call("DELETE", &path, Some(&token), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = app
        .call("PUT", &path, Some(&token), Some(entry("again")))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn fill_references(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let account = traded_account(&app, &token).await;

    // Symbol and side default to the first fill's.
    let (status, e) = app
        .post(
            "/api/v1/journal/entries",
            &token,
            json!({ "title": "Round trip", "account_id": account, "fill_ids": [2, 1, 2] }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{e}");
    assert_eq!(e["account_id"], account.as_str());
    assert_eq!(e["fill_ids"], json!([1, 2]));
    assert_eq!(e["symbol"], "BINANCE:BTCUSDT");
    assert_eq!(e["side"], "long");

    let (status, body) = app
        .post(
            "/api/v1/journal/entries",
            &token,
            json!({ "title": "x", "account_id": account, "fill_ids": [2, 3, 9] }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["errors"][0]["field"], "fill_ids");
    assert!(
        body["errors"][0]["message"]
            .as_str()
            .unwrap()
            .contains("3, 9")
    );

    // Explicit values win.
    let (_, e2) = app
        .post(
            "/api/v1/journal/entries",
            &token,
            json!({ "title": "Exit", "account_id": account, "fill_ids": [2],
                    "symbol": "YAHOO:AAPL", "side": "short" }),
        )
        .await;
    assert_eq!(e2["symbol"], "YAHOO:AAPL");
    assert_eq!(e2["side"], "short");

    // Fill ids stay valid after a reset (they are never reused).
    let acc_path = format!("/api/v1/paper/accounts/{account}");
    app.call("POST", &format!("{acc_path}/reset"), Some(&token), None)
        .await;
    let (status, _) = app
        .post(
            "/api/v1/journal/entries",
            &token,
            json!({ "title": "After reset", "account_id": account, "fill_ids": [1] }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);

    // Deleting the account keeps the entries without references.
    let (status, _) = app.call("DELETE", &acc_path, Some(&token), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, kept) = app
        .get(
            &format!("/api/v1/journal/entries/{}", e["id"].as_str().unwrap()),
            &token,
        )
        .await;
    assert_eq!(kept["account_id"], Value::Null);
    assert_eq!(kept["fill_ids"], json!([]));
    assert_eq!(kept["symbol"], "BINANCE:BTCUSDT");
    assert_eq!(kept["title"], "Round trip");
}

/// The default side is the direction of the position the first fill trades,
/// not the fill's own buy/sell.
#[sqlx::test]
async fn default_side_follows_the_position(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let account = account_with_fills(
        &app,
        &token,
        &[
            ("buy", "2", 100.0),  // 1: opens a 2 long
            ("sell", "2", 110.0), // 2: closes the long
            ("sell", "1", 105.0), // 3: opens a 1 short
            ("buy", "3", 100.0),  // 4: flips to a 2 long
        ],
    )
    .await;

    let (_, fills) = app
        .get(&format!("/api/v1/paper/accounts/{account}/fills"), &token)
        .await;
    let mut after: Vec<(i64, String)> = fills["fills"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            let fill = &f["fill"];
            (
                fill["id"].as_i64().unwrap(),
                fill["position_after"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    after.sort();
    assert_eq!(
        after,
        [(1, "2"), (2, "0"), (3, "-1"), (4, "2")]
            .map(|(id, q)| (id, q.to_owned()))
            .to_vec()
    );

    for (fill, side) in [(1, "long"), (2, "long"), (3, "short"), (4, "long")] {
        let (status, e) = app
            .post(
                "/api/v1/journal/entries",
                &token,
                json!({ "title": "t", "account_id": account, "fill_ids": [fill] }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{e}");
        assert_eq!(e["side"], side, "fill {fill}");
    }
}

#[sqlx::test]
async fn list_filters_and_pages(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let (_, acc) = app
        .post(
            "/api/v1/paper/accounts",
            &token,
            json!({ "name": "A", "config": { "currency": "USD", "starting_balance": "1" } }),
        )
        .await;
    let account = acc["id"].as_str().unwrap();
    let specs = [
        ("one", "BINANCE:BTCUSDT", vec!["btc", "swing"], true),
        ("two", "BINANCE:ETHUSDT", vec!["eth"], false),
        ("three", "BINANCE:BTCUSDT", vec!["btc"], false),
        ("four", "YAHOO:AAPL", vec!["swing"], true),
    ];
    let mut ids = Vec::new();
    for (title, symbol, tags, with_account) in specs {
        let mut body = json!({ "title": title, "symbol": symbol, "tags": tags });
        if with_account {
            body["account_id"] = json!(account);
        }
        let (status, e) = app.post("/api/v1/journal/entries", &token, body).await;
        assert_eq!(status, StatusCode::CREATED, "{e}");
        ids.push((
            e["id"].as_str().unwrap().to_owned(),
            e["created_at"].as_i64().unwrap(),
        ));
    }
    let titles = |page: &Value| -> Vec<String> {
        page["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["title"].as_str().unwrap().to_owned())
            .collect()
    };
    let list = |q: String| {
        let app = &app;
        let token = &token;
        async move {
            let (status, page) = app.get(&format!("/api/v1/journal/entries{q}"), token).await;
            assert_eq!(status, StatusCode::OK, "{q}: {page}");
            page
        }
    };

    let all = list(String::new()).await;
    assert_eq!(all["total"], 4);
    assert_eq!(titles(&all), ["four", "three", "two", "one"]);
    let btc = list("?symbol=BINANCE:BTCUSDT".into()).await;
    assert_eq!(titles(&btc), ["three", "one"]);
    let swing = list("?tag=SWING".into()).await;
    assert_eq!(titles(&swing), ["four", "one"]);
    let mine = list(format!("?account_id={account}")).await;
    assert_eq!(titles(&mine), ["four", "one"]);
    let both = list(format!("?account_id={account}&tag=btc")).await;
    assert_eq!(titles(&both), ["one"]);
    let page = list("?limit=2&offset=1".into()).await;
    assert_eq!(titles(&page), ["three", "two"]);
    assert_eq!(page["total"], 4);
    let (_, third_created) = ids[2];
    let since = list(format!("?from={third_created}")).await;
    assert!(titles(&since).contains(&"three".to_owned()));
    assert!(!titles(&since).contains(&"one".to_owned()) || ids[0].1 == third_created);
    let until = list(format!("?to={}", ids[0].1)).await;
    assert_eq!(until["total"], 0);

    for q in ["?limit=0", "?limit=201", "?offset=-1", "?symbol=nope"] {
        let (status, _) = app
            .get(&format!("/api/v1/journal/entries{q}"), &token)
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{q}");
    }
    let (status, _) = app.get("/api/v1/journal/entries?limit=x", &token).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[sqlx::test]
async fn users_are_isolated(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;
    let account = traded_account(&app, &alice).await;
    let (_, e) = app
        .post(
            "/api/v1/journal/entries",
            &alice,
            json!({ "title": "Mine", "account_id": account, "fill_ids": [1] }),
        )
        .await;
    let path = format!("/api/v1/journal/entries/{}", e["id"].as_str().unwrap());

    let (_, page) = app.get("/api/v1/journal/entries", &bob).await;
    assert_eq!(page["total"], 0);
    let (_, page) = app
        .get(
            &format!("/api/v1/journal/entries?account_id={account}"),
            &bob,
        )
        .await;
    assert_eq!(page["total"], 0);
    for (method, body) in [
        ("GET", None),
        ("PUT", Some(entry("hijacked"))),
        ("DELETE", None),
    ] {
        let (status, res) = app.call(method, &path, Some(&bob), body).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{method}: {res}");
    }
    // Bob cannot reference Alice's account or fills.
    let (status, body) = app
        .post(
            "/api/v1/journal/entries",
            &bob,
            json!({ "title": "x", "account_id": account, "fill_ids": [1] }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["errors"][0]["field"], "account_id");

    let (status, kept) = app.get(&path, &alice).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(kept["title"], "Mine");
}
