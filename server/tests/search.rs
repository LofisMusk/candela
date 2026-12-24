//! `GET /symbols` with providers that are slow, hang or fail, and answers that
//! belong to one user. The timing rules themselves are tested without a clock
//! in `market::search`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use axum::http::StatusCode;
use candela_model::{Instrument, InstrumentKind, Session, Symbol, Timezone};
use common::{MockProvider, TestApp};
use serde_json::{Value, json};
use sqlx::PgPool;

const HANGS: Duration = Duration::from_secs(3600);

fn instrument(provider: &str, ticker: &str) -> Instrument {
    Instrument {
        symbol: Symbol::new(provider, ticker).unwrap(),
        name: format!("{ticker} test instrument"),
        kind: InstrumentKind::Crypto,
        exchange: provider.into(),
        currency: "USD".into(),
        base_currency: None,
        tick_size: 0.01,
        timezone: Timezone::UTC,
        session: Session::always(),
    }
}

/// Status, the symbols (or the problem's code) and how long it took.
async fn search(app: &TestApp, token: &str, query: &str) -> (StatusCode, Vec<String>, Duration) {
    let start = Instant::now();
    let path = format!("/api/v1/symbols?q={query}");
    let (status, body) = app.call("GET", &path, Some(token), None).await;
    let symbols = match &body {
        Value::Array(hits) => hits
            .iter()
            .map(|h| h["symbol"].as_str().unwrap().to_owned())
            .collect(),
        problem => vec![problem["code"].as_str().unwrap().to_owned()],
    };
    (status, symbols, start.elapsed())
}

