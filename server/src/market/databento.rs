//! Databento: deep, paid 1-minute history of CME futures and US equities,
//! bought once and cached in PostgreSQL.
//!
//! Symbols are `DATABENTO:<ticker>` (see `candela_market::databento::catalog`).
//! One server-wide key (`CANDELA_DATABENTO_API_KEY`) and a monthly budget
//! (`CANDELA_DATABENTO_MONTHLY_BUDGET_USD`) cover every user.
//!
//! History of a `DATABENTO:` symbol is built from 1-minute bars only:
//! - **Before the boundary** (the start of the UTC day in which Databento's
//!   `ohlcv-1m` data ends, `metadata.get_dataset_range`), minutes come from the
//!   cache (`bars_cache`, timeframe `1`, source symbol `DATABENTO:<ticker>`).
//!   Missing whole UTC days are bought: price checked with `get_cost` first,
//!   reserved against the budget, then `get_range`, stored and marked complete
//!   (empty days too, so holidays are never bought twice).
//! - **From the boundary on**, minutes come from a free provider that shows the
//!   same market (Yahoo: `ES=F` for `ES.c.0`, `AAPL` for `AAPL`), through the
//!   normal provider cache. Real-time updates come from the same provider.
//!
//! Every timeframe is then resampled locally with the instrument's session
//! (`candela_market::resample_session`). One request buys at most
//! [`lookback_cap`] of history, so a zoom-out cannot spend the budget at once.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError, Weak},
    time::{Duration, Instant},
};

use async_trait::async_trait;
use candela_market::{
    Capabilities, EventStream, HistoryRequest, Provider, Realtime, StreamEvent, StreamRequest,
    databento::{ApiKey, Databento as Client, DatabentoConfig, DatasetRange, RangeRequest, Ticker},
};
use candela_model::{Bar, Instrument, Timeframe, TimestampMs};
use futures_util::StreamExt;
use serde::Serialize;
use sqlx::PgPool;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    Resolved,
    cache::{self, Span},
};
use crate::{
    config::DatabentoSettings,
    error::{ApiError, ApiResult},
};

pub use candela_market::databento::DATABENTO;

pub(crate) const DAY: i64 = 86_400_000;
/// Timeframe under which bought minutes are cached.
const MINUTES: &str = "1";
/// Longest single `get_range` call, in days (keeps responses ~2 MB per symbol).
const CHUNK_DAYS: i64 = 31;
/// How long a dataset's available range is trusted.
const RANGE_TTL: Duration = Duration::from_secs(15 * 60);
/// How long an equity ticker check (`symbology.resolve`) is trusted.
const SYMBOL_TTL: Duration = Duration::from_secs(24 * 3600);

/// Most history one request may span, by timeframe: what is not cached yet in
/// this window is bought, nothing older. Charts page further back by asking
/// again with an older `to`.
///
/// One year of `ES.c.0` minutes is about 350 000 bars, 20 MB of DBN.
pub fn lookback_cap(tf: Timeframe) -> i64 {
    let days = match tf {
        Timeframe::Seconds(_) => 0,
        Timeframe::Minutes(n) if n <= 5 => 14,
        Timeframe::Minutes(n) if n <= 30 => 62,
        Timeframe::Minutes(_) => 400,
        Timeframe::Days(_) => 731,
        Timeframe::Weeks(_) | Timeframe::Months(_) => 1461,
    };
    days * DAY
}

pub(crate) fn floor_day(t: TimestampMs) -> TimestampMs {
    t.div_euclid(DAY) * DAY
}

fn ceil_day(t: TimestampMs) -> TimestampMs {
    floor_day(t + DAY - 1)
}

/// What to do to cover a window with cached minutes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    /// Ranges before the dataset's start: complete without data, never bought.
    pub empty: Vec<Span>,
    /// Whole UTC days to buy, at most [`CHUNK_DAYS`] each.
    pub buy: Vec<Span>,
}

