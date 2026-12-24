//! Yahoo Finance (unofficial, best-effort): stocks worldwide, indices,
//! futures, FX. No key. Delayed data; the API may change or throttle at any
//! time, so errors are mapped conservatively and nothing else depends on it.
//!
//! Tickers are Yahoo's own: `AAPL`, `^GSPC`, `ES=F`, `EURUSD=X`, `BTC-USD`.
//! Real-time is emulated by polling the chart endpoint.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use candela_model::{
    Bar, Instrument, InstrumentKind, Session, Symbol, Tick, Timeframe, TimestampMs, Timezone,
};
use futures_util::StreamExt;
use reqwest::header::HeaderMap;
use serde::Deserialize;

use crate::http::{BACKGROUND, Http, INTERACTIVE, Patience};
use crate::resample::history_with;
use crate::ws::now_ms;
use crate::{
    Capabilities, Error, EventStream, HistoryLimit, HistoryRequest, Provider, RateLimit, Realtime,
    Result, RetryPolicy, StreamEvent, StreamRequest,
};

/// Provider id and symbol prefix.
pub const ID: &str = "YAHOO";

const DAY_MS: i64 = 86_400_000;
const SEARCH_COUNT: u32 = 20;
/// How long an instrument's metadata is kept.
const METADATA_AGE_MS: i64 = 3_600_000;
/// The same when its session is the one Yahoo reports for the current day,
/// which can be a shortened one.
const DAY_SESSION_AGE_MS: i64 = 600_000;
/// Instruments kept.
const METADATA_ENTRIES: usize = 2000;

/// Endpoints and limits. `Default` = production Yahoo.
#[derive(Debug, Clone)]
pub struct YahooConfig {
    /// API base, e.g. `https://query1.finance.yahoo.com`.
    pub base: String,
    /// Yahoo rejects requests without a browser-like `User-Agent`.
    pub user_agent: String,
    /// How often `subscribe` polls each ticker.
    pub poll_interval: Duration,
    /// Client-side request budget (Yahoo publishes none; stay gentle).
    pub rate_limit: RateLimit,
    /// Backoff on 429/5xx.
    pub retry: RetryPolicy,
}

impl Default for YahooConfig {
    fn default() -> Self {
        Self {
            base: "https://query1.finance.yahoo.com".into(),
            user_agent: concat!(
                "Mozilla/5.0 (compatible; candela/",
                env!("CARGO_PKG_VERSION"),
                ")"
            )
            .into(),
            poll_interval: Duration::from_secs(15),
            rate_limit: RateLimit {
                burst: 5.0,
                per_second: 2.0,
            },
            retry: RetryPolicy::default(),
        }
    }
}

/// The Yahoo adapter. Keyless: share one instance.
#[derive(Debug, Clone)]
pub struct Yahoo {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    config: YahooConfig,
    http: Http,
    metadata: Metadata,
}

/// Instruments by the ticker they were asked for. Names, currencies, time
/// zones and sessions only: prices never come from here.
#[derive(Debug, Default)]
struct Metadata(Mutex<HashMap<String, Known>>);

#[derive(Debug)]
struct Known {
    instrument: Instrument,
    /// UTC ms by the wall clock, which goes on while the machine sleeps.
    stored: TimestampMs,
    expires: TimestampMs,
}

impl Metadata {
    fn get(&self, ticker: &str, now: TimestampMs) -> Option<Instrument> {
        let entries = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        entries
            .get(ticker)
            .filter(|k| (k.stored..k.expires).contains(&now))
            .map(|k| k.instrument.clone())
    }

    fn put(&self, ticker: &str, instrument: Instrument, expires: TimestampMs, now: TimestampMs) {
        let mut entries = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if entries.len() >= METADATA_ENTRIES && !entries.contains_key(ticker) {
            entries.retain(|_, k| (k.stored..k.expires).contains(&now));
            if entries.len() >= METADATA_ENTRIES
                && let Some(oldest) = entries
                    .iter()
                    .min_by_key(|(_, k)| k.stored)
                    .map(|(t, _)| t.clone())
            {
                entries.remove(&oldest);
            }
        }
        entries.insert(
            ticker.to_owned(),
            Known {
                instrument,
                stored: now,
                expires,
            },
        );
    }
}