async fn save_keys(app: &TestApp, token: &str, key_id: &str) {
    let (status, body) = app
        .call(
            "PUT",
            "/api/v1/providers/ALPACA/credentials",
            Some(token),
            Some(json!({ "key_id": key_id, "secret": "secret-of-a-test" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

/// What the holder of `key_id` finds at Alpaca.
fn alpaca(app: &TestApp, key_id: &str, ticker: &str) -> Arc<MockProvider> {
    let provider = MockProvider::new("ALPACA");
    provider.set_search(vec![instrument("ALPACA", ticker)]);
    let mut keys = app.mocks.alpaca.lock().unwrap();
    keys.insert(key_id.to_owned(), provider.clone());
    provider
}

#[sqlx::test]
async fn results_do_not_wait_for_a_provider_that_hangs(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let (binance, yahoo) = (&app.mocks.binance, &app.mocks.yahoo);
    binance.set_search(vec![instrument("BINANCE", "XYZUSDT")]);
    yahoo.set_search(vec![instrument("YAHOO", "XYZ")]);
    yahoo.set_search_takes(Some(HANGS));

    let (status, hits, took) = search(&app, &token, "xyz").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hits, ["BINANCE:XYZUSDT"]);
    assert!(took < Duration::from_secs(3), "{took:?}");

    // Futures come from our own catalog.
    binance.set_search(vec![]);
    let (_, hits, took) = search(&app, &token, "nq").await;
    assert_eq!(hits, ["CME:NQ1!"]);
    assert!(took < Duration::from_secs(3), "{took:?}");
}

#[sqlx::test]
async fn a_slow_provider_alone_gets_its_answer_in(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    app.mocks.yahoo.set_search(vec![instrument("YAHOO", "XYZ")]);
    app.mocks
        .yahoo
        .set_search_takes(Some(Duration::from_millis(2_500)));

    let (status, hits, took) = search(&app, &token, "xyz").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hits, ["YAHOO:XYZ"]);
    assert!(took >= Duration::from_millis(2_500), "{took:?}");
}

#[sqlx::test]
async fn a_partial_answer_is_not_kept(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let (binance, yahoo) = (&app.mocks.binance, &app.mocks.yahoo);
    binance.set_search(vec![instrument("BINANCE", "XYZUSDT")]);
    yahoo.set_search(vec![instrument("YAHOO", "XYZ")]);
    yahoo.set_search_takes(Some(Duration::from_millis(1_800)));

    let (_, hits, _) = search(&app, &token, "xyz").await;
    assert_eq!(hits, ["BINANCE:XYZUSDT"]);
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    // The late answer was not thrown away, and Yahoo is not asked again.
    let (_, hits, took) = search(&app, &token, "XYZ").await;
    assert_eq!(hits, ["YAHOO:XYZ", "BINANCE:XYZUSDT"]);
    assert!(took < Duration::from_millis(900), "{took:?}");
    assert_eq!(yahoo.searched(), ["xyz"]);
    // Binance searches its list in memory, which may have grown meanwhile.
    assert_eq!(binance.searched(), ["xyz", "XYZ"]);

    // A failure is not kept either.
    yahoo.set_search_takes(None);
    let (_, hits, _) = search(&app, &token, "xyzu").await;
    assert_eq!(hits, ["BINANCE:XYZUSDT"]);
    yahoo.set_search_takes(Some(Duration::ZERO));
    let (_, hits, _) = search(&app, &token, "xyzu").await;
    assert_eq!(hits, ["BINANCE:XYZUSDT", "YAHOO:XYZ"]);
}

#[sqlx::test]
async fn results_from_a_users_keys_stay_with_the_user(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;
    let (_, carol) = app.user("carol").await;
    app.mocks.yahoo.set_search(vec![instrument("YAHOO", "XYZ")]);
    let first = alpaca(&app, "PKALICE00001", "XYZ.A");
    alpaca(&app, "PKBOB0000001", "XYZ.B");
    save_keys(&app, &alice, "PKALICE00001").await;
    save_keys(&app, &bob, "PKBOB0000001").await;

    for _ in 0..2 {
        let (_, hits, _) = search(&app, &alice, "xyz").await;
        assert_eq!(hits, ["YAHOO:XYZ", "ALPACA:XYZ.A"]);
        let (_, hits, _) = search(&app, &bob, "xyz").await;
        assert_eq!(hits, ["YAHOO:XYZ", "ALPACA:XYZ.B"]);
        let (_, hits, _) = search(&app, &carol, "xyz").await;
        assert_eq!(hits, ["YAHOO:XYZ"]);
    }
    assert_eq!(first.searched(), ["xyz", "xyz"]);
    // What needs no key is asked once for everybody.
    assert_eq!(app.mocks.yahoo.searched(), ["xyz"]);

    // New keys: nothing found with the old ones is left.
    alpaca(&app, "PKALICE00002", "XYZ.C");
    save_keys(&app, &alice, "PKALICE00002").await;
    let (_, hits, _) = search(&app, &alice, "xyz").await;
    assert_eq!(hits, ["YAHOO:XYZ", "ALPACA:XYZ.C"]);
}

#[sqlx::test]
async fn only_when_nothing_is_left_is_it_an_error(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    app.mocks.binance.set_search_takes(None);
    app.mocks.yahoo.set_search_takes(None);
    let (status, code, _) = search(&app, &token, "xyz").await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(code, ["provider_error"]);
    let (status, hits, _) = search(&app, &token, "nq").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hits, ["CME:NQ1!"]);
    // Somebody answered: there is no such symbol.
    app.mocks.binance.set_search_takes(Some(Duration::ZERO));
    let (status, hits, _) = search(&app, &token, "xyz").await;
    assert_eq!((status, hits.len()), (StatusCode::OK, 0));
}

#[sqlx::test]
async fn failed_bars_name_the_provider(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    app.mocks.yahoo.set_history_fails(true);
    // Which provider serves a stock is not visible from its symbol.
    let path = "/api/v1/bars?symbol=NASDAQ:XYZ&timeframe=60&limit=10";
    let (status, body) = app.call("GET", path, Some(&token), None).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(body["code"], "provider_error");
    assert_eq!(body["provider"], "YAHOO");
    // Errors that are nobody's fault do not blame anyone.
    let path = "/api/v1/bars?symbol=CME:NOPE1!&timeframe=60";
    let (status, body) = app.call("GET", path, Some(&token), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.get("provider").is_none(), "{body}");
}