/// Plans the purchases that complete `want` (clipped to `[.., boundary)`)
/// given the complete ranges `covered` and the dataset's first instant.
/// `boundary` is a UTC day start; bought ranges are whole UTC days.
pub fn plan(
    covered: &[Span],
    want: Span,
    dataset_start: TimestampMs,
    boundary: TimestampMs,
) -> Plan {
    let want = Span::new(floor_day(want.from), ceil_day(want.to).min(boundary));
    let mut out = Plan::default();
    if want.is_empty() {
        return out;
    }
    let first_day = floor_day(dataset_start);
    let mut days: Vec<Span> = Vec::new();
    for gap in cache::missing(covered, want) {
        let gap = Span::new(floor_day(gap.from), ceil_day(gap.to).min(boundary));
        if gap.from < first_day {
            out.empty.push(Span::new(gap.from, gap.to.min(first_day)));
        }
        let gap = Span::new(gap.from.max(first_day), gap.to);
        if gap.is_empty() {
            continue;
        }
        match days.last_mut() {
            Some(last) if last.to >= gap.from => last.to = last.to.max(gap.to),
            _ => days.push(gap),
        }
    }
    for span in days {
        let mut from = span.from;
        while from < span.to {
            let to = (from + CHUNK_DAYS * DAY).min(span.to);
            out.buy.push(Span::new(from, to));
            from = to;
        }
    }
    out
}

/// Calendar time per bar of `tf`, for estimating how far back `limit` bars
/// reach: sessions that trade only part of the day or week need more.
pub fn calendar_ms_per_bar(tf: Timeframe, instrument: &Instrument) -> i64 {
    let windows = instrument.session.windows();
    let days = |w: &candela_model::SessionWindow| (1..=7).filter(|d| w.trades_on(*d)).count();
    match tf {
        Timeframe::Seconds(_) | Timeframe::Minutes(_) => {
            let weekly: i64 = windows
                .iter()
                .map(|w| {
                    let (s, e) = (i64::from(w.start_minute()), i64::from(w.end_minute()));
                    let len = if e > s { e - s } else { e + 1440 - s };
                    len * days(w) as i64
                })
                .sum();
            tf.nominal_ms() * 10_080 / weekly.clamp(1, 10_080)
        }
        Timeframe::Days(n) => {
            let trading = windows.iter().map(days).max().unwrap_or(7).max(1) as i64;
            i64::from(n) * DAY * 7 / trading
        }
        Timeframe::Weeks(_) | Timeframe::Months(_) => tf.nominal_ms(),
    }
}

/// Month-to-date spend.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DatabentoUsage {
    /// Whether Databento is configured (`CANDELA_DATABENTO_API_KEY`).
    pub enabled: bool,
    /// First instant of the current month (UTC), RFC 3339.
    pub month_start: String,
    /// `CANDELA_DATABENTO_MONTHLY_BUDGET_USD`.
    pub budget_usd: f64,
    /// Spent this month (requests in flight count with their quote).
    pub spent_usd: f64,
    /// `budget_usd - spent_usd`, never negative.
    pub remaining_usd: f64,
    /// Billable requests this month (failed ones included).
    pub requests: i64,
    /// Bytes received this month.
    pub bytes: i64,
}

/// The server-wide Databento service (`Gateway::databento`).
pub struct Databento {
    client: Client,
    budget_micros: i64,
    ranges: tokio::sync::Mutex<HashMap<String, (DatasetRange, Instant)>>,
    flights: Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>,
    equities: Mutex<HashMap<String, (bool, Instant)>>,
}

/// A `DATABENTO:` symbol as resolved for one request.
pub struct Route {
    pub ticker: Ticker,
    pub dataset: String,
    pub instrument: Instrument,
    /// The free provider that shows this market from the boundary on.
    pub companion: Option<Resolved>,
    /// Who asked (recorded with purchases).
    pub user: Uuid,
}

