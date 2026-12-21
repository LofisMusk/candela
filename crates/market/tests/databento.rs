//! Databento client against a local mock server. No real Databento calls.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use candela_market::databento::{
    ApiKey, Databento, DatabentoConfig, RangeRequest, SType, dbn::encode_ohlcv,
};
use candela_market::{Error, RateLimit, RetryPolicy};
use candela_model::Bar;
use wiremock::matchers::{body_string_contains, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// `base64("db-test-key:")`.
const AUTH: &str = "Basic ZGItdGVzdC1rZXk6";

async fn setup() -> (MockServer, Databento) {
    let server = MockServer::start().await;
    let client = Databento::with_config(
        ApiKey::new("db-test-key"),
        DatabentoConfig {
            base: server.uri(),
            rate_limit: RateLimit {
                burst: 100.0,
                per_second: 100.0,
            },
            retry: RetryPolicy {
                max_retries: 2,
                base_delay: Duration::from_millis(1),
                max_delay: Duration::from_millis(5),
            },
            ..DatabentoConfig::default()
        },
    );
    (server, client)
}

fn es_request() -> RangeRequest {
    RangeRequest {
        dataset: "GLBX.MDP3".into(),
        symbol: "ES.c.0".into(),
        stype_in: SType::Continuous,
        from: 1_764_547_200_000,
        to: 1_764_633_600_000,
    }
}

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

#[tokio::test]
async fn cost_posts_the_exact_range() {
    let (server, db) = setup().await;
    Mock::given(method("POST"))
        .and(path("/v0/metadata.get_cost"))
        .and(header("authorization", AUTH))
        .and(body_string_contains("dataset=GLBX.MDP3"))
        .and(body_string_contains("symbols=ES.c.0"))
        .and(body_string_contains("schema=ohlcv-1m"))
        .and(body_string_contains("stype_in=continuous"))
        .and(body_string_contains("start=1764547200000000000"))
        .and(body_string_contains("end=1764633600000000000"))
        .respond_with(ResponseTemplate::new(200).set_body_string("0.0123"))
        .expect(1)
        .mount(&server)
        .await;
    assert_eq!(db.cost(&es_request()).await.unwrap(), 0.0123);
}

#[tokio::test]
async fn get_range_decodes_dbn_bars() {
    let (server, db) = setup().await;
    let t = 1_764_547_200_000;
    // Out of order with a duplicate, as a defensive check.
    let bars = vec![
        bar(t + 60_000, 6801.0, 6802.5, 6800.75, 6802.0, 12.0),
        bar(t, 6800.0, 6801.25, 6799.5, 6801.0, 30.0),
        bar(t, 6800.0, 6801.25, 6799.5, 6801.0, 30.0),
    ];
    let body = encode_ohlcv(&bars, 5482);
    Mock::given(method("POST"))
        .and(path("/v0/timeseries.get_range"))
        .and(header("authorization", AUTH))
        .and(body_string_contains("encoding=dbn"))
        .and(body_string_contains("compression=none"))
        .and(body_string_contains("stype_out=instrument_id"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(body.clone()))
        .expect(1)
        .mount(&server)
        .await;
    let got = db.ohlcv_1m(&es_request()).await.unwrap();
    assert_eq!(got.bytes, body.len() as u64);
    assert_eq!(got.records, 3);
    assert_eq!(got.bars, vec![bars[1], bars[0]]);
}

#[tokio::test]
async fn dataset_range_prefers_the_schema_range() {
    let (server, db) = setup().await;
    Mock::given(method("GET"))
        .and(path("/v0/metadata.get_dataset_range"))
        .and(query_param("dataset", "GLBX.MDP3"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"start":"2010-06-06T00:00:00.000000000Z","end":"2026-12-21T10:00:00.000000000Z",
                "schema":{"ohlcv-1m":{"start":"2010-06-06T00:00:00.000000000Z",
                                      "end":"2026-12-21T00:00:00.000000000Z"}}}"#,
        ))
        .mount(&server)
        .await;
    let r = db.dataset_range("GLBX.MDP3").await.unwrap();
    assert_eq!(r.start, 1_275_782_400_000);
    assert_eq!(r.end, 1_797_811_200_000);
}

#[tokio::test]
async fn symbology_resolve_reports_unknown_tickers() {
    let (server, db) = setup().await;
    Mock::given(method("POST"))
        .and(path("/v0/symbology.resolve"))
        .and(body_string_contains("symbols=AAPL"))
        .and(body_string_contains("start_date=2026-12-01"))
        .and(body_string_contains("end_date=2026-12-21"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"result":{"AAPL":[{"d0":"2026-12-01","d1":"2026-12-21","s":"38"}]},
                "not_found":[],"partial":[],"status":0}"#,
        ))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/v0/symbology.resolve"))
        .and(body_string_contains("symbols=ZZZZ"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(r#"{"result":{},"not_found":["ZZZZ"],"status":2}"#),
        )
        .mount(&server)
        .await;
    // 2026-12-01 .. 2026-12-21
    let (from, to) = (1_796_083_200_000, 1_797_811_200_000);
    assert!(
        db.symbol_exists("EQUS.MINI", "AAPL", SType::RawSymbol, from, to)
            .await
            .unwrap()
    );
    assert!(
        !db.symbol_exists("EQUS.MINI", "ZZZZ", SType::RawSymbol, from, to)
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn errors_are_mapped_without_the_key() {
    let (server, db) = setup().await;
    Mock::given(path("/v0/metadata.get_cost"))
        .respond_with(
            ResponseTemplate::new(401)
                .set_body_string(r#"{"detail":"Invalid username in Basic auth ('db-test-key')"}"#),
        )
        .mount(&server)
        .await;
    Mock::given(path("/v0/timeseries.get_range"))
        .respond_with(
            ResponseTemplate::new(422).set_body_string(
                r#"{"detail":"The end in the query is after the available range."}"#,
            ),
        )
        .mount(&server)
        .await;
    assert!(matches!(
        db.cost(&es_request()).await,
        Err(Error::Unauthorized)
    ));
    let err = db.ohlcv_1m(&es_request()).await.unwrap_err();
    assert!(matches!(&err, Error::Unsupported(m) if m.contains("available range")));
    assert!(!err.to_string().contains("db-test-key"));
}

#[tokio::test]
async fn throttling_and_server_errors_are_retried() {
    let (server, db) = setup().await;
    Mock::given(path("/v0/metadata.get_cost"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "0"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(path("/v0/metadata.get_cost"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(path("/v0/metadata.get_cost"))
        .respond_with(ResponseTemplate::new(200).set_body_string("1.5"))
        .mount(&server)
        .await;
    assert_eq!(db.cost(&es_request()).await.unwrap(), 1.5);
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}
