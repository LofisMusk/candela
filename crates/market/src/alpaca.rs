//! Alpaca: US stocks and ETFs on the free plan (IEX feed). Needs a key.
//!
//! History comes from the market data API (`feed=iex`, split-adjusted);
//! instrument metadata from the trading API's asset list, which lives on the
//! paper or the live host depending on which account the key belongs to.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use candela_model::{
    Bar, Instrument, InstrumentKind, Quote, Session, Symbol, Tick, Timeframe, TimestampMs, Timezone,
};
use chrono::{DateTime, SecondsFormat};
use futures_util::{SinkExt, StreamExt};
use reqwest::header::{HeaderMap, HeaderValue};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use crate::catalogue::{Catalogue, List};
use crate::http::{BACKGROUND, Http, INTERACTIVE, Patience, USER_AGENT};
use crate::resample::{aggregate_stream, history_with};
use crate::{
    Capabilities, Error, EventStream, HistoryRequest, Provider, RateLimit, Realtime, Result,
    RetryPolicy, StreamEvent, StreamRequest, search_catalog, ws,
};

/// Provider id and symbol prefix.
pub const ID: &str = "ALPACA";

const PAGE_LIMIT: u32 = 10_000;
const CATALOG_TTL: Duration = Duration::from_secs(24 * 3600);
const EXCHANGE_TZ: &str = "America/New_York";
const REGULAR_SESSION: &str = "0930-1600:23456";

/// A user's Alpaca API key pair. `Debug` never prints the values.
#[derive(Clone)]
pub struct AlpacaCredentials {
    /// `APCA-API-KEY-ID`.
    pub key_id: String,
    /// `APCA-API-SECRET-KEY`.
    pub secret_key: String,
}

impl fmt::Debug for AlpacaCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AlpacaCredentials { .. }")
    }
}

/// Endpoints and limits. `Default` = production data API, paper trading
/// API, IEX feed.
#[derive(Debug, Clone)]
pub struct AlpacaConfig {
    /// Market data REST base.
    pub data_rest: String,
    /// Trading REST base (asset metadata): `https://paper-api.alpaca.markets`
    /// for paper keys, `https://api.alpaca.markets` for live keys.
    pub trading_rest: String,
    /// Real-time stock stream URL (the feed is part of the path).
    pub stream_url: String,
    /// Data feed for history: `iex` on the free plan.
    pub feed: String,
    /// Client-side request budget (Alpaca allows 200 requests/min).
    pub rate_limit: RateLimit,
    /// Backoff on 429/5xx.
    pub retry: RetryPolicy,
}

impl Default for AlpacaConfig {
    fn default() -> Self {
        Self {
            data_rest: "https://data.alpaca.markets".into(),
            trading_rest: "https://paper-api.alpaca.markets".into(),
            stream_url: "wss://stream.data.alpaca.markets/v2/iex".into(),
            feed: "iex".into(),
            rate_limit: RateLimit {
                burst: 10.0,
                per_second: 3.0,
            },
            retry: RetryPolicy::default(),
        }
    }
}

impl AlpacaConfig {
    /// Default endpoints with the live (not paper) trading API host.
    pub fn live() -> Self {
        Self {
            trading_rest: "https://api.alpaca.markets".into(),
            ..Self::default()
        }
    }
}

/// The Alpaca adapter, one instance per user key pair.
#[derive(Debug, Clone)]
pub struct Alpaca {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    config: AlpacaConfig,
    credentials: AlpacaCredentials,
    http: Http,
    catalogue: Catalogue,
}

impl Alpaca {
    /// Creates an adapter for production Alpaca with the default config.
    pub fn new(credentials: AlpacaCredentials) -> Self {
        Self::with_config(credentials, AlpacaConfig::default())
    }

    /// Creates an adapter with custom endpoints or limits.
    pub fn with_config(credentials: AlpacaCredentials, config: AlpacaConfig) -> Self {
        let http = Http::new(config.rate_limit, config.retry, USER_AGENT);
        Self {
            inner: Arc::new(Inner {
                config,
                credentials,
                http,
                catalogue: Catalogue::new(CATALOG_TTL),
            }),
        }
    }

    fn headers(&self) -> Result<HeaderMap> {
        let c = &self.inner.credentials;
        let value = |s: &str| HeaderValue::from_str(s).map_err(|_| Error::Unauthorized);
        let mut h = HeaderMap::new();
        let mut key = value(&c.key_id)?;
        key.set_sensitive(true);
        let mut secret = value(&c.secret_key)?;
        secret.set_sensitive(true);
        h.insert("APCA-API-KEY-ID", key);
        h.insert("APCA-API-SECRET-KEY", secret);
        Ok(h)
    }