impl Databento {
    /// The service for `settings`.
    pub fn new(settings: &DatabentoSettings) -> Self {
        let client = Client::with_config(
            ApiKey::new(settings.api_key.clone()),
            DatabentoConfig {
                base: settings.url.as_str().trim_end_matches('/').to_owned(),
                equity_dataset: settings.equity_dataset.clone(),
                ..DatabentoConfig::default()
            },
        );
        Self {
            client,
            budget_micros: settings.monthly_budget_micros,
            ranges: tokio::sync::Mutex::default(),
            flights: Mutex::default(),
            equities: Mutex::default(),
        }
    }

    pub fn equity_dataset(&self) -> &str {
        self.client.equity_dataset()
    }

    /// The dataset's `ohlcv-1m` range (cached for [`RANGE_TTL`]).
    pub async fn available(&self, dataset: &str) -> ApiResult<DatasetRange> {
        let mut ranges = self.ranges.lock().await;
        if let Some((range, at)) = ranges.get(dataset)
            && at.elapsed() < RANGE_TTL
        {
            return Ok(*range);
        }
        let range = self.client.dataset_range(dataset).await?;
        ranges.insert(dataset.to_owned(), (range, Instant::now()));
        Ok(range)
    }

    /// Whether an equity ticker exists in the equities dataset in the last
    /// two weeks (`symbology.resolve`, free; cached for a day).
    pub async fn equity_exists(&self, ticker: &str, now: TimestampMs) -> ApiResult<bool> {
        if let Some((ok, at)) = self
            .equities
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(ticker)
            && at.elapsed() < SYMBOL_TTL
        {
            return Ok(*ok);
        }
        let range = self.available(self.equity_dataset()).await?;
        let end = floor_day(range.end.min(now));
        let start = end - 14 * DAY;
        let ok = self
            .client
            .symbol_exists(
                self.equity_dataset(),
                ticker,
                candela_market::databento::SType::RawSymbol,
                start,
                end,
            )
            .await?;
        self.equities
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(ticker.to_owned(), (ok, Instant::now()));
        Ok(ok)
    }

    /// The single-flight lock of one series.
    fn flight(&self, key: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut flights = self.flights.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(lock) = flights.get(key).and_then(Weak::upgrade) {
            return lock;
        }
        flights.retain(|_, w| w.strong_count() > 0);
        let lock = Arc::new(tokio::sync::Mutex::new(()));
        flights.insert(key.to_owned(), Arc::downgrade(&lock));
        lock
    }

    /// Cached 1-minute bars of `route` in `span` (which must end at or before
    /// the boundary), buying the missing days first. Concurrent callers for
    /// the same symbol wait for one purchase instead of paying twice.
    pub async fn minutes(
        &self,
        db: &PgPool,
        route: &Route,
        span: Span,
        range: DatasetRange,
        boundary: TimestampMs,
    ) -> ApiResult<Vec<Bar>> {
        let key = route.ticker.symbol().to_string();
        let needs = |covered: &[Span]| plan(covered, span, range.start, boundary);
        let covered = cache::covered(db, &key, MINUTES, span).await?;
        if needs(&covered) != Plan::default() {
            let flight = self.flight(&key);
            let _guard = flight.lock().await;
            // Someone else may have bought it while we waited.
            let covered = cache::covered(db, &key, MINUTES, span).await?;
            let plan = needs(&covered);
            for empty in &plan.empty {
                cache::store(db, &key, MINUTES, *empty, &[]).await?;
            }
            if !plan.buy.is_empty() {
                self.buy(db, route, &key, &plan.buy).await?;
            }
        }
        Ok(cache::load(db, &key, MINUTES, span).await?)
    }