impl Yahoo {
    /// Creates an adapter for production Yahoo.
    pub fn new() -> Self {
        Self::with_config(YahooConfig::default())
    }

    /// Creates an adapter with custom endpoints or limits.
    pub fn with_config(config: YahooConfig) -> Self {
        let http = Http::new(config.rate_limit, config.retry, &config.user_agent);
        Self {
            inner: Arc::new(Inner {
                config,
                http,
                metadata: Metadata::default(),
            }),
        }
    }

    async fn chart(
        &self,
        ticker: &str,
        query: &[(&str, String)],
        patience: Patience,
    ) -> Result<ChartResult> {
        let url = format!(
            "{}/v8/finance/chart/{}",
            self.inner.config.base,
            encode(ticker)
        );
        let envelope: ChartEnvelope = self
            .inner
            .http
            .get_json(&url, query, HeaderMap::new(), 1.0, patience)
            .await
            .map_err(|e| match e {
                Error::Http { status: 404, .. } => Error::NotFound(ticker.to_owned()),
                Error::Http {
                    status: 400 | 422,
                    message,
                } => Error::Unsupported(message),
                other => other,
            })?;
        if let Some(err) = envelope.chart.error {
            return Err(if err.code.eq_ignore_ascii_case("not found") {
                Error::NotFound(ticker.to_owned())
            } else {
                Error::Unsupported(format!("{}: {}", err.code, err.description))
            });
        }
        envelope
            .chart
            .result
            .and_then(|mut r| r.pop())
            .ok_or_else(|| Error::NotFound(ticker.to_owned()))
    }

    /// Metadata, from memory if it was asked for lately.
    async fn metadata(&self, ticker: &str, patience: Patience) -> Result<Instrument> {
        if let Some(known) = self.inner.metadata.get(ticker, now_ms()) {
            return Ok(known);
        }
        let query = [("interval", "1d".to_owned()), ("range", "5d".to_owned())];
        let meta = self.chart(ticker, &query, patience).await?.meta;
        let instrument = meta
            .to_instrument()
            .ok_or_else(|| Error::NotFound(ticker.to_owned()))?;
        let now = now_ms();
        self.inner.metadata.put(
            ticker,
            instrument.clone(),
            meta.expires(&instrument, now),
            now,
        );
        Ok(instrument)
    }

    async fn history_within(&self, req: HistoryRequest, patience: Patience) -> Result<Vec<Bar>> {
        let instrument = self.metadata(&req.ticker, patience).await?;
        let natives: Vec<Timeframe> = NATIVE.iter().map(|(tf, ..)| *tf).collect();
        let ticker = instrument.symbol.ticker().to_owned();
        history_with(&req, &natives, &instrument, |tf, from, to| {
            self.bars(&ticker, tf, from, to, patience)
        })
        .await
    }

    async fn bars(
        &self,
        ticker: &str,
        tf: Timeframe,
        from: TimestampMs,
        to: TimestampMs,
        patience: Patience,
    ) -> Result<Vec<Bar>> {
        let (interval, max_age_days, chunk_days) =
            interval(tf).ok_or_else(|| Error::Unsupported(format!("timeframe {tf} on Yahoo")))?;
        // Yahoo rejects intraday windows older than its limit; return what exists.
        let from = match max_age_days {
            Some(days) => from.max(now_ms() - (i64::from(days) - 1) * DAY_MS),
            None => from,
        };
        let chunk = chunk_days.map_or(i64::MAX, |d| i64::from(d) * DAY_MS);
        let mut out = Vec::new();
        let mut start = from;
        while start < to {
            let end = to.min(start.saturating_add(chunk));
            let query = [
                ("interval", interval.to_owned()),
                ("period1", start.div_euclid(1000).to_string()),
                ("period2", end.div_euclid(1000).to_string()),
                ("includePrePost", "false".to_owned()),
            ];
            out.extend(self.chart(ticker, &query, patience).await?.bars());
            start = end;
        }
        out.retain(|b| b.time >= from && b.time < to);
        Ok(out)
    }