    async fn get<T: serde::de::DeserializeOwned + Send + 'static>(
        &self,
        url: &str,
        query: &[(&str, String)],
        patience: Patience,
    ) -> Result<T> {
        self.inner
            .http
            .get_json(url, query, self.headers()?, 1.0, patience)
            .await
    }

    /// All active US stocks and ETFs, cached for a day.
    async fn list(&self) -> Result<List> {
        self.inner.catalogue.get(|| self.clone().load()).await
    }

    async fn load(self) -> Result<Vec<Instrument>> {
        let url = format!("{}/v2/assets", self.inner.config.trading_rest);
        let query = [
            ("status", "active".to_owned()),
            ("asset_class", "us_equity".to_owned()),
        ];
        let assets: Vec<Asset> = self.get(&url, &query, BACKGROUND).await?;
        Ok(assets.iter().filter_map(Asset::to_instrument).collect())
    }

    async fn bars(
        &self,
        ticker: &str,
        tf: Timeframe,
        from: TimestampMs,
        to: TimestampMs,
    ) -> Result<Vec<Bar>> {
        let timeframe = timeframe_param(tf)
            .ok_or_else(|| Error::Unsupported(format!("timeframe {tf} on Alpaca")))?;
        let cfg = &self.inner.config;
        let url = format!("{}/v2/stocks/bars", cfg.data_rest);
        let mut out = Vec::new();
        let mut page_token: Option<String> = None;
        loop {
            let mut query = vec![
                ("symbols", ticker.to_owned()),
                ("timeframe", timeframe.clone()),
                ("start", rfc3339(from)),
                ("end", rfc3339(to - 1)),
                ("limit", PAGE_LIMIT.to_string()),
                ("feed", cfg.feed.clone()),
                ("adjustment", "split".to_owned()),
                ("sort", "asc".to_owned()),
            ];
            if let Some(t) = page_token.take() {
                query.push(("page_token", t));
            }
            let page: BarsPage = self.get(&url, &query, INTERACTIVE).await?;
            if let Some(bars) = page.bars.and_then(|mut m| m.remove(ticker)) {
                for b in bars {
                    out.push(b.to_bar()?);
                }
            }
            match page.next_page_token {
                Some(t) if !t.is_empty() => page_token = Some(t),
                _ => break,
            }
        }
        Ok(out)
    }

    /// Reads control messages until `success: <expected>`.
    async fn expect_success(socket: &mut ws::Ws, expected: &str) -> Result<()> {
        while let Some(msg) = socket.next().await {
            let Message::Text(text) = msg? else { continue };
            let items: Vec<Value> = serde_json::from_str(text.as_str())?;
            for item in items {
                match item["T"].as_str() {
                    Some("success") if item["msg"] == expected => return Ok(()),
                    Some("error") => return Err(stream_error(&item)),
                    _ => {}
                }
            }
        }
        Err(Error::Stream(format!(
            "connection closed before `{expected}`"
        )))
    }
}

#[async_trait]
impl Provider for Alpaca {
    fn id(&self) -> &'static str {
        ID
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            native_timeframes: NATIVE.to_vec(),
            needs_key: true,
            realtime: Realtime::Live,
            quotes: true,
            history_limits: Vec::new(),
        }
    }

    async fn search(&self, query: &str) -> Result<Vec<Instrument>> {
        let list = self.list().await?;
        Ok(search_catalog(list.iter(), query))
    }

    async fn instrument(&self, ticker: &str) -> Result<Instrument> {
        let ticker = ticker.trim().to_ascii_uppercase();
        if ticker.is_empty()
            || !ticker
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.')
        {
            return Err(Error::NotFound(ticker));
        }
        let url = format!("{}/v2/assets/{ticker}", self.inner.config.trading_rest);
        let asset: Asset = match self.get(&url, &[], INTERACTIVE).await {
            Err(Error::Http {
                status: 404 | 422, ..
            }) => return Err(Error::NotFound(ticker)),
            other => other?,
        };
        asset.to_instrument().ok_or(Error::NotFound(ticker))
    }

    async fn history(&self, req: HistoryRequest) -> Result<Vec<Bar>> {
        let instrument = self.instrument(&req.ticker).await?;
        let ticker = instrument.symbol.ticker().to_owned();
        history_with(&req, NATIVE, &instrument, |tf, from, to| {
            self.bars(&ticker, tf, from, to)
        })
        .await
    }

    async fn subscribe(&self, req: StreamRequest) -> Result<EventStream> {
        let mut instruments = Vec::with_capacity(req.tickers.len());
        for t in &req.tickers {
            instruments.push(self.instrument(t).await?);
        }
        let tickers: Vec<&str> = instruments.iter().map(|i| i.symbol.ticker()).collect();
        // Only one-minute bars are streamed; anything else is built from them.
        let minute = Timeframe::Minutes(1);
        if let Some(target) = req.bars
            && instruments
                .iter()
                .any(|i| crate::source_timeframe(target, &[minute], i, ws::now_ms()).is_none())
        {
            return Err(Error::Unsupported(format!("bar stream {target} on Alpaca")));
        }
        let pick = |on: bool| if on { tickers.clone() } else { Vec::new() };
        let subscribe = json!({
            "action": "subscribe",
            "trades": pick(req.trades),
            "quotes": pick(req.quotes),
            "bars": pick(req.bars.is_some()),
            "updatedBars": pick(req.bars.is_some()),
        });
        let auth = json!({
            "action": "auth",
            "key": self.inner.credentials.key_id,
            "secret": self.inner.credentials.secret_key,
        });

        let mut socket = ws::connect(&self.inner.config.stream_url).await?;
        ws::in_time(async {
            Self::expect_success(&mut socket, "connected").await?;
            socket.send(Message::text(auth.to_string())).await?;
            Self::expect_success(&mut socket, "authenticated").await?;
            Ok(socket.send(Message::text(subscribe.to_string())).await?)
        })
        .await?;

        let events = ws::texts(socket)
            .flat_map(|msg| {
                futures_util::stream::iter(match msg {
                    Ok(text) => parse_stream_message(&text),
                    Err(e) => vec![Err(e)],
                })
            })
            .boxed();
        Ok(match req.bars {
            Some(target) if target != minute => aggregate_stream(events, target, instruments),
            _ => events,
        })
    }
}

