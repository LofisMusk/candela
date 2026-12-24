//! Exchange symbols (`CME:NQ1!`, `NASDAQ:AAPL`): one symbol per market, the
//! free provider's bars where it has them and Databento's before that.
//! Databento is a wiremock; never calls the real API.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::StatusCode;
use candela_market::HistoryLimit;
use candela_market::databento::dbn::encode_ohlcv;
use candela_model::{Bar, Instrument, InstrumentKind, Session, Symbol, Timeframe};
use candela_server::market::MAX_SPAN_BARS;
use common::{TestApp, now_ms};
use serde_json::Value;
use sqlx::PgPool;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const MIN: i64 = 60_000;
const H: i64 = 60 * MIN;
const DAY: i64 = 86_400_000;

fn bar(time: i64, close: f64) -> Bar {
    Bar {
        time,
        open: close,
        high: close + 1.0,
        low: close - 1.0,
        close,
        volume: 1.0,
    }
}

fn bars_of(body: &Value) -> Vec<Bar> {
    serde_json::from_value(body["bars"].clone()).unwrap()
}

fn rfc3339(ms: i64) -> String {
    let t = time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000).unwrap();
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:00.000000000Z",
        t.year(),
        u8::from(t.month()),
        t.day(),
        t.hour(),
        t.minute()
    )
}

/// 15:00Z (09:00 CT, inside the Globex session) of the Wednesday on or
/// before `t`.
fn wednesday_15z(t: i64) -> i64 {
    let mut day = t.div_euclid(DAY) * DAY;
    // 1970-01-01 was a Thursday: weekday 3 (Wednesday) is (day / DAY + 4) % 7.
    while (day / DAY + 4) % 7 != 3 {
        day -= DAY;
    }
    day + 15 * H
}

/// 15:00Z of a weekday (inside the Globex session) that Yahoo's 30 days of
/// minutes no longer reach, yet close enough for one `/bars` request of
/// minutes to span it: 31 to 35 days before `now`, whatever day that is.
fn before_yahoo_minutes(now: i64) -> i64 {
    let mut day = (now - 32 * DAY).div_euclid(DAY) * DAY;
    // Sunday is 0 and Saturday 6, as in `wednesday_15z`.
    while matches!((day / DAY + 4) % 7, 0 | 6) {
        day -= DAY;
    }
    day + 15 * H
}

#[test]
fn before_yahoo_minutes_suits_every_hour_of_the_week() {
    // Two weeks from Monday 2026-12-21, to the last minute of each hour.
    let monday = 1_797_811_200_000;
    for minute in (0..14 * 24 * 60).filter(|m| m % 60 == 0 || m % 60 == 59) {
        let now = monday + minute * MIN;
        let old = before_yahoo_minutes(now);
        assert!(now - old > 31 * DAY, "{minute}: Yahoo still has it");
        assert!((now - (old - H)) / MIN < MAX_SPAN_BARS, "{minute}: too far");
        let date = time::OffsetDateTime::from_unix_timestamp(old / 1000).unwrap();
        assert!(
            date.weekday().number_from_monday() <= 5 && date.hour() == 15,
            "{minute}: {date}"
        );
    }
}

/// A Databento mock with `ohlcv-1m` data until yesterday, a fixed quote and
/// the given minutes for every purchase.
async fn databento(minutes: &[Bar]) -> MockServer {
    let server = MockServer::start().await;
    let end = rfc3339(now_ms() - DAY);
    Mock::given(method("GET"))
        .and(path("/v0/metadata.get_dataset_range"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"start":"2010-06-06T00:00:00.000000000Z","end":"{end}",
                "schema":{{"ohlcv-1m":{{"start":"2010-06-06T00:00:00.000000000Z","end":"{end}"}}}}}}"#
        )))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v0/metadata.get_cost"))
        .respond_with(ResponseTemplate::new(200).set_body_string("0.002"))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v0/timeseries.get_range"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(encode_ohlcv(minutes, 7)))
        .mount(&server)
        .await;
    server
}

async fn calls(server: &MockServer, endpoint: &str) -> Vec<String> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == format!("/v0/{endpoint}"))
        .map(|r| String::from_utf8_lossy(&r.body).into_owned())
        .collect()
}

fn app_with(pool: PgPool, server: &MockServer) -> TestApp {
    let uri = server.uri();
    let app = TestApp::with_env(
        pool,
        &[
            ("CANDELA_DATABENTO_API_KEY", "db-test-0123456789"),
            ("CANDELA_DATABENTO_URL", uri.as_str()),
        ],
    );
    yahoo_depth(&app);
    app
}

/// Yahoo keeps 1-minute bars for 30 days, as the real one does.
fn yahoo_depth(app: &TestApp) {
    app.mocks.yahoo.set_history_limits(vec![HistoryLimit {
        up_to: Timeframe::Minutes(1),
        max_age_days: 30,
    }]);
}