    /// Quotes, reserves and buys `spans`, storing each as it arrives.
    async fn buy(&self, db: &PgPool, route: &Route, key: &str, spans: &[Span]) -> ApiResult<()> {
        let requests: Vec<RangeRequest> = spans
            .iter()
            .map(|s| RangeRequest {
                dataset: route.dataset.clone(),
                symbol: route.ticker.to_string(),
                stype_in: route.ticker.stype_in(),
                from: s.from,
                to: s.to,
            })
            .collect();
        let mut quotes = Vec::with_capacity(requests.len());
        for req in &requests {
            quotes.push(usd_to_micros(self.client.cost(req).await?));
        }
        let ids = reserve(db, self.budget_micros, route.user, &requests, &quotes).await?;
        for (i, (req, id)) in requests.iter().zip(&ids).enumerate() {
            tracing::info!(
                symbol = %req.symbol,
                from = req.from,
                to = req.to,
                quote_usd = quotes[i] as f64 / 1e6,
                "buying Databento minutes"
            );
            match self.client.ohlcv_1m(req).await {
                Ok(fetched) => {
                    let bars: Vec<Bar> = fetched
                        .bars
                        .into_iter()
                        .filter(|b| b.time >= req.from && b.time < req.to)
                        .collect();
                    cache::store(db, key, MINUTES, Span::new(req.from, req.to), &bars).await?;
                    settle(
                        db,
                        *id,
                        Settled::Ok {
                            bytes: fetched.bytes,
                            records: fetched.records,
                        },
                    )
                    .await?;
                }
                Err(err) => {
                    // An error status is not billed; a broken transfer may be.
                    let billed = matches!(
                        err,
                        candela_market::Error::Transport(_)
                            | candela_market::Error::Parse(_)
                            | candela_market::Error::Stream(_)
                    );
                    settle(db, *id, Settled::Failed { billed }).await?;
                    for later in &ids[i + 1..] {
                        settle(db, *later, Settled::Failed { billed: false }).await?;
                    }
                    return Err(err.into());
                }
            }
        }
        Ok(())
    }

    /// Month-to-date usage.
    pub async fn usage(&self, db: &PgPool) -> ApiResult<DatabentoUsage> {
        usage(db, Some(self.budget_micros)).await
    }
}