    async fn poll(
        &self,
        ticker: &str,
        req: &StreamRequest,
        last_trade: &mut HashMap<String, i64>,
    ) -> Vec<Result<StreamEvent>> {
        let mut events = Vec::new();
        let symbol = match Symbol::new(ID, ticker) {
            Ok(s) => s,
            Err(e) => return vec![Err(Error::Parse(e.to_string()))],
        };
        if req.trades {
            let query = [("interval", "1d".to_owned()), ("range", "1d".to_owned())];
            match self.chart(ticker, &query, BACKGROUND).await {
                Ok(chart) => {
                    if let (Some(price), Some(time)) = (
                        chart.meta.regular_market_price,
                        chart.meta.regular_market_time,
                    ) {
                        let time = time * 1000;
                        if last_trade.insert(ticker.to_owned(), time) != Some(time) {
                            events.push(Ok(StreamEvent::Trade {
                                symbol: symbol.clone(),
                                tick: Tick {
                                    time,
                                    price,
                                    size: 0.0,
                                },
                            }));
                        }
                    }
                }
                Err(e) => events.push(Err(e)),
            }
        }
        if let Some(timeframe) = req.bars {
            let now = now_ms();
            let span = timeframe.nominal_ms().max(DAY_MS) * 3;
            let history = HistoryRequest {
                ticker: ticker.to_owned(),
                timeframe,
                from: now - span,
                to: now + timeframe.nominal_ms(),
            };
            match self.history_within(history, BACKGROUND).await {
                Ok(bars) => {
                    let n = bars.len();
                    for (i, bar) in bars.into_iter().enumerate().skip(n.saturating_sub(2)) {
                        events.push(Ok(StreamEvent::Bar {
                            symbol: symbol.clone(),
                            timeframe,
                            bar,
                            closed: i + 1 < n,
                        }));
                    }
                }
                Err(e) => events.push(Err(e)),
            }
        }
        events
    }
}

impl Default for Yahoo {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Provider for Yahoo {
    fn id(&self) -> &'static str {
        ID
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            native_timeframes: NATIVE.iter().map(|(tf, ..)| *tf).collect(),
            needs_key: false,
            realtime: Realtime::Delayed { minutes: 15 },
            quotes: false,
            history_limits: vec![
                HistoryLimit {
                    up_to: Timeframe::Minutes(1),
                    max_age_days: 30,
                },
                HistoryLimit {
                    up_to: Timeframe::Minutes(30),
                    max_age_days: 60,
                },
                HistoryLimit {
                    up_to: Timeframe::Minutes(60),
                    max_age_days: 730,
                },
                HistoryLimit {
                    up_to: Timeframe::Minutes(90),
                    max_age_days: 60,
                },
            ],
        }
    }

    async fn search(&self, query: &str) -> Result<Vec<Instrument>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let url = format!("{}/v1/finance/search", self.inner.config.base);
        let params = [
            ("q", q.to_owned()),
            ("quotesCount", SEARCH_COUNT.to_string()),
            ("newsCount", "0".to_owned()),
        ];
        let resp: SearchResponse = self
            .inner
            .http
            .get_json(&url, &params, HeaderMap::new(), 1.0, INTERACTIVE)
            .await?;
        Ok(resp
            .quotes
            .iter()
            .filter_map(SearchQuote::to_instrument)
            .collect())
    }

    async fn instrument(&self, ticker: &str) -> Result<Instrument> {
        self.metadata(ticker, INTERACTIVE).await
    }

    async fn history(&self, req: HistoryRequest) -> Result<Vec<Bar>> {
        self.history_within(req, INTERACTIVE).await
    }

    async fn subscribe(&self, req: StreamRequest) -> Result<EventStream> {
        // Validate tickers up front so typos fail the subscription.
        for t in &req.tickers {
            self.instrument(t).await?;
        }
        let this = self.clone();
        let interval = self.inner.config.poll_interval;
        let state = (this, req, HashMap::new(), true);
        let stream =
            futures_util::stream::unfold(state, move |(this, req, mut last, first)| async move {
                if !first {
                    tokio::time::sleep(interval).await;
                }
                let mut events = Vec::new();
                for t in &req.tickers {
                    events.extend(this.poll(t, &req, &mut last).await);
                }
                Some((futures_util::stream::iter(events), (this, req, last, false)))
            })
            .flatten()
            .boxed();
        Ok(stream)
    }
}