#[sqlx::test]
async fn nq1_is_yahoo_until_its_history_ends_then_databento(pool: PgPool) {
    let now = now_ms();
    let old = before_yahoo_minutes(now);
    let recent = (now - 2 * DAY).div_euclid(MIN) * MIN;
    let db = databento(&[bar(old, 100.0)]).await;
    let app = app_with(pool.clone(), &db);
    app.mocks
        .yahoo
        .set_history("NQ=F", vec![bar(recent, 200.0)]);
    let (_, token) = app.user("alice").await;

    let url = |from: i64, to: i64| {
        format!("/api/v1/bars?symbol=CME:NQ1!&timeframe=1&from={from}&to={to}")
    };
    let (status, body) = app.get(&url(old - H, now), &token).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["symbol"], "CME:NQ1!");
    assert_eq!(body["source"], "YAHOO:NQ=F");
    assert_eq!(bars_of(&body), vec![bar(old, 100.0), bar(recent, 200.0)]);

    // Only what Yahoo no longer has was bought: the front month, calendar roll,
    // ending where Yahoo's 30 days begin (plus a day of margin).
    let ranges = calls(&db, "timeseries.get_range").await;
    assert_eq!(ranges.len(), 1, "{ranges:?}");
    assert!(ranges[0].contains("symbols=NQ.c.0"), "{}", ranges[0]);
    let end: i64 = ranges[0]
        .split('&')
        .find_map(|kv| kv.strip_prefix("end="))
        .unwrap()
        .parse()
        .unwrap();
    // Purchases are whole UTC days, so the last one ends at the midnight
    // after the seam at the latest.
    let seam = now - 29 * DAY + DAY;
    let end = end / 1_000_000;
    assert!(
        end > seam - 2 * DAY && end <= seam + DAY,
        "{end} vs seam {seam}"
    );

    // Inside Yahoo's window: no Databento call at all.
    let before = db.received_requests().await.unwrap().len();
    let (status, body) = app.get(&url(now - 5 * DAY, now), &token).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bars_of(&body), vec![bar(recent, 200.0)]);
    // Daily bars: Yahoo keeps decades of them, so Databento is never asked.
    let (status, _) = app
        .get(
            &format!(
                "/api/v1/bars?symbol=CME:NQ1!&timeframe=1D&from={}&to={now}",
                now - 3000 * DAY
            ),
            &token,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(db.received_requests().await.unwrap().len(), before);
}

#[sqlx::test]
async fn second_months_come_from_databento_alone(pool: PgPool) {
    let old = wednesday_15z(now_ms() - 10 * DAY);
    let db = databento(&[bar(old, 50.0)]).await;
    let app = app_with(pool, &db);
    let (_, token) = app.user("alice").await;

    let (status, info) = app
        .get("/api/v1/symbols/resolve?symbol=NYMEX:CL2!", &token)
        .await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!(info["symbol"], "NYMEX:CL2!");
    assert_eq!(info["instrument"]["symbol"], "NYMEX:CL2!");
    assert_eq!(
        info["instrument"]["name"],
        "Crude Oil (WTI) Futures (2nd contract)"
    );
    let (status, body) = app
        .get(
            &format!(
                "/api/v1/bars?symbol=NYMEX:CL2!&timeframe=1&from={}&to={}",
                old - H,
                old + H
            ),
            &token,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bars_of(&body), vec![bar(old, 50.0)]);
    let ranges = calls(&db, "timeseries.get_range").await;
    assert!(ranges[0].contains("symbols=CL.c.1"), "{}", ranges[0]);
}

#[sqlx::test]
async fn resolve_names_exchange_symbols(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;

    let (status, nq) = app
        .get("/api/v1/symbols/resolve?symbol=CME:NQ1!", &token)
        .await;
    assert_eq!(status, StatusCode::OK, "{nq}");
    assert_eq!(nq["source"], "YAHOO:NQ=F");
    assert_eq!(nq["instrument"]["symbol"], "CME:NQ1!");
    assert_eq!(nq["instrument"]["name"], "E-mini Nasdaq-100 Futures");
    assert_eq!(nq["instrument"]["exchange"], "CME");
    assert_eq!(nq["instrument"]["tick_size"], 0.25);
    assert_eq!(nq["instrument"]["timezone"], "America/Chicago");

    // Stocks keep the serving provider's metadata under their own name.
    let (status, brk) = app
        .get("/api/v1/symbols/resolve?symbol=NYSE:BRK.B", &token)
        .await;
    assert_eq!(status, StatusCode::OK, "{brk}");
    assert_eq!(brk["source"], "YAHOO:BRK-B");
    assert_eq!(brk["instrument"]["symbol"], "NYSE:BRK.B");
    assert_eq!(brk["instrument"]["exchange"], "NYSE");
    assert_eq!(brk["instrument"]["name"], "BRK-B test instrument");

    // Gold is listed on COMEX, not CME; unknown roots are unknown symbols.
    for bad in ["CME:GC1!", "CME:XX1!", "NYSE:toolong"] {
        let (status, body) = app
            .get(&format!("/api/v1/symbols/resolve?symbol={bad}"), &token)
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{bad}: {body}");
    }
    // Without Databento there is no second month (Yahoo has no such series).
    let (status, body) = app
        .get("/api/v1/symbols/resolve?symbol=CME:NQ2!", &token)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["code"], "unsupported");
    let (status, body) = app
        .get("/api/v1/symbols/resolve?symbol=FOO:BAR", &token)
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["code"], "validation_failed");
}

