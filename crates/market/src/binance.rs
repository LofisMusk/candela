//! Binance: crypto spot and USDⓈ-M futures. Public market data, no key.
//!
//! Tickers: spot pairs as-is (`BTCUSDT`); USDⓈ-M perpetuals with a `.P`
//! suffix (`BTCUSDT.P`); dated USDⓈ-M contracts as Binance names them
//! (`BTCUSDT_261225`).

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use candela_model::{
    Bar, Instrument, InstrumentKind, Quote, Session, Symbol, Tick, Timeframe, TimestampMs, Timezone,
};
use futures_util::StreamExt;
use futures_util::future::{Either, select};
use reqwest::header::HeaderMap;
use serde::Deserialize;
use serde_json::Value;

use crate::catalogue::{Catalogue, List};
use crate::http::{BACKGROUND, Http, INTERACTIVE, Patience, USER_AGENT};
use crate::resample::{aggregate_stream, history_with};
use crate::{
    Capabilities, Error, EventStream, HistoryRequest, Provider, RateLimit, Realtime, Result,
    RetryPolicy, StreamEvent, StreamRequest, search_catalog, ws,
};

/// Provider id and symbol prefix.
pub const ID: &str = "BINANCE";

const PERP_SUFFIX: &str = ".P";
const PAGE: usize = 1000;
const CATALOG_TTL: Duration = Duration::from_secs(3600);
/// How long a search that has one symbol list waits for the other one.
const OTHER_LIST_WAIT: Duration = Duration::from_secs(2);

/// Endpoints and limits. `Default` points at production Binance.
#[derive(Debug, Clone)]
pub struct BinanceConfig {
    /// Spot REST base, e.g. `https://api.binance.com`.
    pub spot_rest: String,
    /// USDⓈ-M futures REST base, e.g. `https://fapi.binance.com`.
    pub futures_rest: String,
    /// Spot WebSocket base (combined streams are at `/stream`).
    pub spot_ws: String,
    /// USDⓈ-M WebSocket base. Trades and klines use `/market`, book tickers
    /// `/public` (the legacy unrouted endpoints were retired in 2026).
    pub futures_ws: String,
    /// Client-side request budget, in Binance request-weight units.
    pub rate_limit: RateLimit,
    /// Backoff on 429/418/5xx.
    pub retry: RetryPolicy,
}