/// Native intervals: (timeframe, Yahoo interval, max age in days, chunk days).
const NATIVE: &[(Timeframe, &str, Option<u32>, Option<u32>)] = &[
    (Timeframe::Minutes(1), "1m", Some(30), Some(7)),
    (Timeframe::Minutes(2), "2m", Some(60), None),
    (Timeframe::Minutes(5), "5m", Some(60), None),
    (Timeframe::Minutes(15), "15m", Some(60), None),
    (Timeframe::Minutes(30), "30m", Some(60), None),
    (Timeframe::Minutes(60), "60m", Some(730), None),
    (Timeframe::Minutes(90), "90m", Some(60), None),
    (Timeframe::Days(1), "1d", None, None),
];

fn interval(tf: Timeframe) -> Option<(&'static str, Option<u32>, Option<u32>)> {
    NATIVE
        .iter()
        .find(|(t, ..)| *t == tf)
        .map(|(_, s, age, chunk)| (*s, *age, *chunk))
}

/// Percent-encodes a ticker for use as a path segment (`^`, `/` …).
fn encode(ticker: &str) -> String {
    ticker
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'=' => {
                (b as char).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect()
}

/// CME Group exchange codes as Yahoo reports them.
const CME_GROUP: &[&str] = &["CME", "CBT", "NYM", "CMX"];
/// US equity venues as Yahoo reports them.
const US_EQUITY: &[&str] = &[
    "NMS", "NGM", "NCM", "NYQ", "ASE", "PCX", "BTS", "NIM", "PNK", "OQB", "OQX",
];

fn kind_of(quote_type: &str) -> InstrumentKind {
    match quote_type {
        "EQUITY" => InstrumentKind::Stock,
        "ETF" | "MUTUALFUND" => InstrumentKind::Fund,
        "INDEX" => InstrumentKind::Index,
        "FUTURE" => InstrumentKind::Futures,
        "CURRENCY" => InstrumentKind::Forex,
        "CRYPTOCURRENCY" => InstrumentKind::Crypto,
        _ => InstrumentKind::Other,
    }
}

/// Timezone and session of the markets we know. They do not depend on what
/// Yahoo reports for the day.
fn fixed_calendar(kind: InstrumentKind, exchange: &str) -> Option<(Timezone, Session)> {
    let fixed = |tz: &str, s: &str| Some((tz.parse().ok()?, s.parse().ok()?));
    match kind {
        InstrumentKind::Crypto => return Some((Timezone::UTC, Session::always())),
        // Globex: Sunday 17:00 CT to Friday 16:00 CT with a daily break.
        InstrumentKind::Futures if CME_GROUP.contains(&exchange) => {
            return fixed("America/Chicago", "1700-1600:23456");
        }
        // FX trades Sunday 17:00 to Friday 17:00 New York time.
        InstrumentKind::Forex => return fixed("America/New_York", "1700-1700:23456"),
        _ => {}
    }
    if US_EQUITY.contains(&exchange) || (kind == InstrumentKind::Index && exchange == "SNP") {
        return fixed("America/New_York", "0930-1600:23456");
    }
    None
}

/// Timezone and session for an instrument. Known markets use fixed
/// calendars; others use Yahoo's regular period (`regular_minutes` as local
/// minutes after midnight) or fall back to a full weekday session.
fn calendar(
    kind: InstrumentKind,
    exchange: &str,
    tz_hint: Option<&str>,
    regular_minutes: Option<(i64, i64)>,
) -> Option<(Timezone, Session)> {
    if let Some(fixed) = fixed_calendar(kind, exchange) {
        return Some(fixed);
    }
    let tz: Timezone = tz_hint
        .and_then(|t| t.parse().ok())
        .unwrap_or(Timezone::UTC);
    let session = match regular_minutes {
        Some((start, end)) if start != end && (end - start).rem_euclid(1440) < 23 * 60 => format!(
            "{:02}{:02}-{:02}{:02}:23456",
            start / 60,
            start % 60,
            end / 60,
            end % 60
        )
        .parse()
        .ok()?,
        _ => "0000-0000:23456".parse().ok()?,
    };
    Some((tz, session))
}

#[derive(Debug, Deserialize)]
struct ChartEnvelope {
    chart: Chart,
}

#[derive(Debug, Deserialize)]
struct Chart {
    result: Option<Vec<ChartResult>>,
    error: Option<ChartError>,
}

#[derive(Debug, Deserialize)]
struct ChartError {
    #[serde(default)]
    code: String,
    #[serde(default)]
    description: String,
}

#[derive(Debug, Deserialize)]
struct ChartResult {
    meta: Meta,
    #[serde(default)]
    timestamp: Vec<i64>,
    #[serde(default)]
    indicators: Indicators,
}

#[derive(Debug, Default, Deserialize)]
struct Indicators {
    #[serde(default)]
    quote: Vec<QuoteArrays>,
}

#[derive(Debug, Default, Deserialize)]
struct QuoteArrays {
    #[serde(default)]
    open: Vec<Option<f64>>,
    #[serde(default)]
    high: Vec<Option<f64>>,
    #[serde(default)]
    low: Vec<Option<f64>>,
    #[serde(default)]
    close: Vec<Option<f64>>,
    #[serde(default)]
    volume: Vec<Option<f64>>,
}

impl ChartResult {
    /// Bars with complete prices; rows with nulls (halts, gaps) are skipped.
    fn bars(&self) -> Vec<Bar> {
        let Some(q) = self.indicators.quote.first() else {
            return Vec::new();
        };
        let at = |v: &[Option<f64>], i: usize| v.get(i).copied().flatten();
        self.timestamp
            .iter()
            .enumerate()
            .filter_map(|(i, &t)| {
                Some(Bar {
                    time: t * 1000,
                    open: at(&q.open, i)?,
                    high: at(&q.high, i)?,
                    low: at(&q.low, i)?,
                    close: at(&q.close, i)?,
                    volume: at(&q.volume, i).unwrap_or(0.0),
                })
            })
            .collect()
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meta {
    symbol: String,
    currency: Option<String>,
    exchange_name: Option<String>,
    full_exchange_name: Option<String>,
    instrument_type: Option<String>,
    exchange_timezone_name: Option<String>,
    price_hint: Option<i32>,
    short_name: Option<String>,
    long_name: Option<String>,
    regular_market_price: Option<f64>,
    regular_market_time: Option<i64>,
    current_trading_period: Option<TradingPeriods>,
}

#[derive(Debug, Deserialize)]
struct TradingPeriods {
    regular: Option<Period>,
}

#[derive(Debug, Deserialize)]
struct Period {
    start: i64,
    end: i64,
}

impl Meta {
    /// Until when `instrument`, made from this answer at `now`, may be kept.
    /// A session that Yahoo reported ends with the day at the exchange.
    fn expires(&self, instrument: &Instrument, now: TimestampMs) -> TimestampMs {
        let exchange = self.exchange_name.as_deref().unwrap_or_default();
        if fixed_calendar(instrument.kind, exchange).is_some() {
            return now + METADATA_AGE_MS;
        }
        let local = now + instrument.timezone.utc_offset_ms(now);
        let midnight = now + DAY_MS - local.rem_euclid(DAY_MS);
        midnight.min(now + DAY_SESSION_AGE_MS)
    }

    fn to_instrument(&self) -> Option<Instrument> {
        let kind = kind_of(self.instrument_type.as_deref().unwrap_or_default());
        let exchange = self.exchange_name.clone().unwrap_or_default();
        let tz: Option<Timezone> = self
            .exchange_timezone_name
            .as_deref()
            .and_then(|t| t.parse().ok());
        let regular = self
            .current_trading_period
            .as_ref()
            .and_then(|p| p.regular.as_ref())
            .zip(tz)
            .map(|(p, tz)| {
                let local = |s: i64| {
                    (s * 1000 + tz.utc_offset_ms(s * 1000))
                        .div_euclid(60_000)
                        .rem_euclid(1440)
                };
                (local(p.start), local(p.end))
            });
        let (timezone, session) = calendar(
            kind,
            &exchange,
            self.exchange_timezone_name.as_deref(),
            regular,
        )?;
        Some(Instrument {
            symbol: Symbol::new(ID, &self.symbol).ok()?,
            name: self
                .long_name
                .clone()
                .or_else(|| self.short_name.clone())
                .unwrap_or_else(|| self.symbol.clone()),
            kind,
            exchange: self.full_exchange_name.clone().unwrap_or(exchange),
            currency: self.currency.clone().unwrap_or_default(),
            base_currency: None,
            tick_size: 10f64.powi(-self.price_hint.unwrap_or(2).clamp(0, 10)),
            timezone,
            session,
        })
    }
}

#[derive(Debug, Deserialize)]
struct SearchResponse {
    #[serde(default)]
    quotes: Vec<SearchQuote>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchQuote {
    symbol: Option<String>,
    shortname: Option<String>,
    longname: Option<String>,
    quote_type: Option<String>,
    exchange: Option<String>,
    exch_disp: Option<String>,
    #[serde(default)]
    is_yahoo_finance: bool,
}

impl SearchQuote {
    /// Best-effort instrument from a search hit. Search results carry no
    /// timezone, currency or precision: these are inferred for known markets
    /// (US, CME, FX, crypto) and left generic otherwise. Call `instrument()`
    /// for exact metadata.
    fn to_instrument(&self) -> Option<Instrument> {
        if !self.is_yahoo_finance {
            return None;
        }
        let ticker = self.symbol.as_deref()?;
        let kind = kind_of(self.quote_type.as_deref()?);
        if kind == InstrumentKind::Other {
            return None;
        }
        let exchange = self.exchange.clone().unwrap_or_default();
        let (timezone, session) = calendar(kind, &exchange, None, None)?;
        let currency = match kind {
            InstrumentKind::Crypto => ticker.rsplit('-').next().unwrap_or_default().to_owned(),
            InstrumentKind::Forex => ticker.get(3..6).unwrap_or_default().to_owned(),
            _ if US_EQUITY.contains(&exchange.as_str())
                || CME_GROUP.contains(&exchange.as_str()) =>
            {
                "USD".into()
            }
            _ => String::new(),
        };
        Some(Instrument {
            symbol: Symbol::new(ID, ticker).ok()?,
            name: self
                .longname
                .clone()
                .or_else(|| self.shortname.clone())
                .unwrap_or_else(|| ticker.to_owned()),
            kind,
            exchange: self.exch_disp.clone().unwrap_or(exchange),
            currency,
            base_currency: None,
            tick_size: 0.01,
            timezone,
            session,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_start_matches_the_interval_limits() {
        let caps = Yahoo::new().capabilities();
        let es = crate::databento::Ticker::parse("ES.c.0")
            .unwrap()
            .instrument();
        let aapl = crate::databento::Ticker::parse("AAPL")
            .unwrap()
            .instrument();
        let now = 1_797_811_200_000; // 2026-12-21
        let days = |d: i64| Some(now - (d - 1) * 86_400_000);
        for (tf, _, age, _) in NATIVE {
            let want = age.map(|a| now - (i64::from(a) - 1) * 86_400_000);
            assert_eq!(caps.history_start(*tf, &es, now), want, "{tf}");
        }
        // Built from a native timeframe: as deep as that one.
        assert_eq!(
            caps.history_start(Timeframe::Minutes(3), &es, now),
            days(30)
        );
        assert_eq!(
            caps.history_start(Timeframe::Minutes(45), &es, now),
            days(60)
        );
        assert_eq!(
            caps.history_start(Timeframe::Minutes(240), &es, now),
            days(730)
        );
        // Stock hours open at 09:30: 60-minute bars come from 30-minute ones.
        assert_eq!(
            caps.history_start(Timeframe::Minutes(60), &aapl, now),
            days(60)
        );
        assert_eq!(caps.history_start(Timeframe::Days(1), &es, now), None);
        assert_eq!(caps.history_start(Timeframe::Weeks(1), &es, now), None);
    }

    fn meta(json: serde_json::Value) -> Meta {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn metadata_expires_and_is_bounded() {
        let aapl = crate::databento::Ticker::parse("AAPL")
            .unwrap()
            .instrument();
        let m = Metadata::default();
        m.put("AAPL", aapl.clone(), 100, 10);
        assert_eq!(m.get("AAPL", 99), Some(aapl.clone()));
        assert_eq!(m.get("AAPL", 100), None);
        // The clock was set back.
        assert_eq!(m.get("AAPL", 9), None);
        assert_eq!(m.get("aapl", 50), None);

        let max = i64::try_from(METADATA_ENTRIES).unwrap();
        for i in 0..max + 5 {
            m.put(&format!("T{i}"), aapl.clone(), i64::MAX, 1000 + i);
        }
        assert_eq!(m.0.lock().unwrap().len(), METADATA_ENTRIES);
        let now = 1000 + max + 5;
        // The expired one went first, then the oldest.
        assert_eq!(m.get("T4", now), None);
        assert!(m.get("T5", now).is_some());
        assert!(m.get(&format!("T{}", max + 4), now).is_some());
    }

    #[test]
    fn a_reported_session_is_not_kept_past_midnight() {
        let warsaw = meta(serde_json::json!({
            "symbol": "PKO.WA", "exchangeName": "WSE", "instrumentType": "EQUITY",
            "exchangeTimezoneName": "Europe/Warsaw",
            "currentTradingPeriod": { "regular": { "start": 1_798_099_200, "end": 1_798_117_200 } },
        }));
        let pko = warsaw.to_instrument().unwrap();
        // 2026-12-24, a short day: 09:00 to 14:00.
        assert_eq!(pko.session.to_string(), "0900-1400:23456");
        let noon = 1_798_110_000_000;
        assert_eq!(warsaw.expires(&pko, noon), noon + DAY_SESSION_AGE_MS);
        // 23:55 in Warsaw: five minutes left.
        let late = 1_798_152_900_000;
        assert_eq!(warsaw.expires(&pko, late), late + 300_000);

        let nasdaq = meta(serde_json::json!({
            "symbol": "AAPL", "exchangeName": "NMS", "instrumentType": "EQUITY",
            "exchangeTimezoneName": "America/New_York",
        }));
        let aapl = nasdaq.to_instrument().unwrap();
        assert_eq!(nasdaq.expires(&aapl, late), late + METADATA_AGE_MS);
    }

    #[test]
    fn encodes_special_tickers() {
        assert_eq!(encode("ES=F"), "ES=F");
        assert_eq!(encode("A B/C"), "A%20B%2FC");
        assert_eq!(encode("^GSPC"), "%5EGSPC");
        assert_eq!(encode("BTC-USD"), "BTC-USD");
    }

    #[test]
    fn intraday_fixture_parses_and_resamples() {
        let env: ChartEnvelope =
            serde_json::from_str(include_str!("../tests/fixtures/yahoo/chart_aapl_5m.json"))
                .unwrap();
        let chart = env.chart.result.unwrap().pop().unwrap();
        let aapl = chart.meta.to_instrument().unwrap();
        assert_eq!(aapl.kind, InstrumentKind::Stock);
        assert_eq!(aapl.timezone.name(), "America/New_York");
        assert_eq!(aapl.session.to_string(), "0930-1600:23456");
        let bars = chart.bars();
        assert_eq!(bars.len(), 79);
        // 2026-12-07 09:30 EST.
        assert_eq!(bars[0].time, 1_796_653_800_000);
        let aligner = candela_model::BarAligner::for_instrument(Timeframe::Minutes(15), &aapl);
        let quarter = crate::resample(&bars, &aligner);
        // 09:30..15:55 = 78 bars -> 26 quarters; Yahoo's extra 16:00 bar is
        // outside the session and dropped.
        assert_eq!(quarter.len(), 26);
        assert_eq!(quarter[0].open, bars[0].open);
        assert_eq!(quarter[0].close, bars[2].close);
        assert_eq!(
            quarter[0].volume,
            bars[0].volume + bars[1].volume + bars[2].volume
        );
    }

    #[test]
    fn calendars() {
        let (tz, s) = calendar(
            InstrumentKind::Futures,
            "CME",
            Some("America/New_York"),
            None,
        )
        .unwrap();
        assert_eq!(
            (tz.name(), s.to_string().as_str()),
            ("America/Chicago", "1700-1600:23456")
        );
        let (tz, s) = calendar(
            InstrumentKind::Stock,
            "WSE",
            Some("Europe/Warsaw"),
            Some((540, 1020)),
        )
        .unwrap();
        assert_eq!(
            (tz.name(), s.to_string().as_str()),
            ("Europe/Warsaw", "0900-1700:23456")
        );
        let (tz, s) = calendar(InstrumentKind::Stock, "XXX", None, None).unwrap();
        assert_eq!(
            (tz.name(), s.to_string().as_str()),
            ("UTC", "0000-0000:23456")
        );
    }
}
