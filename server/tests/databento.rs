//! Databento history: budget, cache, single-flight and routing, against a
//! wiremock Databento and a real PostgreSQL. Never calls the real API.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use axum::http::StatusCode;
use candela_market::databento::dbn::encode_ohlcv;
use candela_model::Bar;
use common::{TestApp, now_ms};
use serde_json::Value;
use sqlx::PgPool;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const MIN: i64 = 60_000;
const H: i64 = 60 * MIN;
const DAY: i64 = 86_400_000;
/// 2025-12-01T00:00Z, a Monday.
const MON_UTC: i64 = 1_764_547_200_000;
/// 00:00 CT of 2025-12-01 (06:00Z): how CME daily bars are stamped.
const MON_CT: i64 = MON_UTC + 6 * H;

fn bar(time: i64, o: f64, h: f64, l: f64, c: f64, v: f64) -> Bar {
    Bar {
        time,
        open: o,
        high: h,
        low: l,
        close: c,
        volume: v,
    }
}

/// Monday 2025-12-01's ES session (17:00 CT Sunday – 16:00 CT Monday), plus a
/// minute in the maintenance break and one of Tuesday's session.
fn es_minutes() -> Vec<Bar> {
    vec![
        bar(MON_UTC - H, 6800.0, 6801.0, 6799.0, 6800.5, 100.0),
        bar(
            MON_UTC + 14 * H + 30 * MIN,
            6805.0,
            6820.0,
            6790.25,
            6815.0,
            400.0,
        ),
        bar(
            MON_UTC + 21 * H + 59 * MIN,
            6815.0,
            6816.0,
            6810.0,
            6811.0,
            50.0,
        ),
        bar(MON_UTC + 22 * H + 30 * MIN, 1.0, 9999.0, 0.25, 1.0, 7.0),
        bar(MON_UTC + 23 * H, 6812.0, 6815.0, 6811.75, 6814.0, 20.0),
    ]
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

struct Databento {
    server: MockServer,
}

impl Databento {
    /// A mock with `ohlcv-1m` data from 2010 until `end`.
    async fn start(end: i64) -> Self {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v0/metadata.get_dataset_range"))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!(
                r#"{{"start":"2010-06-06T00:00:00.000000000Z","end":"{e}",
                    "schema":{{"ohlcv-1m":{{"start":"2010-06-06T00:00:00.000000000Z","end":"{e}"}}}}}}"#,
                e = rfc3339(end)
            )))
            .mount(&server)
            .await;
        Self { server }
    }

    async fn cost(&self, usd: &str) {
        Mock::given(method("POST"))
            .and(path("/v0/metadata.get_cost"))
            .respond_with(ResponseTemplate::new(200).set_body_string(usd.to_owned()))
            .mount(&self.server)
            .await;
    }

    async fn range(&self, bars: &[Bar], delay: Duration) {
        Mock::given(method("POST"))
            .and(path("/v0/timeseries.get_range"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_bytes(encode_ohlcv(bars, 5482))
                    .set_delay(delay),
            )
            .mount(&self.server)
            .await;
    }

    async fn calls(&self, endpoint: &str) -> usize {
        self.server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.url.path() == format!("/v0/{endpoint}"))
            .count()
    }

    fn env(&self, budget: &'static str) -> Vec<(&'static str, String)> {
        vec![
            ("CANDELA_DATABENTO_API_KEY", "db-test-0123456789".into()),
            ("CANDELA_DATABENTO_URL", self.server.uri()),
            ("CANDELA_DATABENTO_MONTHLY_BUDGET_USD", budget.into()),
            ("CANDELA_ADMINS", "Boss".into()),
        ]
    }
}

