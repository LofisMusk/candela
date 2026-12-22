//! Imports from exported files, against a real PostgreSQL (`DATABASE_URL`)
//! with mock market data: no network. All files are written by hand.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::StatusCode;
use common::{TestApp, eventually};
use rust_decimal::Decimal;
use rust_decimal_macros::dec;
use serde_json::{Value, json};
use sqlx::PgPool;

const PREVIEW: &str = "/api/v1/imports/paper/preview";
const IMPORT: &str = "/api/v1/imports/paper";
const ACCOUNTS: &str = "/api/v1/paper/accounts";

const HEADER: &str = "Symbol,Side,Type,Quantity,Limit price,Stop price,Fill price,Status,Commission,Placing time,Closing time,Order ID,Level ID,Leverage,Margin\n";
/// Newest first: long and out of BTC, then short 2 MNQ (still open).
const MARCH: &str = "\
CME_MINI:MNQ1!,Sell,Market,2,,,21000,Filled,1,2026-03-03 11:00:00,2026-03-03 11:00:00,103,,20:1,\"4,200.00 USD\"
BINANCE:BTCUSDT,Buy,Limit,1,50000,,,Cancelled,,2026-03-02 13:00:00,2026-03-02 14:00:00,102,,10:1,
BINANCE:BTCUSDT,Sell,Limit,0.5,\"61,000.10\",,\"61,000.10\",Filled,2.5,2026-03-02 09:00:00,2026-03-02 12:30:00,101,,,
BINANCE:BTCUSDT,Buy,Market,0.5,,,\"60,000.00\",Filled,2.4,2026-03-02 08:30:00,2026-03-02 08:30:00,100,,10:1,\"3,000.00 USD\"
";
/// The next month: closes the short.
const APRIL: &str = "CME_MINI:MNQ1!,Buy,Market,2,,,20990.5,Filled,1,2026-04-01 10:00:00,2026-04-01 10:00:00,104,,,\n";

fn request(content: &str) -> Value {
    json!({ "content": content, "timezone": "UTC", "name": "From file" })
}

/// A decimal string by value: `"1.50"` equals `1.5`.
fn dec(v: &Value) -> Decimal {
    v.as_str().unwrap().parse().unwrap()
}

