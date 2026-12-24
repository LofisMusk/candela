//! Live tests against the real providers. Ignored by default; run with

#![allow(clippy::unwrap_used, clippy::expect_used)]
//!
//! ```sh
//! CANDELA_LIVE_TESTS=1 cargo test -p candela-market --test live -- --ignored
//! ```
//!
//! Alpaca tests also need `ALPACA_KEY_ID` and `ALPACA_SECRET_KEY` (paper keys).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use candela_market::alpaca::{Alpaca, AlpacaCredentials};
use candela_market::binance::{Binance, BinanceConfig};
use candela_market::exchange::ExchangeSymbol;
use candela_market::popular::popular;
use candela_market::yahoo::{Yahoo, YahooConfig};
use candela_market::{HistoryRequest, Provider, StreamEvent, StreamRequest};
use candela_model::Timeframe;
use futures_util::StreamExt;

const DAY: i64 = 86_400_000;

fn enabled() -> bool {
    let on = std::env::var("CANDELA_LIVE_TESTS").is_ok_and(|v| v == "1");
    if !on {
        eprintln!("skipped: set CANDELA_LIVE_TESTS=1");
    }
    on
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

/// Collects events until one of each wanted kind (trade, quote, bar) arrived.
async fn until_kinds(
    provider: &dyn Provider,
    req: StreamRequest,
    want: [bool; 3],
) -> Vec<StreamEvent> {
    let kind = |e: &StreamEvent| match e {
        StreamEvent::Trade { .. } => 0,
        StreamEvent::Quote { .. } => 1,
        StreamEvent::Bar { .. } => 2,
    };
    let mut stream = provider.subscribe(req).await.unwrap();
    let mut seen = [false; 3];
    let mut events = Vec::new();
    tokio::time::timeout(Duration::from_secs(90), async {
        while seen != want {
            let e = stream.next().await.expect("stream ended").unwrap();
            seen[kind(&e)] = true;
            events.push(e);
        }
    })
    .await
    .expect("not every event kind arrived within 90 s");
    events
}

#[tokio::test]
#[ignore = "network"]
async fn binance_live() {
    if !enabled() {
        return;
    }
    let b = Binance::new();
    for ticker in ["BTCUSDT", "BTCUSDT.P"] {
        let bars = b
            .history(HistoryRequest {
                ticker: ticker.into(),
                timeframe: Timeframe::Minutes(180),
                from: now() - 3 * DAY,
                to: now(),
            })
            .await
            .unwrap();
        assert!(bars.len() >= 23, "{ticker}: {}", bars.len());
        let req = StreamRequest {
            tickers: vec![ticker.into()],
            trades: true,
            quotes: true,
            // 7m is not native: exercises the stream resampler.
            bars: Some(Timeframe::Minutes(if ticker.ends_with(".P") {
                7
            } else {
                1
            })),
        };
        let events = until_kinds(&b, req, [true, true, true]).await;
        eprintln!("{ticker}: {} events", events.len());
    }
}

#[tokio::test]
#[ignore = "network"]
async fn yahoo_live() {
    if !enabled() {
        return;
    }
    let y = Yahoo::new();
    let es = y.instrument("ES=F").await.unwrap();
    assert_eq!(es.timezone.name(), "America/Chicago");
    let bars = y
        .history(HistoryRequest {
            ticker: "ES=F".into(),
            timeframe: Timeframe::Minutes(60),
            from: now() - 10 * DAY,
            to: now(),
        })
        .await
        .unwrap();
    assert!(!bars.is_empty());
    assert!(!y.search("apple").await.unwrap().is_empty());
    let req = StreamRequest {
        tickers: vec!["ES=F".into()],
        trades: true,
        quotes: false,
        bars: Some(Timeframe::Minutes(5)),
    };
    let events = until_kinds(&y, req, [true, false, true]).await;
    assert!(events.iter().all(|e| match e {
        StreamEvent::Bar { timeframe, .. } => *timeframe == Timeframe::Minutes(5),
        _ => true,
    }));
}

#[tokio::test]
#[ignore = "network + ALPACA_KEY_ID/ALPACA_SECRET_KEY"]
async fn alpaca_live() {
    if !enabled() {
        return;
    }
    let (Ok(key_id), Ok(secret_key)) = (
        std::env::var("ALPACA_KEY_ID"),
        std::env::var("ALPACA_SECRET_KEY"),
    ) else {
        eprintln!("skipped: ALPACA_KEY_ID / ALPACA_SECRET_KEY not set");
        return;
    };
    let a = Alpaca::new(AlpacaCredentials { key_id, secret_key });
    let aapl = a.instrument("AAPL").await.unwrap();
    assert_eq!(aapl.exchange, "NASDAQ");
    let bars = a
        .history(HistoryRequest {
            ticker: "AAPL".into(),
            timeframe: Timeframe::Minutes(60),
            from: now() - 10 * DAY,
            to: now(),
        })
        .await
        .unwrap();
    assert!(bars.len() > 10);
    assert!(bars.iter().all(|b| aapl.is_open_at(b.time)));
}

/// Every popular symbol opens without a key, and the symbol search finds it
/// under the same kind and exchange (companies move between exchanges).
/// Takes about 80 s: Yahoo's request budget sets the pace.
#[tokio::test]
#[ignore = "network"]
async fn popular_symbols_are_found_by_the_search() {
    if !enabled() {
        return;
    }
    let (binance, yahoo) = (Binance::new(), Yahoo::new());
    let mut wrong = Vec::new();
    for p in popular() {
        let provider: &dyn Provider = if p.symbol.provider() == "BINANCE" {
            &binance
        } else {
            &yahoo
        };
        let market = ExchangeSymbol::parse(&p.symbol).ok();
        let ticker = match &market {
            Some(m) => m.yahoo_ticker().unwrap(),
            None => p.symbol.ticker().to_owned(),
        };
        if let Err(err) = provider.instrument(&ticker).await {
            wrong.push(format!("{}: does not open: {err}", p.symbol));
        }
        // The search finds futures in our own catalog, not at the provider.
        if matches!(market, Some(ExchangeSymbol::Future { .. })) {
            continue;
        }
        // Yahoo wants its own spelling of `BRK.B` and the `^` of an index; the
        // rest is found by what people type.
        let query = if market.is_some() || ticker.starts_with('^') {
            &ticker
        } else {
            p.code
        };
        let hits = provider.search(query).await.unwrap();
        let hit = hits.iter().find(|h| {
            h.symbol == p.symbol || (market.is_some() && ExchangeSymbol::of_instrument(h) == market)
        });
        match hit {
            None => wrong.push(format!("{}: not found by {query}", p.symbol)),
            Some(h) if h.kind != p.kind || (market.is_none() && h.exchange != p.exchange) => {
                wrong.push(format!("{}: is {:?} at {}", p.symbol, h.kind, h.exchange));
            }
            Some(h) => println!("{}: {} | {}", p.symbol, p.name, h.name),
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Prints how long searches on a new Binance adapter take: the first one loads
/// the symbol lists, the second one has them.
#[tokio::test]
#[ignore = "network"]
async fn binance_search_times() {
    if !enabled() {
        return;
    }
    let binance = Binance::new();
    for (n, query) in ["btcusdt", "eth", "btcusdt.p"].into_iter().enumerate() {
        let start = std::time::Instant::now();
        let hits = binance.search(query).await.unwrap();
        println!(
            "search {} ({query}): {} hits in {:?}",
            n + 1,
            hits.len(),
            start.elapsed()
        );
        assert!(!hits.is_empty());
    }
}

/// Prints what callers of an unreachable provider wait: the address belongs to
/// a private network that is not there, so nothing answers.
#[tokio::test]
#[ignore = "network"]
async fn unreachable_provider_times() {
    if !enabled() {
        return;
    }
    let binance = Binance::with_config(BinanceConfig {
        spot_rest: "http://10.255.255.1".into(),
        futures_rest: "http://10.255.255.1:81".into(),
        ..BinanceConfig::default()
    });
    let yahoo = Yahoo::with_config(YahooConfig {
        base: "http://10.255.255.1".into(),
        ..YahooConfig::default()
    });
    for (name, provider) in [
        ("binance", &binance as &dyn Provider),
        ("yahoo", &yahoo as &dyn Provider),
    ] {
        for n in 1..=3 {
            let start = std::time::Instant::now();
            let err = provider
                .history(HistoryRequest {
                    ticker: "BTCUSDT".into(),
                    timeframe: Timeframe::Minutes(60),
                    from: now() - DAY,
                    to: now(),
                })
                .await
                .unwrap_err();
            let took = start.elapsed();
            println!("{name} {n}: {took:?} ({err})");
            assert!(took < Duration::from_secs(10));
        }
    }
}