/// Native timeframes requested from the bars endpoint. Hour bars exist but
/// are clock-aligned, so they only serve 24h-compatible grids; week and
/// month bars are built from days to keep our own stamping.
const NATIVE: &[Timeframe] = &[
    Timeframe::Minutes(1),
    Timeframe::Minutes(2),
    Timeframe::Minutes(3),
    Timeframe::Minutes(5),
    Timeframe::Minutes(10),
    Timeframe::Minutes(15),
    Timeframe::Minutes(30),
    Timeframe::Minutes(60),
    Timeframe::Minutes(120),
    Timeframe::Minutes(240),
    Timeframe::Days(1),
];

fn timeframe_param(tf: Timeframe) -> Option<String> {
    match tf {
        Timeframe::Minutes(n) if n < 60 => Some(format!("{n}Min")),
        Timeframe::Minutes(n) if n % 60 == 0 && n / 60 < 24 => Some(format!("{}Hour", n / 60)),
        Timeframe::Days(1) => Some("1Day".into()),
        _ => None,
    }
}

fn rfc3339(t: TimestampMs) -> String {
    DateTime::from_timestamp_millis(t)
        .unwrap_or_default()
        .to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn parse_time(v: &Value) -> Result<TimestampMs> {
    let s = v
        .as_str()
        .ok_or_else(|| Error::Parse(format!("expected time, got {v}")))?;
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.timestamp_millis())
        .map_err(|_| Error::Parse(format!("time `{s}`")))
}

fn stream_error(item: &Value) -> Error {
    let code = item["code"].as_i64().unwrap_or_default();
    let msg = item["msg"].as_str().unwrap_or_default();
    match code {
        401 | 402 | 409 => Error::Unauthorized,
        406 => Error::Stream(format!(
            "{msg}: the free plan allows one stream connection per key"
        )),
        _ => Error::Stream(format!("{code} {msg}")),
    }
}

#[derive(Debug, Deserialize)]
struct Asset {
    symbol: String,
    name: String,
    exchange: String,
    status: String,
    #[serde(default)]
    class: String,
}

impl Asset {
    fn to_instrument(&self) -> Option<Instrument> {
        if self.status != "active" || self.class != "us_equity" {
            return None;
        }
        let name = self.name.to_ascii_lowercase();
        // The asset list has no fund flag; names are the best signal we have.
        let kind = if name.contains(" etf") || name.contains(" etn") || name.contains(" fund") {
            InstrumentKind::Fund
        } else {
            InstrumentKind::Stock
        };
        Some(Instrument {
            symbol: Symbol::new(ID, &self.symbol).ok()?,
            name: self.name.clone(),
            kind,
            exchange: self.exchange.clone(),
            currency: "USD".into(),
            base_currency: None,
            tick_size: 0.01,
            timezone: EXCHANGE_TZ.parse::<Timezone>().ok()?,
            session: REGULAR_SESSION.parse::<Session>().ok()?,
        })
    }
}

