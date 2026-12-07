//! Binance adapter against recorded fixtures served by a local mock server.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use candela_market::binance::{Binance, BinanceConfig};
use candela_market::{Error, HistoryRequest, Provider, RateLimit, RetryPolicy};
use candela_model::{InstrumentKind, Timeframe};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const T0: i64 = 1_764_547_200_000; // 2025-12-01T00:00:00Z
const HOUR: i64 = 3_600_000;

fn fixture(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixtures/binance/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

fn json(name: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(fixture(name), "application/json")
}

async fn setup() -> (MockServer, Binance) {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/exchangeInfo"))
        .respond_with(json("spot_exchange_info.json"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/fapi/v1/exchangeInfo"))
        .respond_with(json("futures_exchange_info.json"))
        .mount(&server)
        .await;
    let binance = Binance::with_config(BinanceConfig {
        spot_rest: server.uri(),
        futures_rest: server.uri(),
        rate_limit: RateLimit {
            burst: 1000.0,
            per_second: 1000.0,
        },
        retry: RetryPolicy {
            max_retries: 2,
            base_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(5),
        },
        ..BinanceConfig::default()
    });
    (server, binance)
}

#[tokio::test]
async fn instruments_and_search() {
    let (_server, binance) = setup().await;
    let spot = binance.instrument("btcusdt").await.unwrap();
    assert_eq!(spot.symbol.to_string(), "BINANCE:BTCUSDT");
    assert_eq!(spot.kind, InstrumentKind::Crypto);
    assert_eq!(spot.tick_size, 0.01);
    assert_eq!(spot.currency, "USDT");
    assert_eq!(spot.base_currency.as_deref(), Some("BTC"));
    assert!(spot.session.is_always());

    let perp = binance.instrument("BTCUSDT.P").await.unwrap();
    assert_eq!(perp.kind, InstrumentKind::Perpetual);
    assert_eq!(perp.tick_size, 0.1);
    assert_eq!(perp.name, "BTC / USDT perpetual");

    let dated = binance.instrument("BTCUSDT_261225").await.unwrap();
    assert_eq!(dated.kind, InstrumentKind::Futures);

    let hits: Vec<String> = binance
        .search("btcusdt")
        .await
        .unwrap()
        .iter()
        .map(|i| i.symbol.ticker().to_owned())
        .collect();
    assert_eq!(hits, ["BTCUSDT", "BTCUSDT.P", "BTCUSDT_261225"]);

    assert!(matches!(
        binance.instrument("NOPE").await,
        Err(Error::NotFound(_))
    ));
}

#[tokio::test]
async fn spot_history_native_hourly() {
    let (server, binance) = setup().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/klines"))
        .and(query_param("symbol", "BTCUSDT"))
        .and(query_param("interval", "1h"))
        .respond_with(json("spot_klines_1h.json"))
        .expect(1)
        .mount(&server)
        .await;
    let bars = binance
        .history(HistoryRequest {
            ticker: "BTCUSDT".into(),
            timeframe: Timeframe::Minutes(60),
            from: T0,
            to: T0 + 5 * HOUR,
        })
        .await
        .unwrap();
    assert_eq!(bars.len(), 5);
    assert_eq!(bars[0].time, T0);
    assert_eq!(bars[0].open, 90_360.01);
    assert_eq!(bars[0].high, 90_417.0);
    assert_eq!(bars[0].low, 86_959.99);
    assert_eq!(bars[0].close, 87_000.0);
    assert_eq!(bars[0].volume, 4_607.455_26);
    assert_eq!(bars[4].time, T0 + 4 * HOUR);
}

#[tokio::test]
async fn futures_history_resampled_to_3h() {
    let (server, binance) = setup().await;
    // 3h is not a Binance interval: built from 1h (2h does not divide 3h).
    Mock::given(method("GET"))
        .and(path("/fapi/v1/klines"))
        .and(query_param("symbol", "BTCUSDT"))
        .and(query_param("interval", "1h"))
        .respond_with(json("futures_klines_1h.json"))
        .expect(1)
        .mount(&server)
        .await;
    let bars = binance
        .history(HistoryRequest {
            ticker: "BTCUSDT.P".into(),
            timeframe: Timeframe::Minutes(180),
            from: T0,
            to: T0 + 6 * HOUR,
        })
        .await
        .unwrap();
    assert_eq!(bars.len(), 2);
    let b = bars[0];
    assert_eq!(
        (b.time, b.open, b.high, b.low, b.close),
        (T0, 90_320.5, 90_396.9, 86_428.7, 86_685.6)
    );
    assert!((b.volume - 70_557.53).abs() < 1e-6);
    let b = bars[1];
    assert_eq!(
        (b.time, b.open, b.high, b.low, b.close),
        (T0 + 3 * HOUR, 86_685.7, 86_791.2, 85_666.0, 85_767.7)
    );
    assert!((b.volume - 20_519.091).abs() < 1e-6);
}

fn synthetic_page(start: i64, n: usize) -> String {
    let rows: Vec<String> = (0..n as i64)
        .map(|i| {
            let t = start + i * 60_000;
            format!(
                r#"[{t},"1.0","2.0","0.5","1.5","3.0",{},"0",1,"0","0","0"]"#,
                t + 59_999
            )
        })
        .collect();
    format!("[{}]", rows.join(","))
}

#[tokio::test]
async fn history_paginates_and_retries_429() {
    let (server, binance) = setup().await;
    let second = T0 + 1000 * 60_000;
    // First request is throttled once, then served.
    Mock::given(method("GET"))
        .and(path("/api/v3/klines"))
        .and(query_param("startTime", T0.to_string()))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "0"))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/klines"))
        .and(query_param("startTime", T0.to_string()))
        .respond_with(
            ResponseTemplate::new(200).set_body_raw(synthetic_page(T0, 1000), "application/json"),
        )
        .with_priority(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/klines"))
        .and(query_param("startTime", (second - 60_000 + 1).to_string()))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw(synthetic_page(second, 200), "application/json"),
        )
        .expect(1)
        .mount(&server)
        .await;
    let bars = binance
        .history(HistoryRequest {
            ticker: "BTCUSDT".into(),
            timeframe: Timeframe::Minutes(1),
            from: T0,
            to: T0 + 1200 * 60_000,
        })
        .await
        .unwrap();
    assert_eq!(bars.len(), 1200);
    assert!(bars.windows(2).all(|w| w[1].time - w[0].time == 60_000));
}

#[tokio::test]
async fn persistent_429_becomes_rate_limited() {
    let (server, binance) = setup().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/klines"))
        .respond_with(ResponseTemplate::new(429))
        .expect(3) // first attempt + 2 retries
        .mount(&server)
        .await;
    let err = binance
        .history(HistoryRequest {
            ticker: "BTCUSDT".into(),
            timeframe: Timeframe::Minutes(1),
            from: T0,
            to: T0 + HOUR,
        })
        .await
        .unwrap_err();
    assert!(matches!(err, Error::RateLimited), "{err}");
}
