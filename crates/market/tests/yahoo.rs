//! Yahoo adapter against recorded fixtures served by a local mock server.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use candela_market::yahoo::{Yahoo, YahooConfig};
use candela_market::{Error, HistoryRequest, Provider, RateLimit, StreamEvent, StreamRequest};
use candela_model::{InstrumentKind, Timeframe};
use futures_util::StreamExt;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const DAY: i64 = 86_400_000;
/// 2025-12-01T00:00 America/Chicago.
const MON_CT: i64 = 1_764_568_800_000;

fn json(name: &str) -> ResponseTemplate {
    let body = std::fs::read_to_string(format!(
        "{}/tests/fixtures/yahoo/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    ResponseTemplate::new(200).set_body_raw(body, "application/json")
}

async fn setup() -> (MockServer, Yahoo) {
    let server = MockServer::start().await;
    let yahoo = Yahoo::with_config(YahooConfig {
        base: server.uri(),
        rate_limit: RateLimit {
            burst: 100.0,
            per_second: 100.0,
        },
        ..YahooConfig::default()
    });
    (server, yahoo)
}

#[tokio::test]
async fn futures_instrument_uses_globex_calendar() {
    let (server, yahoo) = setup().await;
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/ES=F"))
        .respond_with(json("chart_es_1d.json"))
        .mount(&server)
        .await;
    let es = yahoo.instrument("ES=F").await.unwrap();
    assert_eq!(es.symbol.to_string(), "YAHOO:ES=F");
    assert_eq!(es.kind, InstrumentKind::Futures);
    assert_eq!(es.name, "E-Mini S&P 500 Dec 26");
    assert_eq!(es.currency, "USD");
    assert_eq!(es.tick_size, 0.01);
    // Yahoo reports New York; CME Globex runs on Chicago time.
    assert_eq!(es.timezone.name(), "America/Chicago");
    assert_eq!(es.session.to_string(), "1700-1600:23456");
}

#[tokio::test]
async fn daily_bars_restamped_to_trading_date() {
    let (server, yahoo) = setup().await;
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/ES=F"))
        .respond_with(json("chart_es_1d.json"))
        .mount(&server)
        .await;
    let bars = yahoo
        .history(HistoryRequest {
            ticker: "ES=F".into(),
            timeframe: Timeframe::Days(1),
            from: MON_CT,
            to: MON_CT + 5 * DAY,
        })
        .await
        .unwrap();
    let times: Vec<i64> = bars.iter().map(|b| b.time).collect();
    // Yahoo stamps at 00:00 New York (23:00 CT the evening before).
    assert_eq!(times, (0..5).map(|i| MON_CT + i * DAY).collect::<Vec<_>>());
    let b = bars[0];
    assert_eq!(
        (b.open, b.high, b.low, b.close, b.volume),
        (6854.75, 6864.5, 6802.0, 6826.75, 1_472_111.0)
    );
}

#[tokio::test]
async fn weekly_bars_built_from_daily() {
    let (server, yahoo) = setup().await;
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/ES=F"))
        .respond_with(json("chart_es_1d.json"))
        .mount(&server)
        .await;
    let bars = yahoo
        .history(HistoryRequest {
            ticker: "ES=F".into(),
            timeframe: Timeframe::Weeks(1),
            from: MON_CT,
            to: MON_CT + 7 * DAY,
        })
        .await
        .unwrap();
    assert_eq!(bars.len(), 1);
    let b = bars[0];
    assert_eq!(
        (b.time, b.open, b.high, b.low, b.close, b.volume),
        (MON_CT, 6854.75, 6905.0, 6802.0, 6878.25, 6_897_448.0)
    );
}

#[tokio::test]
async fn search_and_not_found() {
    let (server, yahoo) = setup().await;
    Mock::given(method("GET"))
        .and(path("/v1/finance/search"))
        .and(query_param("q", "ES=F"))
        .respond_with(json("search_es.json"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/NOPE"))
        .respond_with(ResponseTemplate::new(404).set_body_string(
            r#"{"chart":{"result":null,"error":{"code":"Not Found","description":"No data found, symbol may be delisted"}}}"#,
        ))
        .mount(&server)
        .await;
    let hits = yahoo.search("ES=F").await.unwrap();
    assert_eq!(hits[0].symbol.to_string(), "YAHOO:ES=F");
    assert_eq!(hits[0].timezone.name(), "America/Chicago");
    assert_eq!(hits[0].exchange, "Chicago Mercantile Exchange");
    assert!(matches!(
        yahoo.instrument("NOPE").await,
        Err(Error::NotFound(_))
    ));
}

#[tokio::test]
async fn metadata_is_asked_for_once() {
    let (server, yahoo) = setup().await;
    // The metadata request; bars name a period, live prices one day.
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/ES=F"))
        .and(query_param("range", "5d"))
        .respond_with(json("chart_es_1d.json"))
        .expect(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/ES=F"))
        .and(query_param("range", "1d"))
        .respond_with(json("chart_es_1d.json"))
        .expect(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v8/finance/chart/ES=F"))
        .respond_with(json("chart_es_1d.json"))
        .expect(2)
        .mount(&server)
        .await;
    for _ in 0..2 {
        let bars = yahoo
            .history(HistoryRequest {
                ticker: "ES=F".into(),
                timeframe: Timeframe::Days(1),
                from: MON_CT,
                to: MON_CT + 5 * DAY,
            })
            .await
            .unwrap();
        assert_eq!(bars.len(), 5);
    }
    let mut stream = yahoo
        .subscribe(StreamRequest {
            tickers: vec!["ES=F".into()],
            trades: true,
            quotes: false,
            bars: None,
        })
        .await
        .unwrap();
    // The price comes from Yahoo, not from the copy.
    assert!(matches!(
        stream.next().await,
        Some(Ok(StreamEvent::Trade { .. }))
    ));
    yahoo.instrument("ES=F").await.unwrap();
}
