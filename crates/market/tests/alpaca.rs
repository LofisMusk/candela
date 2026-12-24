//! Alpaca adapter against fixtures shaped like the documented API responses.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use candela_market::alpaca::{Alpaca, AlpacaConfig, AlpacaCredentials};
use candela_market::{Error, HistoryRequest, Provider, RateLimit, RetryPolicy};
use candela_model::{InstrumentKind, Timeframe};
use wiremock::matchers::{header, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

const OPEN: i64 = 1_764_599_400_000; // 2025-12-01T14:30:00Z = 09:30 EST
const MIN: i64 = 60_000;

fn json(name: &str) -> ResponseTemplate {
    let body = std::fs::read_to_string(format!(
        "{}/tests/fixtures/alpaca/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    ResponseTemplate::new(200).set_body_raw(body, "application/json")
}

async fn setup() -> (MockServer, Alpaca) {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v2/assets/AAPL"))
        .and(header("APCA-API-KEY-ID", "test-key"))
        .and(header("APCA-API-SECRET-KEY", "test-secret"))
        .respond_with(json("asset_aapl.json"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v2/assets"))
        .respond_with(json("assets.json"))
        .mount(&server)
        .await;
    let alpaca = Alpaca::with_config(
        AlpacaCredentials {
            key_id: "test-key".into(),
            secret_key: "test-secret".into(),
        },
        AlpacaConfig {
            data_rest: server.uri(),
            trading_rest: server.uri(),
            rate_limit: RateLimit {
                burst: 100.0,
                per_second: 100.0,
            },
            retry: RetryPolicy {
                max_retries: 1,
                base_delay: Duration::from_millis(1),
                max_delay: Duration::from_millis(5),
            },
            ..AlpacaConfig::default()
        },
    );
    (server, alpaca)
}

#[tokio::test]
async fn instrument_and_search() {
    let (_server, alpaca) = setup().await;
    let aapl = alpaca.instrument("aapl").await.unwrap();
    assert_eq!(aapl.symbol.to_string(), "ALPACA:AAPL");
    assert_eq!(aapl.kind, InstrumentKind::Stock);
    assert_eq!(aapl.exchange, "NASDAQ");
    assert_eq!(aapl.timezone.name(), "America/New_York");
    assert_eq!(aapl.session.to_string(), "0930-1600:23456");

    let hits = alpaca.search("AAP").await.unwrap();
    let tickers: Vec<&str> = hits.iter().map(|i| i.symbol.ticker()).collect();
    assert_eq!(tickers, ["AAPL", "AAPU"]);
    let by_name = alpaca.search("apple").await.unwrap();
    assert_eq!(by_name[0].symbol.ticker(), "AAPL");
    let spy = alpaca.search("SPY").await.unwrap();
    assert_eq!(spy[0].kind, InstrumentKind::Fund);
}

#[tokio::test]
async fn hourly_history_from_30min_pages_without_premarket() {
    let (server, alpaca) = setup().await;
    Mock::given(method("GET"))
        .and(path("/v2/stocks/bars"))
        .and(query_param("symbols", "AAPL"))
        .and(query_param("timeframe", "30Min"))
        .and(query_param("feed", "iex"))
        .and(query_param_is_missing("page_token"))
        .respond_with(json("bars_aapl_30min_page1.json"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v2/stocks/bars"))
        .and(query_param(
            "page_token",
            "QUFQTHxNfDIwMjUtMTItMDFUMTU6MDA6MDBa",
        ))
        .respond_with(json("bars_aapl_30min_page2.json"))
        .expect(1)
        .mount(&server)
        .await;
    let bars = alpaca
        .history(HistoryRequest {
            ticker: "AAPL".into(),
            timeframe: Timeframe::Minutes(60),
            from: OPEN,
            to: OPEN + 120 * MIN,
        })
        .await
        .unwrap();
    assert_eq!(bars.len(), 2);
    let b = bars[0];
    assert_eq!(
        (b.time, b.open, b.high, b.low, b.close, b.volume),
        (OPEN, 278.66, 280.4, 278.2, 279.1, 328_766.0)
    );
    let b = bars[1];
    assert_eq!(
        (b.time, b.open, b.high, b.low, b.close, b.volume),
        (OPEN + 60 * MIN, 279.12, 279.5, 278.4, 278.75, 98_120.0)
    );
}

#[tokio::test]
async fn bad_key_is_unauthorized_and_unknown_is_not_found() {
    let (server, alpaca) = setup().await;
    Mock::given(method("GET"))
        .and(path("/v2/assets/ZZZZ"))
        .respond_with(
            ResponseTemplate::new(404)
                .set_body_string(r#"{"code":40410000,"message":"asset not found"}"#),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v2/assets/MSFT"))
        .respond_with(ResponseTemplate::new(401).set_body_string(r#"{"message":"unauthorized."}"#))
        .mount(&server)
        .await;
    assert!(matches!(
        alpaca.instrument("ZZZZ").await,
        Err(Error::NotFound(_))
    ));
    assert!(matches!(
        alpaca.instrument("MSFT").await,
        Err(Error::Unauthorized)
    ));
    assert!(matches!(
        alpaca.instrument("../etc").await,
        Err(Error::NotFound(_))
    ));
}

#[tokio::test]
async fn the_symbol_list_survives_a_caller_that_gives_up() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v2/assets"))
        .and(header("APCA-API-KEY-ID", "test-key"))
        .respond_with(json("assets.json").set_delay(Duration::from_millis(300)))
        .expect(1)
        .mount(&server)
        .await;
    let alpaca = Alpaca::with_config(
        AlpacaCredentials {
            key_id: "test-key".into(),
            secret_key: "test-secret".into(),
        },
        AlpacaConfig {
            trading_rest: server.uri(),
            ..AlpacaConfig::default()
        },
    );
    let gave_up = tokio::time::timeout(Duration::from_millis(50), alpaca.search("AAPL")).await;
    assert!(gave_up.is_err());
    assert_eq!(
        alpaca.search("AAPL").await.unwrap()[0].symbol.ticker(),
        "AAPL"
    );
}