fn app(pool: PgPool, env: &[(&'static str, String)]) -> TestApp {
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
    TestApp::with_env(pool, &env)
}

fn bars_of(body: &Value) -> Vec<Bar> {
    serde_json::from_value(body["bars"].clone()).unwrap()
}

fn monday_daily() -> String {
    format!(
        "/api/v1/bars?symbol=DATABENTO:ES.c.0&timeframe=1D&from={MON_CT}&to={}",
        MON_CT + DAY
    )
}

#[sqlx::test]
async fn buys_whole_days_once_and_serves_the_cache_afterwards(pool: PgPool) {
    let db = Databento::start(now_ms() - DAY).await;
    db.cost("0.0042").await;
    db.range(&es_minutes(), Duration::ZERO).await;
    let app = app(pool.clone(), &db.env("10"));
    let (_, token) = app.user("alice").await;

    let (status, body) = app.get(&monday_daily(), &token).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["source"], "DATABENTO:ES.c.0");
    // Monday's session: Sunday 17:00 CT to Monday 16:00 CT, break excluded.
    assert_eq!(
        bars_of(&body),
        vec![bar(MON_CT, 6800.0, 6820.0, 6790.25, 6811.0, 550.0)]
    );
    // One quote, one purchase: whole UTC days around the session.
    assert_eq!(db.calls("metadata.get_cost").await, 1);
    assert_eq!(db.calls("timeseries.get_range").await, 1);
    let req = &db.server.received_requests().await.unwrap();
    let range = req
        .iter()
        .find(|r| r.url.path() == "/v0/timeseries.get_range")
        .unwrap();
    let form = String::from_utf8_lossy(&range.body);
    assert!(form.contains("symbols=ES.c.0"), "{form}");
    assert!(form.contains("stype_in=continuous"), "{form}");
    assert!(form.contains("schema=ohlcv-1m"), "{form}");
    // 2025-11-30T00:00Z .. 2025-12-03T00:00Z
    assert!(
        form.contains(&format!("start={}000000", MON_UTC - DAY)),
        "{form}"
    );
    assert!(
        form.contains(&format!("end={}000000", MON_UTC + 2 * DAY)),
        "{form}"
    );

    // The spend is recorded with what was received.
    let row = sqlx::query!(
        "SELECT symbol, quoted_micros, cost_micros, status, records FROM databento_requests"
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(row.symbol, "ES.c.0");
    assert_eq!((row.quoted_micros, row.cost_micros), (4_200, 4_200));
    assert_eq!(row.status, "ok");
    assert_eq!(row.records, Some(5));

    // Again, and as 4-hour bars from the same minutes: zero HTTP calls.
    let before = db.server.received_requests().await.unwrap().len();
    let (status, again) = app.get(&monday_daily(), &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bars_of(&again), bars_of(&body));
    let (status, four) = app
        .get(
            &format!(
                "/api/v1/bars?symbol=DATABENTO:ES.c.0&timeframe=240&from={}&to={}",
                MON_UTC - H,
                MON_UTC + 23 * H
            ),
            &token,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{four}");
    assert_eq!(bars_of(&four).len(), 3);
    assert_eq!(db.server.received_requests().await.unwrap().len(), before);
}

#[sqlx::test]
async fn refuses_requests_over_the_budget_and_counts_spend(pool: PgPool) {
    let db = Databento::start(now_ms() - DAY).await;
    db.cost("0.01").await;
    db.range(&es_minutes(), Duration::ZERO).await;
    let app = app(pool.clone(), &db.env("0.025"));
    let (_, token) = app.user("alice").await;
    let week = |w: i64| {
        let to = MON_CT - w * 7 * DAY;
        format!(
            "/api/v1/bars?symbol=DATABENTO:ES.c.0&timeframe=1D&from={}&to={to}",
            to - DAY
        )
    };
    assert_eq!(app.get(&week(0), &token).await.0, StatusCode::OK);
    assert_eq!(app.get(&week(1), &token).await.0, StatusCode::OK);
    let (status, body) = app.get(&week(2), &token).await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED, "{body}");
    assert_eq!(body["code"], "databento_budget_exceeded");
    assert_eq!(body["title"], "Databento budget for this month used up");
    // Quoted, but never bought.
    assert_eq!(db.calls("metadata.get_cost").await, 3);
    assert_eq!(db.calls("timeseries.get_range").await, 2);

    // Admins see the month-to-date spend; others may not.
    let (status, _) = app.get("/api/v1/admin/databento", &token).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (_, boss) = app.user("boss").await;
    let (status, usage) = app.get("/api/v1/admin/databento", &boss).await;
    assert_eq!(status, StatusCode::OK, "{usage}");
    assert_eq!(usage["enabled"], true);
    assert_eq!(usage["budget_usd"], 0.025);
    assert_eq!(usage["spent_usd"], 0.02);
    assert_eq!(usage["remaining_usd"], 0.005);
    assert_eq!(usage["requests"], 2);
    assert!(
        usage["month_start"]
            .as_str()
            .unwrap()
            .ends_with("-01T00:00:00Z")
    );
}

#[sqlx::test]
async fn failed_purchases_are_not_counted(pool: PgPool) {
    let db = Databento::start(now_ms() - DAY).await;
    db.cost("0.5").await;
    Mock::given(path("/v0/timeseries.get_range"))
        .respond_with(ResponseTemplate::new(400).set_body_string(r#"{"detail":"bad request"}"#))
        .mount(&db.server)
        .await;
    let app = app(pool.clone(), &db.env("1"));
    let (_, token) = app.user("alice").await;
    let (status, _) = app.get(&monday_daily(), &token).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let row = sqlx::query!("SELECT status, cost_micros FROM databento_requests")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!((row.status.as_str(), row.cost_micros), ("failed", 0));
}

#[sqlx::test]
async fn concurrent_identical_requests_buy_once(pool: PgPool) {
    let db = Databento::start(now_ms() - DAY).await;
    db.cost("0.01").await;
    db.range(&es_minutes(), Duration::from_millis(300)).await;
    let app = app(pool.clone(), &db.env("10"));
    let (_, token) = app.user("alice").await;
    let url = monday_daily();
    let results = futures_util::future::join_all((0..10).map(|_| app.get(&url, &token))).await;
    for (status, body) in &results {
        assert_eq!(*status, StatusCode::OK, "{body}");
        assert_eq!(bars_of(body).len(), 1);
    }
    assert_eq!(db.calls("timeseries.get_range").await, 1);
    assert_eq!(db.calls("metadata.get_cost").await, 1);
}

#[sqlx::test]
async fn empty_days_are_cached_and_before_the_dataset_nothing_is_bought(pool: PgPool) {
    let db = Databento::start(now_ms() - DAY).await;
    db.cost("0").await;
    db.range(&[], Duration::ZERO).await;
    let app = app(pool.clone(), &db.env("10"));
    let (_, token) = app.user("alice").await;
    // Christmas 2025: no trading.
    let xmas = MON_UTC + 24 * DAY + 6 * H;
    let url = format!(
        "/api/v1/bars?symbol=DATABENTO:ES.c.0&timeframe=1D&from={xmas}&to={}",
        xmas + DAY
    );
    let (status, body) = app.get(&url, &token).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(bars_of(&body).is_empty());
    app.get(&url, &token).await;
    assert_eq!(db.calls("timeseries.get_range").await, 1);

    // 2009 is before GLBX.MDP3 starts: marked complete without any call.
    let old = 1_230_768_000_000; // 2009-01-01
    let (status, _) = app
        .get(
            &format!(
                "/api/v1/bars?symbol=DATABENTO:ES.c.0&timeframe=1D&from={old}&to={}",
                old + 7 * DAY
            ),
            &token,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(db.calls("metadata.get_cost").await, 1);
    assert_eq!(db.calls("timeseries.get_range").await, 1);
}

#[sqlx::test]
async fn recent_minutes_come_from_the_free_provider(pool: PgPool) {
    // The boundary is a Wednesday 00:00Z at least two days ago (Tuesday
    // 18:00 CT, inside Wednesday's Globex session).
    let mut boundary = (now_ms() - 2 * DAY).div_euclid(DAY) * DAY;
    while (boundary / DAY + 4) % 7 != 3 {
        boundary -= DAY;
    }
    let db = Databento::start(boundary + 3 * H).await;
    db.cost("0.001").await;
    db.range(
        &[bar(boundary - 30 * MIN, 10.0, 11.0, 9.0, 10.5, 1.0)],
        Duration::ZERO,
    )
    .await;
    let app = app(pool.clone(), &db.env("10"));
    // Yahoo's ES=F shows the same market from the boundary on.
    app.mocks.yahoo.set_history(
        "ES=F",
        vec![bar(boundary + 30 * MIN, 10.5, 12.0, 10.25, 11.5, 2.0)],
    );
    let (_, token) = app.user("alice").await;
    let (status, body) = app
        .get(
            &format!(
                "/api/v1/bars?symbol=DATABENTO:ES.c.0&timeframe=1&from={}&to={}",
                boundary - H,
                boundary + H
            ),
            &token,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let times: Vec<i64> = bars_of(&body).iter().map(|b| b.time).collect();
    assert_eq!(times, vec![boundary - 30 * MIN, boundary + 30 * MIN]);
    // Only the day before the boundary was bought.
    let req = db.server.received_requests().await.unwrap();
    let range = req
        .iter()
        .find(|r| r.url.path() == "/v0/timeseries.get_range")
        .unwrap();
    let form = String::from_utf8_lossy(&range.body);
    assert!(form.contains(&format!("end={boundary}000000")), "{form}");
}

#[sqlx::test]
async fn symbols_resolve_and_search_when_configured(pool: PgPool) {
    let db = Databento::start(now_ms() - DAY).await;
    Mock::given(path("/v0/symbology.resolve"))
        .and(body_string_contains("symbols=MSFT"))
        .and(body_string_contains("dataset=EQUS.MINI"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"result":{"MSFT":[{"d0":"2026-12-01","d1":"2026-12-21","s":"9"}]},"not_found":[]}"#,
        ))
        .mount(&db.server)
        .await;
    Mock::given(path("/v0/symbology.resolve"))
        .and(body_string_contains("symbols=NOPE"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(r#"{"result":{},"not_found":["NOPE"]}"#),
        )
        .mount(&db.server)
        .await;
    let app = app(pool.clone(), &db.env("10"));
    let (_, token) = app.user("alice").await;

    let (status, es) = app
        .get("/api/v1/symbols/resolve?symbol=DATABENTO:ES.c.0", &token)
        .await;
    assert_eq!(status, StatusCode::OK, "{es}");
    assert_eq!(es["instrument"]["timezone"], "America/Chicago");
    assert_eq!(es["instrument"]["session"], "1700-1600:23456");
    assert_eq!(es["instrument"]["tick_size"], 0.25);

    let (status, msft) = app
        .get("/api/v1/symbols/resolve?symbol=DATABENTO:MSFT", &token)
        .await;
    assert_eq!(status, StatusCode::OK, "{msft}");
    assert_eq!(msft["instrument"]["session"], "0930-1600:23456");
    let (status, _) = app
        .get("/api/v1/symbols/resolve?symbol=DATABENTO:NOPE", &token)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = app
        .get("/api/v1/symbols/resolve?symbol=DATABENTO:XX.c.0", &token)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, hits) = app.get("/api/v1/symbols?q=ES", &token).await;
    assert_eq!(status, StatusCode::OK, "{hits}");
    let symbols: Vec<&str> = hits
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["symbol"].as_str().unwrap())
        .collect();
    assert!(symbols.contains(&"DATABENTO:ES.c.0"), "{symbols:?}");
    let (_, hits) = app.get("/api/v1/symbols?q=msft", &token).await;
    assert_eq!(hits[0]["symbol"], "DATABENTO:MSFT");

    let (_, providers) = app.get("/api/v1/providers", &token).await;
    let entry = providers
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "DATABENTO")
        .unwrap();
    assert_eq!(entry["available"], true);
}

#[sqlx::test]
async fn databento_symbols_need_a_server_key(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let (status, body) = app.get(&monday_daily(), &token).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["code"], "unsupported");
    let (_, providers) = app.get("/api/v1/providers", &token).await;
    let entry = providers
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "DATABENTO")
        .unwrap();
    assert_eq!(entry["available"], false);
    // Existing routing is unchanged.
    let (status, _) = app
        .get("/api/v1/symbols/resolve?symbol=BINANCE:BTCUSDT", &token)
        .await;
    assert_eq!(status, StatusCode::OK);
}