impl Default for BinanceConfig {
    fn default() -> Self {
        Self {
            spot_rest: "https://api.binance.com".into(),
            futures_rest: "https://fapi.binance.com".into(),
            spot_ws: "wss://stream.binance.com:9443".into(),
            futures_ws: "wss://fstream.binance.com".into(),
            // Futures allow 2400 weight/min per IP, spot 6000; stay under the lower.
            rate_limit: RateLimit {
                burst: 200.0,
                per_second: 30.0,
            },
            retry: RetryPolicy::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Market {
    Spot,
    Futures,
}

/// The Binance adapter. Keyless and IP-limited: share one instance.
#[derive(Debug, Clone)]
pub struct Binance {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    config: BinanceConfig,
    http: Http,
    /// Apart, because the two come from different hosts: one can fail alone.
    spot: Catalogue,
    futures: Catalogue,
}

impl Binance {
    /// Creates an adapter for production Binance. Does no I/O.
    pub fn new() -> Self {
        Self::with_config(BinanceConfig::default())
    }

    /// Creates an adapter with custom endpoints or limits (tests, testnet).
    pub fn with_config(config: BinanceConfig) -> Self {
        let http = Http::new(config.rate_limit, config.retry, USER_AGENT);
        Self {
            inner: Arc::new(Inner {
                config,
                http,
                spot: Catalogue::new(CATALOG_TTL),
                futures: Catalogue::new(CATALOG_TTL),
            }),
        }
    }

    /// Starts loading the symbol lists in the background, so that the first
    /// search or chart finds them. Needs a Tokio runtime.
    pub fn warm_up(&self) {
        for market in [Market::Spot, Market::Futures] {
            self.catalogue(market).refresh(|| self.clone().load(market));
        }
    }

    fn catalogue(&self, market: Market) -> &Catalogue {
        match market {
            Market::Spot => &self.inner.spot,
            Market::Futures => &self.inner.futures,
        }
    }

    /// All trading instruments of one market, cached for an hour.
    async fn list(&self, market: Market) -> Result<List> {
        self.catalogue(market)
            .get(|| self.clone().load(market))
            .await
    }

    async fn load(self, market: Market) -> Result<Vec<Instrument>> {
        let cfg = &self.inner.config;
        let (url, weight) = match market {
            Market::Spot => (format!("{}/api/v3/exchangeInfo", cfg.spot_rest), 20.0),
            Market::Futures => (format!("{}/fapi/v1/exchangeInfo", cfg.futures_rest), 1.0),
        };
        let info: ExchangeInfo = self.get(url, &[], weight, BACKGROUND).await?;
        Ok(parse_exchange_info(&info, market))
    }

    /// Both lists. Once one is there, the other gets only a moment more: a
    /// host that does not answer must not hold up what the other one has.
    async fn lists(&self) -> [Result<List>; 2] {
        async fn rest(
            first: &Result<List>,
            other: impl Future<Output = Result<List>>,
        ) -> Result<List> {
            if first.is_err() {
                return other.await;
            }
            tokio::time::timeout(OTHER_LIST_WAIT, other)
                .await
                .unwrap_or_else(|_| {
                    Err(Error::Transport("the symbol list is still loading".into()))
                })
        }
        let spot = std::pin::pin!(self.list(Market::Spot));
        let futures = std::pin::pin!(self.list(Market::Futures));
        match select(spot, futures).await {
            Either::Left((spot, futures)) => {
                let futures = rest(&spot, futures).await;
                [spot, futures]
            }
            Either::Right((futures, spot)) => {
                let spot = rest(&futures, spot).await;
                [spot, futures]
            }
        }
    }

    async fn get<T: serde::de::DeserializeOwned + Send + 'static>(
        &self,
        url: String,
        query: &[(&str, String)],
        weight: f64,
        patience: Patience,
    ) -> Result<T> {
        self.inner
            .http
            .get_json(&url, query, HeaderMap::new(), weight, patience)
            .await
            .map_err(map_error)
    }

    async fn klines(
        &self,
        market: Market,
        symbol: &str,
        tf: Timeframe,
        from: TimestampMs,
        to: TimestampMs,
    ) -> Result<Vec<Bar>> {
        let interval = interval(tf, market)
            .ok_or_else(|| Error::Unsupported(format!("timeframe {tf} on Binance")))?;
        let cfg = &self.inner.config;
        let (url, weight) = match market {
            Market::Spot => (format!("{}/api/v3/klines", cfg.spot_rest), 2.0),
            Market::Futures => (format!("{}/fapi/v1/klines", cfg.futures_rest), 5.0),
        };
        let mut out = Vec::new();
        let mut start = from;
        while start < to {
            let query = [
                ("symbol", symbol.to_owned()),
                ("interval", interval.to_owned()),
                ("startTime", start.to_string()),
                ("endTime", (to - 1).to_string()),
                ("limit", PAGE.to_string()),
            ];
            let rows: Vec<Vec<Value>> = self.get(url.clone(), &query, weight, INTERACTIVE).await?;
            let page = parse_klines(&rows)?;
            let Some(last) = page.last().map(|b| b.time) else {
                break;
            };
            let full = page.len() == PAGE;
            out.extend(page);
            if !full || last < start {
                break;
            }
            start = last + 1;
        }
        Ok(out)
    }

    async fn instruments_for(&self, tickers: &[String]) -> Result<Vec<Instrument>> {
        let mut out = Vec::with_capacity(tickers.len());
        for t in tickers {
            out.push(self.instrument(t).await?);
        }
        Ok(out)
    }

    async fn market_stream(
        &self,
        market: Market,
        tickers: &[String],
        req: &StreamRequest,
        kline: Option<&str>,
    ) -> Result<Vec<EventStream>> {
        let mut market_streams = Vec::new(); // trades + klines
        let mut book_streams = Vec::new();
        for t in tickers {
            let (_, raw) = split_ticker(t);
            let s = raw.to_ascii_lowercase();
            if req.trades {
                market_streams.push(format!("{s}@aggTrade"));
            }
            if let Some(k) = kline {
                market_streams.push(format!("{s}@kline_{k}"));
            }
            if req.quotes {
                book_streams.push(format!("{s}@bookTicker"));
            }
        }
        let cfg = &self.inner.config;
        let urls: Vec<String> = match market {
            Market::Spot => {
                let all: Vec<String> = market_streams.into_iter().chain(book_streams).collect();
                vec![format!("{}/stream?streams={}", cfg.spot_ws, all.join("/"))]
                    .into_iter()
                    .filter(|_| !all.is_empty())
                    .collect()
            }
            Market::Futures => [("market", market_streams), ("public", book_streams)]
                .into_iter()
                .filter(|(_, s)| !s.is_empty())
                .map(|(route, s)| {
                    format!("{}/{route}/stream?streams={}", cfg.futures_ws, s.join("/"))
                })
                .collect(),
        };
        let mut streams = Vec::new();
        for url in urls {
            let socket = ws::connect(&url).await?;
            let events = ws::texts(socket)
                .flat_map(move |msg| {
                    let events = match msg {
                        Ok(text) => parse_stream_message(&text, market, ws::now_ms()),
                        Err(e) => vec![Err(e)],
                    };
                    futures_util::stream::iter(events)
                })
                .boxed();
            streams.push(events);
        }
        Ok(streams)
    }
}

impl Default for Binance {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Provider for Binance {
    fn id(&self) -> &'static str {
        ID
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            native_timeframes: NATIVE.iter().map(|(tf, _)| *tf).collect(),
            needs_key: false,
            realtime: Realtime::Live,
            quotes: true,
            history_limits: Vec::new(),
        }
    }

    async fn search(&self, query: &str) -> Result<Vec<Instrument>> {
        let lists = self.lists().await;
        let found = lists.iter().flatten().flat_map(|list| list.iter());
        let hits = search_catalog(found, query);
        match lists.into_iter().find_map(Result::err) {
            // "Nothing found" would be a guess with only one of the lists.
            Some(err) if hits.is_empty() => Err(err),
            Some(err) => {
                tracing::warn!(error = %err, "Binance search with one of two symbol lists");
                Ok(hits)
            }
            None => Ok(hits),
        }
    }

    async fn instrument(&self, ticker: &str) -> Result<Instrument> {
        let ticker = ticker.to_ascii_uppercase();
        let list = self.list(split_ticker(&ticker).0).await?;
        list.iter()
            .find(|i| i.symbol.ticker().eq_ignore_ascii_case(&ticker))
            .cloned()
            .ok_or(Error::NotFound(ticker))
    }

    async fn history(&self, req: HistoryRequest) -> Result<Vec<Bar>> {
        let instrument = self.instrument(&req.ticker).await?;
        let (market, raw) = split_ticker(instrument.symbol.ticker());
        let natives = natives(market);
        history_with(&req, &natives, &instrument, |tf, from, to| {
            self.klines(market, raw, tf, from, to)
        })
        .await
    }

    async fn subscribe(&self, req: StreamRequest) -> Result<EventStream> {
        let instruments = self.instruments_for(&req.tickers).await?;
        let mut streams = Vec::new();
        let mut aggregate = None;
        for market in [Market::Spot, Market::Futures] {
            let group: Vec<&Instrument> = instruments
                .iter()
                .filter(|i| split_ticker(i.symbol.ticker()).0 == market)
                .collect();
            if group.is_empty() {
                continue;
            }
            // Use the native kline stream, or the best native source + resampler.
            let kline = match req.bars {
                Some(target) => {
                    let natives = natives(market);
                    let source = group
                        .iter()
                        .map(|i| crate::source_timeframe(target, &natives, i, ws::now_ms()))
                        .min_by_key(|s| s.map(Timeframe::nominal_ms))
                        .flatten()
                        .ok_or_else(|| Error::Unsupported(format!("bar stream {target}")))?;
                    if source != target {
                        aggregate = Some(target);
                    }
                    interval(source, market)
                }
                None => None,
            };
            let tickers: Vec<String> = group.iter().map(|i| i.symbol.ticker().to_owned()).collect();
            streams.extend(self.market_stream(market, &tickers, &req, kline).await?);
        }
        let merged = futures_util::stream::select_all(streams).boxed();
        Ok(match aggregate {
            Some(target) => aggregate_stream(merged, target, instruments),
            None => merged,
        })
    }
}

/// Native kline intervals. `1s` exists on spot only.
const NATIVE: &[(Timeframe, &str)] = &[
    (Timeframe::Seconds(1), "1s"),
    (Timeframe::Minutes(1), "1m"),
    (Timeframe::Minutes(3), "3m"),
    (Timeframe::Minutes(5), "5m"),
    (Timeframe::Minutes(15), "15m"),
    (Timeframe::Minutes(30), "30m"),
    (Timeframe::Minutes(60), "1h"),
    (Timeframe::Minutes(120), "2h"),
    (Timeframe::Minutes(240), "4h"),
    (Timeframe::Minutes(360), "6h"),
    (Timeframe::Minutes(480), "8h"),
    (Timeframe::Minutes(720), "12h"),
    (Timeframe::Days(1), "1d"),
    (Timeframe::Weeks(1), "1w"),
    (Timeframe::Months(1), "1M"),
];

fn natives(market: Market) -> Vec<Timeframe> {
    NATIVE
        .iter()
        .filter(|(tf, _)| market == Market::Spot || tf.nominal_ms() >= 60_000)
        .map(|(tf, _)| *tf)
        .collect()
}

fn interval(tf: Timeframe, market: Market) -> Option<&'static str> {
    if market == Market::Futures && tf == Timeframe::Seconds(1) {
        return None;
    }
    NATIVE.iter().find(|(t, _)| *t == tf).map(|(_, s)| *s)
}