#[derive(Debug, Deserialize)]
struct BarsPage {
    #[serde(default)]
    bars: Option<std::collections::HashMap<String, Vec<RawBar>>>,
    #[serde(default)]
    next_page_token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawBar {
    t: Value,
    o: f64,
    h: f64,
    l: f64,
    c: f64,
    v: f64,
}

impl RawBar {
    fn to_bar(&self) -> Result<Bar> {
        Ok(Bar {
            time: parse_time(&self.t)?,
            open: self.o,
            high: self.h,
            low: self.l,
            close: self.c,
            volume: self.v,
        })
    }
}

fn f(v: &Value, field: &str) -> Result<f64> {
    v[field]
        .as_f64()
        .ok_or_else(|| Error::Parse(format!("field `{field}`")))
}

/// Parses one stream frame (a JSON array of messages).
fn parse_stream_message(text: &str) -> Vec<Result<StreamEvent>> {
    let items: Vec<Value> = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => return vec![Err(e.into())],
    };
    items
        .iter()
        .filter_map(|m| {
            let kind = m["T"].as_str()?;
            let parsed = (|| -> Result<Option<StreamEvent>> {
                let symbol = || {
                    Symbol::new(ID, m["S"].as_str().unwrap_or_default())
                        .map_err(|e| Error::Parse(e.to_string()))
                };
                Ok(Some(match kind {
                    "t" => StreamEvent::Trade {
                        symbol: symbol()?,
                        tick: Tick {
                            time: parse_time(&m["t"])?,
                            price: f(m, "p")?,
                            size: f(m, "s")?,
                        },
                    },
                    "q" => StreamEvent::Quote {
                        symbol: symbol()?,
                        quote: Quote {
                            time: parse_time(&m["t"])?,
                            bid: f(m, "bp")?,
                            bid_size: f(m, "bs")?,
                            ask: f(m, "ap")?,
                            ask_size: f(m, "as")?,
                        },
                    },
                    // Minute bars arrive after the minute ends; "u" corrects one
                    // after late trades.
                    "b" | "u" => StreamEvent::Bar {
                        symbol: symbol()?,
                        timeframe: Timeframe::Minutes(1),
                        bar: Bar {
                            time: parse_time(&m["t"])?,
                            open: f(m, "o")?,
                            high: f(m, "h")?,
                            low: f(m, "l")?,
                            close: f(m, "c")?,
                            volume: f(m, "v")?,
                        },
                        closed: true,
                    },
                    "error" => return Err(stream_error(m)),
                    _ => return Ok(None),
                }))
            })();
            parsed.transpose()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeframe_params() {
        assert_eq!(
            timeframe_param(Timeframe::Minutes(15)).as_deref(),
            Some("15Min")
        );
        assert_eq!(
            timeframe_param(Timeframe::Minutes(120)).as_deref(),
            Some("2Hour")
        );
        assert_eq!(timeframe_param(Timeframe::Days(1)).as_deref(), Some("1Day"));
        assert_eq!(timeframe_param(Timeframe::Weeks(1)), None);
        assert_eq!(rfc3339(1_764_599_400_000), "2025-12-01T14:30:00.000Z");
    }

    #[test]
    fn credentials_debug_is_redacted() {
        let c = AlpacaCredentials {
            key_id: "PKSECRETID".into(),
            secret_key: "topsecret".into(),
        };
        let s = format!("{c:?}");
        assert!(!s.contains("PKSECRETID") && !s.contains("topsecret"));
    }

    #[test]
    fn stream_fixture() {
        let text = include_str!("../tests/fixtures/alpaca/stream_messages.json");
        let ev: Vec<StreamEvent> = parse_stream_message(text)
            .into_iter()
            .map(Result::unwrap)
            .collect();
        let aapl: Symbol = "ALPACA:AAPL".parse().unwrap();
        assert_eq!(
            ev,
            vec![
                StreamEvent::Trade {
                    symbol: aapl.clone(),
                    tick: Tick {
                        time: 1_764_599_401_123,
                        price: 279.95,
                        size: 100.0
                    },
                },
                StreamEvent::Quote {
                    symbol: aapl.clone(),
                    quote: Quote {
                        time: 1_764_599_401_200,
                        bid: 279.9,
                        bid_size: 2.0,
                        ask: 279.96,
                        ask_size: 3.0
                    },
                },
                StreamEvent::Bar {
                    symbol: aapl,
                    timeframe: Timeframe::Minutes(1),
                    bar: Bar {
                        time: 1_764_599_400_000,
                        open: 278.66,
                        high: 278.9,
                        low: 278.6,
                        close: 278.8,
                        volume: 4210.0
                    },
                    closed: true,
                },
            ]
        );
    }

    #[test]
    fn stream_errors() {
        let ev =
            parse_stream_message(r#"[{"T":"error","code":406,"msg":"connection limit exceeded"}]"#);
        assert!(matches!(&ev[0], Err(Error::Stream(m)) if m.contains("one stream")));
        let ev = parse_stream_message(r#"[{"T":"error","code":402,"msg":"auth failed"}]"#);
        assert!(matches!(ev[0], Err(Error::Unauthorized)));
    }
}