#[sqlx::test]
async fn without_databento_exchange_symbols_are_the_free_provider(pool: PgPool) {
    let app = TestApp::new(pool);
    yahoo_depth(&app);
    let now = now_ms();
    let recent = (now - DAY).div_euclid(MIN) * MIN;
    app.mocks.yahoo.set_history("ES=F", vec![bar(recent, 7.0)]);
    let (_, token) = app.user("alice").await;
    let (status, body) = app
        .get(
            &format!(
                "/api/v1/bars?symbol=CME:ES1!&timeframe=1&from={}&to={now}",
                now - 34 * DAY
            ),
            &token,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(bars_of(&body), vec![bar(recent, 7.0)]);
}

#[sqlx::test]
async fn search_lists_exchange_symbols_first(pool: PgPool) {
    let app = TestApp::new(pool);
    let stock = |ticker: &str, exchange: &str, kind| Instrument {
        symbol: Symbol::new("YAHOO", ticker).unwrap(),
        name: format!("{ticker} Inc."),
        kind,
        exchange: exchange.into(),
        currency: "USD".into(),
        base_currency: None,
        tick_size: 0.01,
        timezone: "America/New_York".parse().unwrap(),
        session: "0930-1600:23456".parse::<Session>().unwrap(),
    };
    app.mocks.yahoo.set_search(vec![
        stock("AAPL", "NasdaqGS", InstrumentKind::Stock),
        stock("AAPL.L", "LSE", InstrumentKind::Stock),
        stock("NQ=F", "CME", InstrumentKind::Futures),
    ]);
    let (_, token) = app.user("alice").await;
    let symbols = |hits: &Value| -> Vec<String> {
        hits.as_array()
            .unwrap()
            .iter()
            .map(|h| h["symbol"].as_str().unwrap().to_owned())
            .collect()
    };

    let (status, hits) = app.get("/api/v1/symbols?q=aapl", &token).await;
    assert_eq!(status, StatusCode::OK, "{hits}");
    let list = symbols(&hits);
    // One merged NQ (from the Yahoo hit) and one merged AAPL, then the
    // providers' own symbols.
    assert_eq!(list[..2], ["NASDAQ:AAPL", "CME:NQ1!"], "{list:?}");
    assert_eq!(hits[0]["exchange"], "NASDAQ");
    assert!(list.contains(&"YAHOO:AAPL".to_owned()));
    assert!(!list.iter().any(|s| s.starts_with("LSE:")));

    let (_, hits) = app.get("/api/v1/symbols?q=nq1!", &token).await;
    assert_eq!(hits[0]["symbol"], "CME:NQ1!");
    assert_eq!(hits[0]["name"], "E-mini Nasdaq-100 Futures");
    // No second months without Databento.
    let (_, hits) = app.get("/api/v1/symbols?q=NQ2!", &token).await;
    assert!(!symbols(&hits).contains(&"CME:NQ2!".to_owned()));
    // A provider filter returns that provider's own symbols only.
    let (_, hits) = app
        .get("/api/v1/symbols?q=aapl&provider=YAHOO", &token)
        .await;
    assert!(symbols(&hits).iter().all(|s| s.starts_with("YAHOO:")));
}

#[sqlx::test]
async fn popular_symbols(pool: PgPool) {
    let app = TestApp::new(pool);
    let path = "/api/v1/symbols/popular";
    let (status, _) = app.call("GET", path, None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (_, token) = app.user("alice").await;
    let (status, list) = app.get(path, &token).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_eq!(list[0]["symbol"], "CME:NQ1!");
    assert_eq!(list[0]["name"], "E-mini Nasdaq-100 Futures");
    assert_eq!(list[0]["code"], "NQ");
    // Futures are written exactly like the search writes them.
    let (_, hits) = app.get("/api/v1/symbols?q=NQ1!", &token).await;
    for key in ["symbol", "name", "kind", "exchange"] {
        assert_eq!(list[0][key], hits[0][key], "{key}");
    }
}