async fn ok(app: &TestApp, token: &str, path: &str, body: Value) -> Value {
    let (status, body) = app.post(path, token, body).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

async fn account_count(app: &TestApp, token: &str) -> usize {
    let (_, list) = app.get(ACCOUNTS, token).await;
    list.as_array().unwrap().len()
}

#[sqlx::test]
async fn history_becomes_a_new_account(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let (_, token) = app.user("alice").await;
    // An account in use: nothing may change in it.
    let (status, used) = app
        .post(
            ACCOUNTS,
            &token,
            json!({ "name": "Used", "config": { "currency": "USD", "starting_balance": "500" } }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);

    let file = format!("{HEADER}{MARCH}");
    let preview = ok(&app, &token, PREVIEW, request(&file)).await;
    assert_eq!(preview["target"], "new_account", "{preview}");
    assert_eq!(preview["orders"], 3);
    assert_eq!(preview["not_executed"], 1);
    assert_eq!(preview["skipped_total"], 0);
    assert_eq!(preview["currency"], "USD");
    assert_eq!(preview["leverage"], "20");
    assert_eq!(preview["warnings"], json!([]));
    // 0.5 x 1000.10; 100000 + 500.05 - 5.9.
    assert_eq!(preview["realized_pnl"], "500.05");
    assert_eq!(preview["commission"], "5.9");
    assert_eq!(preview["balance_after"], "100494.15");
    assert_eq!(
        preview["positions"],
        json!([{ "symbol": "CME:MNQ1!", "quantity": "-2", "average_price": "21000" }])
    );
    assert_eq!(preview["symbols"][0]["orders"], 2);
    assert_eq!(preview["symbols"][1]["source"], "CME_MINI:MNQ1!");
    assert_eq!(preview["symbols"][1]["multiplier"], "2");
    // Nothing happened yet.
    assert_eq!(account_count(&app, &token).await, 1);

    let done = ok(&app, &token, IMPORT, request(&file)).await;
    let account = &done["account"];
    let id = account["id"].as_str().unwrap().to_owned();
    assert_eq!(account["name"], "From file");
    assert_eq!(account["config"]["leverage"], "20");
    assert_eq!(dec(&account["summary"]["balance"]), dec!(100494.15));
    assert_eq!(
        dec(&account["positions"][0]["position"]["quantity"]),
        dec!(-2)
    );
    assert_eq!(account["orders"], json!([]));
    assert_eq!(done["report"]["account"]["id"], id.as_str());
    assert_eq!(done["report"]["balance_after"], preview["balance_after"]);
    assert_eq!(
        app.get(
            &format!("{ACCOUNTS}/{}", used["id"].as_str().unwrap()),
            &token
        )
        .await
        .1,
        used
    );

    // Real times and prices, marked as imported.
    let (_, fills) = app.get(&format!("{ACCOUNTS}/{id}/fills"), &token).await;
    let fills = fills["fills"].as_array().unwrap();
    assert_eq!(fills.len(), 3);
    assert!(fills.iter().all(|f| f["fill"]["imported"] == true));
    assert_eq!(fills[2]["time"], 1_772_440_200_000_i64); // 2026-03-02 08:30 UTC
    assert_eq!(dec(&fills[1]["fill"]["price"]), dec!(61000.10));
    assert_eq!(dec(&fills[1]["fill"]["realized_pnl"]), dec!(500.05));

    // The open position gets live prices, with the contract's value: short 2
    // from 21000 at 20990 is 2 x 10 x 2.
    let yahoo = app.mocks.yahoo.clone();
    eventually("the MNQ feed", || {
        let yahoo = yahoo.clone();
        async move { yahoo.streams("MNQ=F").then_some(()) }
    })
    .await;
    app.mocks.yahoo.trade("MNQ=F", 20990.0);
    let path = format!("{ACCOUNTS}/{id}");
    eventually("the unrealised P&L", || async {
        let (_, a) = app.get(&path, &token).await;
        (a["summary"]["unrealized_pnl"]
            .as_str()?
            .parse::<f64>()
            .ok()?
            == 40.0)
            .then_some(())
    })
    .await;

    // The account is rebuilt from its log.
    let restarted = TestApp::new(pool);
    let (status, again) = restarted.get(&path, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(dec(&again["summary"]["balance"]), dec!(100494.15));
}

#[sqlx::test]
async fn importing_twice_changes_nothing(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let (_, other) = app.user("bob").await;
    let file = format!("{HEADER}{MARCH}");
    let first = ok(&app, &token, IMPORT, request(&file)).await;

    for path in [PREVIEW, IMPORT] {
        // Also in another time zone.
        let mut again = request(&file);
        again["timezone"] = json!("Europe/Warsaw");
        let body = ok(&app, &token, path, again).await;
        let report = if path == IMPORT {
            &body["report"]
        } else {
            &body
        };
        assert_eq!(report["target"], "nothing", "{body}");
        assert_eq!(report["orders"], 0);
        assert_eq!(report["already_imported"], 3);
        assert_eq!(report["account"]["id"], first["account"]["id"]);
    }
    assert_eq!(account_count(&app, &token).await, 1);

    // Two requests at once: one of them imports.
    let (a, b) = tokio::join!(
        app.post(IMPORT, &other, request(&file)),
        app.post(IMPORT, &other, request(&file)),
    );
    let made = [&a, &b]
        .iter()
        .filter(|(s, body)| *s == StatusCode::OK && body["account"].is_object())
        .count();
    assert_eq!(made, 1, "{a:?} {b:?}");
    assert_eq!(account_count(&app, &other).await, 1);

    // After deleting the account its file can be imported again.
    let id = first["account"]["id"].as_str().unwrap();
    let (status, _) = app
        .call("DELETE", &format!("{ACCOUNTS}/{id}"), Some(&token), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let again = ok(&app, &token, IMPORT, request(&file)).await;
    assert_eq!(again["report"]["orders"], 3);
}

#[sqlx::test]
async fn a_later_export_continues_the_imported_account(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let first = ok(&app, &token, IMPORT, request(&format!("{HEADER}{MARCH}"))).await;
    let id = first["account"]["id"].as_str().unwrap();

    // The April export contains March too.
    let april = format!("{HEADER}{APRIL}{MARCH}");
    let preview = ok(&app, &token, PREVIEW, request(&april)).await;
    assert_eq!(preview["target"], "existing_account", "{preview}");
    assert_eq!(preview["orders"], 1);
    assert_eq!(preview["already_imported"], 3);
    assert_eq!(preview["balance_before"], "100494.15");

    let done = ok(&app, &token, IMPORT, request(&april)).await;
    assert_eq!(done["account"]["id"], id);
    // Short 2 x 9.5 points x 2 - 1.
    assert_eq!(dec(&done["account"]["summary"]["balance"]), dec!(100531.15));
    assert_eq!(done["account"]["positions"], json!([]));
    assert_eq!(account_count(&app, &token).await, 1);
    eventually("no feeds", || {
        let n = app.state.paper.feed_count();
        async move { (n == 0).then_some(()) }
    })
    .await;
}

#[sqlx::test]
async fn an_account_in_use_is_never_mixed_with_an_import(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let first = ok(&app, &token, IMPORT, request(&format!("{HEADER}{MARCH}"))).await;
    let id = first["account"]["id"].as_str().unwrap();
    let (status, _) = app
        .post(
            &format!("{ACCOUNTS}/{id}/reset"),
            &token,
            json!({ "starting_balance": "1000" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    let april = format!("{HEADER}{APRIL}{MARCH}");
    let done = ok(&app, &token, IMPORT, request(&april)).await;
    assert_eq!(done["report"]["target"], "conflict", "{done}");
    assert!(
        done["report"]["conflict"]
            .as_str()
            .unwrap()
            .contains("From file")
    );
    assert_eq!(done["account"], Value::Null);
    let (_, account) = app.get(&format!("{ACCOUNTS}/{id}"), &token).await;
    assert_eq!(dec(&account["summary"]["balance"]), dec!(1000));
}

#[sqlx::test]
async fn bad_lines_and_symbols_without_prices(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let file = format!(
        "{HEADER}\
         NASDAQ:AAPL,Buy,Market,ten,,,200,Filled,,2026-03-02 15:00:00,2026-03-02 15:00:00,1,,1:1,200.00 USD\n\
         EUREX:FDAX1!,Buy,Market,1,,,20000,Filled,,2026-03-02 15:00:00,2026-03-02 15:00:00,2,,1:1,\"500,000.00 USD\"\n\
         EUREX:FDAX1!,Sell,Market,1,,,20001,Filled,,2026-03-02 16:00:00,2026-03-02 16:00:00,3,,,\n\
         EUREX:FDAX1!,Buy,Market,1,,,20000,Filled,,2026-03-03 15:00:00,2026-03-03 15:00:00,4,,1:1,\"500,000.00 USD\"\n\
         NOPREFIX,Buy,Market,1,,,1,Filled,,2026-03-03 15:00:00,2026-03-03 15:00:00,5,,1:1,1.00 USD\n\
         NASDAQ:AAPL,Buy,Market,1,,,200,Filled,,2099-03-02 15:00:00,2099-03-02 15:00:00,6,,1:1,200.00 USD\n"
    );
    let done = ok(&app, &token, IMPORT, request(&file)).await;
    let report = &done["report"];
    let skipped: Vec<_> = report["skipped"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["line"].as_i64().unwrap())
        .collect();
    assert_eq!(skipped, [2, 5, 6, 7], "{report}");
    // The closed trade counts with the 25 per point that the margin shows.
    assert_eq!(report["orders"], 2);
    assert_eq!(report["realized_pnl"], "25");
    assert_eq!(report["symbols"][0]["multiplier_from_file"], true);
    assert_eq!(report["symbols"][0]["symbol"], "EUREX:FDAX1!");
    assert_eq!(report["positions"], json!([]));
    assert_eq!(app.state.paper.feed_count(), 0);
}

#[sqlx::test]
async fn refused_requests(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let file = format!("{HEADER}{MARCH}");
    let with = |key: &str, value: Value| {
        let mut r = request(&file);
        r[key] = value;
        r
    };
    for (body, field) in [
        (with("content", json!("")), "content"),
        (with("content", json!("Time,Text\n")), "content"),
        (with("timezone", json!("Mars/Olympus")), "timezone"),
        (with("starting_balance", json!("-1")), "starting_balance"),
        (with("name", json!("")), "name"),
        (with("name", Value::Null), "name"),
    ] {
        let (status, got) = app.post(IMPORT, &token, body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{got}");
        assert_eq!(got["errors"][0]["field"], field, "{got}");
    }
    let large = "x".repeat(5 * 1024 * 1024 + 1);
    let (status, got) = app
        .post(PREVIEW, &token, with("content", json!(large)))
        .await;
    assert_eq!(
        (status, &got["code"]),
        (StatusCode::PAYLOAD_TOO_LARGE, &json!("too_large"))
    );

    // A header without orders is fine, there is just nothing to do.
    let empty = ok(&app, &token, IMPORT, request(HEADER)).await;
    assert_eq!(empty["report"]["target"], "nothing");
    assert_eq!(account_count(&app, &token).await, 0);

    // The name of another account.
    ok(&app, &token, IMPORT, request(&file)).await;
    let other = format!("{HEADER}{APRIL}").replace(",104,,,", ",900,,20:1,\"4,198.10 USD\"");
    let (status, got) = app.post(IMPORT, &token, request(&other)).await;
    assert_eq!(
        (status, &got["code"]),
        (StatusCode::CONFLICT, &json!("name_taken"))
    );

    for path in [PREVIEW, IMPORT, "/api/v1/imports/watchlist"] {
        let (status, _) = app.call("POST", path, None, Some(request(&file))).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
}

#[sqlx::test]
async fn watchlist_files(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let content = "###Futures,CME_MINI:NQ1!,NASDAQ:AAPL\nCOINBASE:BTCUSD\nNASDAQ:AAPL\nFOO:BAR";
    let got = ok(
        &app,
        &token,
        "/api/v1/imports/watchlist",
        json!({ "content": content }),
    )
    .await;
    assert_eq!(
        got["entries"],
        json!([
            { "type": "section", "title": "Futures" },
            { "type": "symbol", "line": 1, "source": "CME_MINI:NQ1!", "symbol": "CME:NQ1!", "substitute": false },
            { "type": "symbol", "line": 1, "source": "NASDAQ:AAPL", "symbol": "NASDAQ:AAPL", "substitute": false },
            { "type": "symbol", "line": 2, "source": "COINBASE:BTCUSD", "symbol": "YAHOO:BTC-USD", "substitute": true },
        ])
    );
    assert_eq!(got["duplicates"], 1);
    assert_eq!(got["skipped"][0]["line"], 4);
    assert_eq!(got["skipped"][0]["text"], "FOO:BAR");
}