/// `BTCUSDT.P` → (Futures, `BTCUSDT`); `BTCUSDT_261225` → (Futures, same);
/// otherwise spot.
fn split_ticker(ticker: &str) -> (Market, &str) {
    if let Some(raw) = ticker.strip_suffix(PERP_SUFFIX) {
        (Market::Futures, raw)
    } else if ticker.contains('_') {
        (Market::Futures, ticker)
    } else {
        (Market::Spot, ticker)
    }
}

fn map_error(e: Error) -> Error {
    match e {
        // -1121 Invalid symbol.
        Error::Http {
            status: 400,
            ref message,
        } if message.contains("-1121") => Error::NotFound(message.clone()),
        other => other,
    }
}

#[derive(Debug, Deserialize)]
struct ExchangeInfo {
    symbols: Vec<SymbolInfo>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SymbolInfo {
    symbol: String,
    status: String,
    base_asset: String,
    quote_asset: String,
    #[serde(default)]
    contract_type: Option<String>,
    #[serde(default)]
    filters: Vec<Value>,
}

fn parse_exchange_info(info: &ExchangeInfo, market: Market) -> Vec<Instrument> {
    info.symbols
        .iter()
        .filter(|s| s.status == "TRADING")
        .filter_map(|s| {
            let tick_size = s
                .filters
                .iter()
                .find(|f| f["filterType"] == "PRICE_FILTER")
                .and_then(|f| f["tickSize"].as_str())
                .and_then(|t| t.parse::<f64>().ok())
                .filter(|t| *t > 0.0)?;
            let contract = s.contract_type.as_deref().unwrap_or("");
            let (ticker, kind, suffix) = match market {
                Market::Spot => (s.symbol.clone(), InstrumentKind::Crypto, String::new()),
                Market::Futures if contract.contains("PERPETUAL") => (
                    format!("{}{PERP_SUFFIX}", s.symbol),
                    InstrumentKind::Perpetual,
                    " perpetual".into(),
                ),
                Market::Futures => {
                    let expiry = s.symbol.rsplit('_').next().unwrap_or_default();
                    (
                        s.symbol.clone(),
                        InstrumentKind::Futures,
                        format!(" futures {expiry}"),
                    )
                }
            };
            Some(Instrument {
                symbol: Symbol::new(ID, &ticker).ok()?,
                name: format!("{} / {}{suffix}", s.base_asset, s.quote_asset),
                kind,
                exchange: ID.into(),
                currency: s.quote_asset.clone(),
                base_currency: Some(s.base_asset.clone()),
                tick_size,
                timezone: Timezone::UTC,
                session: Session::always(),
            })
        })
        .collect()
}

fn num(v: &Value) -> Result<f64> {
    match v {
        Value::String(s) => s.parse().map_err(|_| Error::Parse(format!("number `{s}`"))),
        Value::Number(n) => n.as_f64().ok_or_else(|| Error::Parse(n.to_string())),
        other => Err(Error::Parse(format!("expected number, got {other}"))),
    }
}

fn int(v: &Value) -> Result<i64> {
    v.as_i64()
        .ok_or_else(|| Error::Parse(format!("expected integer, got {v}")))
}

/// Parses `GET klines` rows: `[openTime, open, high, low, close, volume, …]`.
fn parse_klines(rows: &[Vec<Value>]) -> Result<Vec<Bar>> {
    rows.iter()
        .map(|r| {
            if r.len() < 6 {
                return Err(Error::Parse("short kline row".into()));
            }
            Ok(Bar {
                time: int(&r[0])?,
                open: num(&r[1])?,
                high: num(&r[2])?,
                low: num(&r[3])?,
                close: num(&r[4])?,
                volume: num(&r[5])?,
            })
        })
        .collect()
}

/// Parses one combined-stream message (`{"stream": …, "data": …}`).
fn parse_stream_message(text: &str, market: Market, now: TimestampMs) -> Vec<Result<StreamEvent>> {
    let msg: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => return vec![Err(e.into())],
    };
    let (Some(stream), Some(data)) = (msg["stream"].as_str(), msg.get("data")) else {
        // Subscription acks and other control messages.
        return Vec::new();
    };
    let symbol = |raw: &str| {
        let ticker = match market {
            Market::Futures if !raw.contains('_') => format!("{raw}{PERP_SUFFIX}"),
            _ => raw.to_owned(),
        };
        Symbol::new(ID, &ticker).map_err(|e| Error::Parse(e.to_string()))
    };
    let parsed = (|| -> Result<Option<StreamEvent>> {
        let raw = data["s"].as_str().unwrap_or_default();
        if stream.ends_with("@aggTrade") {
            return Ok(Some(StreamEvent::Trade {
                symbol: symbol(raw)?,
                tick: Tick {
                    time: int(&data["T"])?,
                    price: num(&data["p"])?,
                    size: num(&data["q"])?,
                },
            }));
        }
        if stream.ends_with("@bookTicker") {
            // Spot book tickers carry no timestamp.
            let time = data["T"]
                .as_i64()
                .or_else(|| data["E"].as_i64())
                .unwrap_or(now);
            return Ok(Some(StreamEvent::Quote {
                symbol: symbol(raw)?,
                quote: Quote {
                    time,
                    bid: num(&data["b"])?,
                    bid_size: num(&data["B"])?,
                    ask: num(&data["a"])?,
                    ask_size: num(&data["A"])?,
                },
            }));
        }
        if stream.contains("@kline_") {
            let k = &data["k"];
            let interval = k["i"].as_str().unwrap_or_default();
            let timeframe = NATIVE
                .iter()
                .find(|(_, s)| *s == interval)
                .map(|(tf, _)| *tf)
                .ok_or_else(|| Error::Parse(format!("kline interval `{interval}`")))?;
            return Ok(Some(StreamEvent::Bar {
                symbol: symbol(raw)?,
                timeframe,
                bar: Bar {
                    time: int(&k["t"])?,
                    open: num(&k["o"])?,
                    high: num(&k["h"])?,
                    low: num(&k["l"])?,
                    close: num(&k["c"])?,
                    volume: num(&k["v"])?,
                },
                closed: k["x"].as_bool().unwrap_or(false),
            }));
        }
        Ok(None)
    })();
    parsed.transpose().into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticker_markets() {
        assert_eq!(split_ticker("BTCUSDT"), (Market::Spot, "BTCUSDT"));
        assert_eq!(split_ticker("BTCUSDT.P"), (Market::Futures, "BTCUSDT"));
        assert_eq!(
            split_ticker("BTCUSDT_261225"),
            (Market::Futures, "BTCUSDT_261225")
        );
        assert_eq!(interval(Timeframe::Seconds(1), Market::Futures), None);
        assert_eq!(
            interval(Timeframe::Minutes(240), Market::Futures),
            Some("4h")
        );
        assert!(!natives(Market::Futures).contains(&Timeframe::Seconds(1)));
    }