/// Usage for a server with Databento off (`budget = None`).
pub async fn usage(db: &PgPool, budget: Option<i64>) -> ApiResult<DatabentoUsage> {
    let row = sqlx::query!(
        r#"SELECT to_char(date_trunc('month', now() AT TIME ZONE 'UTC'),
                          'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS "month!",
                  COALESCE(SUM(cost_micros), 0)::bigint AS "spent!",
                  COUNT(*) AS "requests!",
                  COALESCE(SUM(bytes), 0)::bigint AS "bytes!"
           FROM databento_requests
           WHERE created_at >= date_trunc('month', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'"#
    )
    .fetch_one(db)
    .await?;
    let budget_micros = budget.unwrap_or(0);
    Ok(DatabentoUsage {
        enabled: budget.is_some(),
        month_start: row.month,
        budget_usd: budget_micros as f64 / 1e6,
        spent_usd: row.spent as f64 / 1e6,
        remaining_usd: (budget_micros - row.spent).max(0) as f64 / 1e6,
        requests: row.requests,
        bytes: row.bytes,
    })
}

/// USD from `get_cost` to micro-dollars, rounded up (never under-count).
fn usd_to_micros(usd: f64) -> i64 {
    (usd * 1e6).ceil() as i64
}

/// Reserves `quotes` against this month's budget in one transaction, under a
/// server-wide advisory lock so concurrent purchases cannot overrun it.
async fn reserve(
    db: &PgPool,
    budget: i64,
    user: Uuid,
    requests: &[RangeRequest],
    quotes: &[i64],
) -> ApiResult<Vec<i64>> {
    let total: i64 = quotes.iter().sum();
    let mut tx = db.begin().await?;
    sqlx::query!("SELECT pg_advisory_xact_lock(hashtext('candela/databento/budget'))")
        .fetch_one(&mut *tx)
        .await?;
    let spent = sqlx::query_scalar!(
        r#"SELECT COALESCE(SUM(cost_micros), 0)::bigint AS "spent!" FROM databento_requests
           WHERE created_at >= date_trunc('month', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'"#
    )
    .fetch_one(&mut *tx)
    .await?;
    if spent + total > budget {
        return Err(ApiError::DatabentoBudgetExceeded(format!(
            "this request costs ${:.4}, ${:.4} of ${:.2} is left this month",
            total as f64 / 1e6,
            (budget - spent).max(0) as f64 / 1e6,
            budget as f64 / 1e6,
        )));
    }
    let mut ids = Vec::with_capacity(requests.len());
    for (req, quote) in requests.iter().zip(quotes) {
        let id = sqlx::query_scalar!(
            "INSERT INTO databento_requests
                 (user_id, dataset, symbol, from_ms, to_ms, quoted_micros, cost_micros)
             VALUES ($1, $2, $3, $4, $5, $6, $6) RETURNING id",
            user,
            req.dataset,
            req.symbol,
            req.from,
            req.to,
            quote,
        )
        .fetch_one(&mut *tx)
        .await?;
        ids.push(id);
    }
    tx.commit().await?;
    Ok(ids)
}

enum Settled {
    Ok { bytes: u64, records: u64 },
    Failed { billed: bool },
}

async fn settle(db: &PgPool, id: i64, how: Settled) -> ApiResult<()> {
    match how {
        Settled::Ok { bytes, records } => {
            sqlx::query!(
                "UPDATE databento_requests SET status = 'ok', bytes = $2, records = $3
                 WHERE id = $1",
                id,
                i64::try_from(bytes).unwrap_or(i64::MAX),
                i64::try_from(records).unwrap_or(i64::MAX),
            )
            .execute(db)
            .await?;
        }
        Settled::Failed { billed } => {
            sqlx::query!(
                "UPDATE databento_requests
                 SET status = 'failed', cost_micros = CASE WHEN $2 THEN cost_micros ELSE 0 END
                 WHERE id = $1",
                id,
                billed,
            )
            .execute(db)
            .await?;
        }
    }
    Ok(())
}

/// The current UTC year (expands one-digit contract years).
pub(crate) fn year(now: TimestampMs) -> i32 {
    time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(now) * 1_000_000)
        .map_or(2026, |t| t.year())
}

/// The provider behind a `DATABENTO:` channel: instrument metadata from the
/// catalog, real-time data relayed from the companion provider with symbols
/// renamed. History never goes through it (the gateway handles that).
pub struct Relay {
    pub instrument: Instrument,
    pub companion: Option<(Arc<dyn Provider>, String)>,
}

#[async_trait]
impl Provider for Relay {
    fn id(&self) -> &'static str {
        DATABENTO
    }

    fn capabilities(&self) -> Capabilities {
        let realtime = self
            .companion
            .as_ref()
            .map_or(Realtime::Delayed { minutes: 24 * 60 }, |(p, _)| {
                p.capabilities().realtime
            });
        Capabilities {
            native_timeframes: vec![Timeframe::Minutes(1)],
            needs_key: false,
            realtime,
            quotes: false,
            history_limits: Vec::new(),
        }
    }

    async fn search(&self, _query: &str) -> candela_market::Result<Vec<Instrument>> {
        Ok(Vec::new())
    }

    async fn instrument(&self, _ticker: &str) -> candela_market::Result<Instrument> {
        Ok(self.instrument.clone())
    }

    async fn history(&self, req: HistoryRequest) -> candela_market::Result<Vec<Bar>> {
        match &self.companion {
            Some((p, ticker)) => {
                p.history(HistoryRequest {
                    ticker: ticker.clone(),
                    ..req
                })
                .await
            }
            None => Ok(Vec::new()),
        }
    }

    async fn subscribe(&self, req: StreamRequest) -> candela_market::Result<EventStream> {
        let Some((provider, ticker)) = &self.companion else {
            return Ok(futures_util::stream::pending().boxed());
        };
        let symbol = self.instrument.symbol.clone();
        let stream = provider
            .subscribe(StreamRequest {
                tickers: vec![ticker.clone()],
                quotes: false,
                ..req
            })
            .await?;
        Ok(stream
            .map(move |event| {
                event.map(|e| match e {
                    StreamEvent::Trade { tick, .. } => StreamEvent::Trade {
                        symbol: symbol.clone(),
                        tick,
                    },
                    StreamEvent::Quote { quote, .. } => StreamEvent::Quote {
                        symbol: symbol.clone(),
                        quote,
                    },
                    StreamEvent::Bar {
                        timeframe,
                        bar,
                        closed,
                        ..
                    } => StreamEvent::Bar {
                        symbol: symbol.clone(),
                        timeframe,
                        bar,
                        closed,
                    },
                })
            })
            .boxed())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn s(from: i64, to: i64) -> Span {
        Span::new(from, to)
    }

    const D: i64 = DAY;

    #[test]
    fn plan_buys_whole_days_up_to_the_boundary() {
        // Want 10.5 .. 12.25 days, nothing cached, boundary at day 12.
        let p = plan(&[], s(10 * D + D / 2, 12 * D + D / 4), 0, 12 * D);
        assert_eq!(p.buy, vec![s(10 * D, 12 * D)]);
        assert!(p.empty.is_empty());
        // Entirely after the boundary: nothing to buy (the companion serves it).
        assert_eq!(plan(&[], s(12 * D, 13 * D), 0, 12 * D), Plan::default());
    }

    #[test]
    fn plan_skips_cached_days_and_marks_days_before_the_dataset_empty() {
        let covered = [s(3 * D, 5 * D), s(6 * D, 7 * D)];
        let p = plan(&covered, s(D, 9 * D), 2 * D + 5, 20 * D);
        assert_eq!(p.empty, vec![s(D, 2 * D)]);
        assert_eq!(
            p.buy,
            vec![s(2 * D, 3 * D), s(5 * D, 6 * D), s(7 * D, 9 * D)]
        );
        // Fully covered: nothing.
        assert_eq!(
            plan(&[s(0, 10 * D)], s(D, 9 * D), 0, 20 * D),
            Plan::default()
        );
    }

    #[test]
    fn plan_splits_long_gaps_into_chunks() {
        let p = plan(&[], s(0, 70 * D), 0, 100 * D);
        assert_eq!(
            p.buy,
            vec![s(0, 31 * D), s(31 * D, 62 * D), s(62 * D, 70 * D)]
        );
    }

    #[test]
    fn caps_and_calendar_estimates() {
        assert_eq!(lookback_cap(Timeframe::Minutes(1)), 14 * D);
        assert_eq!(lookback_cap(Timeframe::Minutes(15)), 62 * D);
        assert_eq!(lookback_cap(Timeframe::Minutes(240)), 400 * D);
        assert_eq!(lookback_cap(Timeframe::Days(1)), 731 * D);
        assert_eq!(lookback_cap(Timeframe::Months(1)), 1461 * D);

        let es = Ticker::parse("ES.c.0").unwrap().instrument();
        let aapl = Ticker::parse("AAPL").unwrap().instrument();
        // Globex: 23 h × 5 days of 168 h → 1 minute of trading per ~1.46 minutes.
        assert_eq!(calendar_ms_per_bar(Timeframe::Minutes(1), &es), 87_652);
        // US stocks: 6.5 h × 5 days → ~5.17 minutes per traded minute.
        assert_eq!(calendar_ms_per_bar(Timeframe::Minutes(1), &aapl), 310_153);
        assert_eq!(calendar_ms_per_bar(Timeframe::Days(1), &aapl), D * 7 / 5);
    }

    #[test]
    fn quotes_round_up_to_micro_dollars() {
        assert_eq!(usd_to_micros(0.0123), 12_300);
        assert_eq!(usd_to_micros(0.000_000_1), 1);
        assert_eq!(usd_to_micros(0.0), 0);
    }
}