    #[test]
    fn stream_messages() {
        let trade = r#"{"stream":"btcusdt@aggTrade","data":{"e":"aggTrade","E":1764547200100,"s":"BTCUSDT","a":1,"p":"90360.01","q":"0.015","nq":"0.015","f":1,"l":2,"T":1764547200050,"m":true}}"#;
        let ev = parse_stream_message(trade, Market::Futures, 0);
        assert_eq!(
            ev[0].as_ref().unwrap(),
            &StreamEvent::Trade {
                symbol: "BINANCE:BTCUSDT.P".parse().unwrap(),
                tick: Tick {
                    time: 1_764_547_200_050,
                    price: 90_360.01,
                    size: 0.015
                }
            }
        );
        let book = r#"{"stream":"btcusdt@bookTicker","data":{"u":400900217,"s":"BTCUSDT","b":"90360.00","B":"1.5","a":"90360.01","A":"0.25"}}"#;
        let ev = parse_stream_message(book, Market::Spot, 42);
        assert_eq!(
            ev[0].as_ref().unwrap(),
            &StreamEvent::Quote {
                symbol: "BINANCE:BTCUSDT".parse().unwrap(),
                quote: Quote {
                    time: 42,
                    bid: 90_360.0,
                    bid_size: 1.5,
                    ask: 90_360.01,
                    ask_size: 0.25
                }
            }
        );
        let kline = r#"{"stream":"ethusdt@kline_1m","data":{"e":"kline","E":1764547260000,"s":"ETHUSDT","k":{"t":1764547200000,"T":1764547259999,"s":"ETHUSDT","i":"1m","f":1,"L":9,"o":"3000.5","c":"3001.25","h":"3002","l":"2999","v":"12.5","n":9,"x":true,"q":"37500","V":"6","Q":"18000","B":"0"}}}"#;
        let ev = parse_stream_message(kline, Market::Spot, 0);
        let StreamEvent::Bar {
            symbol,
            timeframe,
            bar,
            closed,
        } = ev[0].as_ref().unwrap()
        else {
            panic!("expected bar");
        };
        assert_eq!(symbol.to_string(), "BINANCE:ETHUSDT");
        assert_eq!(*timeframe, Timeframe::Minutes(1));
        assert!(closed);
        assert_eq!(
            *bar,
            Bar {
                time: 1_764_547_200_000,
                open: 3000.5,
                high: 3002.0,
                low: 2999.0,
                close: 3001.25,
                volume: 12.5
            }
        );
        assert!(parse_stream_message(r#"{"result":null,"id":1}"#, Market::Spot, 0).is_empty());
        assert!(parse_stream_message("not json", Market::Spot, 0)[0].is_err());
    }
}
