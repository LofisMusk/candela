//! Market-data gateway: users' provider keys, bar history with a PostgreSQL
//! cache, symbol search and real-time fan-out (see `ws.rs` for the socket).
//!
//! Apps never talk to providers. A symbol `PROVIDER:TICKER` is resolved to a
//! provider instance: the shared one for keyless providers, the user's own for
//! keyed ones. A user without Alpaca keys asking for `ALPACA:X` is served
//! Yahoo's `X` instead (best-effort fallback); responses name the `source`.
//! Cached bars are keyed by the source symbol, so users who fall back to Yahoo
//! never read Alpaca data fetched with someone else's key.
//!
//! Exchange symbols (`CME:NQ1!`, `NASDAQ:AAPL`, see
//! [`candela_market::exchange`]) merge providers: the recent bars and live
//! updates come from Yahoo (or the user's Alpaca keys for stocks), and where
//! that provider's history ends, Databento takes over ([`Merge`]).

pub mod cache;
pub mod credentials;
pub mod crypto;
pub mod databento;
mod handlers;
pub mod hub;
pub mod live;
pub mod providers;
pub mod schema;
pub mod search;

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use axum::{
    Router,
    routing::{get, put},
};
use candela_market::{
    HistoryRequest, Provider,
    databento::Ticker,
    exchange::{self, ExchangeSymbol},
    resample_session,
};
use candela_model::{Bar, BarAligner, Instrument, Symbol, Timeframe, TimestampMs};
use sqlx::PgPool;
use tokio::sync::broadcast;
use uuid::Uuid;

pub use handlers::*;

use self::{
    cache::Span,
    crypto::SecretBox,
    databento::{DATABENTO, DAY, Databento, Relay, Route},
    hub::{Hub, HubConfig, Owner},
    live::{LiveBars, Seed, SeedKind},
    providers::{ALPACA, BINANCE, COINBASE, ProviderFactory, YAHOO},
};
use crate::{
    AppState,
    error::{ApiError, ApiResult, FieldError},
};

/// Most provider round trips per history request; more gaps are fetched as one span.
const MAX_GAPS: usize = 4;
/// `limit` requests widen their time window this many times (×4 each) to find
/// enough bars across weekends and session breaks.
const WIDEN_ATTEMPTS: usize = 3;
const WIDEN_FACTOR: i64 = 4;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/providers", get(credentials::list_providers))
        .route(
            "/providers/{provider}/credentials",
            put(credentials::save)
                .get(credentials::get)
                .delete(credentials::delete),
        )
        .route("/bars", get(handlers::bars))
        .route("/symbols", get(handlers::search))
        .route("/symbols/popular", get(handlers::popular))
        .route("/symbols/resolve", get(handlers::resolve))
        .route("/admin/databento", get(handlers::databento_usage))
}

/// A symbol mapped to the provider instance that serves it.
#[derive(Clone)]
pub struct Resolved {
    /// The symbol the data comes from (differs from the request on fallback).
    pub source: Symbol,
    pub provider: Arc<dyn Provider>,
    pub owner: Owner,
    /// Set for `DATABENTO:` symbols: history is bought from Databento and
    /// cached; `provider` only relays real-time data.
    pub databento: Option<Arc<Route>>,
    /// Set for exchange symbols: `source`/`provider` serve the recent part.
    pub merged: Option<Arc<Merge>>,
}

/// How an exchange symbol is put together.
pub struct Merge {
    /// The requested symbol.
    pub symbol: ExchangeSymbol,
    /// Databento, for bars older than the recent provider keeps; `None` when
    /// the server has no Databento key (or the symbol is Databento-only:
    /// then the [`Resolved`] itself is the Databento route).
    pub older: Option<Resolved>,
}

/// Per-user instances of keyed providers.
#[derive(Default)]
struct Keyed {
    /// `None`: the user has no key.
    instances: HashMap<(Uuid, &'static str), Option<Arc<dyn Provider>>>,
    /// Counts key changes, so that an instance made from keys read before one
    /// is not kept.
    changes: u64,
}

impl Keyed {
    /// Whether `resolved` still uses the user's present keys. The provider of
    /// a user's route is the instance kept here, never a wrapper around it:
    /// that would count as outdated for ever.
    fn is_current(&self, resolved: &Resolved) -> bool {
        match resolved.owner {
            Owner::Shared => true,
            Owner::User(user) => self
                .instances
                .get(&(user, resolved.provider.id()))
                .and_then(Option::as_ref)
                .is_some_and(|current| Arc::ptr_eq(current, &resolved.provider)),
        }
    }
}

/// Provider instances, credentials and the real-time hub.
pub struct Gateway {
    providers: Arc<dyn ProviderFactory>,
    secrets: SecretBox,
    keyed: Mutex<Keyed>,
    pub hub: Hub,
    /// Databento history (`CANDELA_DATABENTO_API_KEY`), if configured.
    pub databento: Option<Arc<Databento>>,
    /// Symbol lookups under way and recent answers.
    pub searches: search::Searches,
}

impl Gateway {
    pub fn new(
        providers: Arc<dyn ProviderFactory>,
        secret_key: &[u8; 32],
        hub_config: HubConfig,
    ) -> Self {
        Self {
            providers,
            secrets: SecretBox::new(secret_key),
            keyed: Mutex::default(),
            hub: Hub::new(hub_config),
            databento: None,
            searches: search::Searches::default(),
        }
    }

    /// Enables Databento history.
    pub fn with_databento(mut self, databento: Option<Databento>) -> Self {
        self.databento = databento.map(Arc::new);
        self
    }

    pub fn secrets(&self) -> &SecretBox {
        &self.secrets
    }

    fn lock_keyed(&self) -> MutexGuard<'_, Keyed> {
        self.keyed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Forgets a user's cached instance and ends their streams after their
    /// keys changed.
    pub fn invalidate(&self, user: Uuid, provider: &'static str) {
        {
            let mut keyed = self.lock_keyed();
            keyed.changes += 1;
            keyed.instances.remove(&(user, provider));
        }
        self.hub.close_user(user, provider);
    }

    /// Whether `resolved` still uses the user's present keys.
    pub fn is_current(&self, resolved: &Resolved) -> bool {
        self.lock_keyed().is_current(resolved)
    }

    /// Joins the hub channel of a symbol resolved a while ago. `None` if the
    /// user's keys changed since: resolve it again.
    pub fn join(
        &self,
        resolved: &Resolved,
        instrument: Instrument,
    ) -> Option<(hub::Subscription, broadcast::Receiver<hub::HubEvent>)> {
        // `invalidate` takes this lock before it closes the user's channels,
        // so a channel joined with old keys is either refused here or closed
        // there.
        let keyed = self.lock_keyed();
        keyed.is_current(resolved).then(|| {
            self.hub
                .subscribe(resolved.owner, resolved.provider.clone(), instrument)
        })
    }

    /// The user's own instance of a keyed provider, if they stored keys.
    pub async fn keyed_provider(
        &self,
        db: &PgPool,
        user: Uuid,
        provider: &'static str,
    ) -> ApiResult<Option<Arc<dyn Provider>>> {
        loop {
            let changes = {
                let keyed = self.lock_keyed();
                if let Some(hit) = keyed.instances.get(&(user, provider)) {
                    return Ok(hit.clone());
                }
                keyed.changes
            };
            let instance = credentials::load(db, &self.secrets, user, provider)
                .await?
                .and_then(|(creds, env)| self.providers.keyed(provider, &creds, env));
            let mut keyed = self.lock_keyed();
            if keyed.changes != changes {
                continue; // perhaps the keys just read
            }
            // One instance per user, also when several requests made one.
            let kept = keyed.instances.entry((user, provider)).or_insert(instance);
            return Ok(kept.clone());
        }
    }

    /// The shared instance of a keyless provider.
    pub fn resolve_shared(&self, provider: &str) -> Option<Arc<dyn Provider>> {
        self.providers.shared(provider)
    }

    fn shared(&self, provider: &str) -> ApiResult<Arc<dyn Provider>> {
        self.resolve_shared(provider)
            .ok_or_else(|| ApiError::internal(anyhow::anyhow!("provider {provider} missing")))
    }

    /// Maps a requested symbol to the provider that serves it for `user`.
    pub async fn resolve(&self, db: &PgPool, user: Uuid, symbol: &Symbol) -> ApiResult<Resolved> {
        match symbol.provider() {
            BINANCE | YAHOO => {
                let id = if symbol.provider() == BINANCE {
                    BINANCE
                } else {
                    YAHOO
                };
                Ok(Resolved {
                    source: symbol.clone(),
                    provider: self.shared(id)?,
                    owner: Owner::Shared,
                    databento: None,
                    merged: None,
                })
            }
            ALPACA => match self.keyed_provider(db, user, ALPACA).await? {
                Some(provider) => Ok(Resolved {
                    source: symbol.clone(),
                    provider,
                    owner: Owner::User(user),
                    databento: None,
                    merged: None,
                }),
                None => {
                    let ticker = providers::alpaca_to_yahoo(symbol.ticker());
                    let source = Symbol::new(YAHOO, &ticker).map_err(|_| unknown_symbol_field())?;
                    Ok(Resolved {
                        source,
                        provider: self.shared(YAHOO)?,
                        owner: Owner::Shared,
                        databento: None,
                        merged: None,
                    })
                }
            },
            DATABENTO => self.resolve_databento(user, symbol).await,
            p if exchange::is_exchange(p) => self.resolve_exchange(db, user, symbol).await,
            COINBASE => Err(ApiError::Validation(vec![FieldError {
                field: "symbol",
                message: "the Coinbase provider is not available yet".into(),
            }])),
            other => Err(ApiError::Validation(vec![FieldError {
                field: "symbol",
                message: format!(
                    "unknown prefix `{other}` (expected an exchange such as CME or NASDAQ, \
                     or a provider: BINANCE, ALPACA, YAHOO, DATABENTO)"
                ),
            }])),
        }
    }

    /// A `DATABENTO:` symbol: catalog metadata, the Yahoo market that shows it
    /// live, and Databento for history. US equity tickers are checked with
    /// Databento's (free) symbology first.
    async fn resolve_databento(&self, user: Uuid, symbol: &Symbol) -> ApiResult<Resolved> {
        let svc = self.databento.clone().ok_or_else(|| {
            ApiError::Unsupported(
                "Databento is not configured on this server (CANDELA_DATABENTO_API_KEY)".into(),
            )
        })?;
        let ticker = Ticker::parse(symbol.ticker())?;
        if let Some(t) = ticker.equity()
            && !svc
                .equity_exists(t, now_ms())
                .await
                .map_err(|err| err.from_provider(DATABENTO))?
        {
            return Err(ApiError::UnknownSymbol);
        }
        self.databento_route(&svc, user, ticker)
    }

    /// The Databento route of a (checked) ticker.
    fn databento_route(&self, svc: &Databento, user: Uuid, ticker: Ticker) -> ApiResult<Resolved> {
        let now = now_ms();
        let instrument = ticker.instrument();
        let companion = match ticker.yahoo_ticker(databento::year(now)) {
            Some(y) => Some(Resolved {
                source: Symbol::new(YAHOO, &y).map_err(|_| unknown_symbol_field())?,
                provider: self.shared(YAHOO)?,
                owner: Owner::Shared,
                databento: None,
                merged: None,
            }),
            None => None,
        };
        let relay = Relay {
            instrument: instrument.clone(),
            companion: companion
                .as_ref()
                .map(|c| (c.provider.clone(), c.source.ticker().to_owned())),
        };
        let dataset = ticker.dataset(svc.equity_dataset()).to_owned();
        Ok(Resolved {
            source: instrument.symbol.clone(),
            provider: Arc::new(relay),
            owner: Owner::Shared,
            databento: Some(Arc::new(Route {
                ticker,
                dataset,
                instrument,
                companion,
                user,
            })),
            merged: None,
        })
    }

    /// An exchange symbol: the recent provider (Yahoo for futures; for stocks
    /// the user's Alpaca keys, else Yahoo) with Databento behind it. Second
    /// and later futures months have no Yahoo series and come from Databento
    /// alone.
    async fn resolve_exchange(
        &self,
        db: &PgPool,
        user: Uuid,
        symbol: &Symbol,
    ) -> ApiResult<Resolved> {
        let ex = ExchangeSymbol::parse(symbol)?;
        let older = match &self.databento {
            Some(svc) => Some(self.databento_route(svc, user, ex.databento())?),
            None => None,
        };
        let yahoo = |ticker: &str| -> ApiResult<Resolved> {
            Ok(Resolved {
                source: Symbol::new(YAHOO, ticker).map_err(|_| unknown_symbol_field())?,
                provider: self.shared(YAHOO)?,
                owner: Owner::Shared,
                databento: None,
                merged: None,
            })
        };
        let recent = match (&ex, ex.alpaca_ticker()) {
            (ExchangeSymbol::Stock { .. }, Some(ticker)) => {
                match self.keyed_provider(db, user, ALPACA).await? {
                    Some(provider) => Some(Resolved {
                        source: Symbol::new(ALPACA, ticker).map_err(|_| unknown_symbol_field())?,
                        provider,
                        owner: Owner::User(user),
                        databento: None,
                        merged: None,
                    }),
                    None => ex.yahoo_ticker().map(|t| yahoo(&t)).transpose()?,
                }
            }
            _ => ex.yahoo_ticker().map(|t| yahoo(&t)).transpose()?,
        };
        match (recent, older) {
            (Some(mut recent), older) => {
                recent.merged = Some(Arc::new(Merge { symbol: ex, older }));
                Ok(recent)
            }
            (None, Some(mut only)) => {
                only.merged = Some(Arc::new(Merge {
                    symbol: ex,
                    older: None,
                }));
                Ok(only)
            }
            (None, None) => Err(ApiError::Unsupported(format!(
                "{symbol} needs Databento history, which this server does not have \
                 (CANDELA_DATABENTO_API_KEY)"
            ))),
        }
    }

    /// Metadata of a resolved symbol as clients see it: the provider's,
    /// renamed for exchange symbols (futures take the catalog's, which has
    /// the real tick size).
    pub async fn instrument(&self, resolved: &Resolved) -> ApiResult<Instrument> {
        if let Some(merge) = &resolved.merged
            && let Some(instrument) = merge.symbol.future_instrument()
        {
            return Ok(instrument);
        }
        let instrument = resolved
            .provider
            .instrument(resolved.source.ticker())
            .await
            .map_err(|err| ApiError::from(err).from_provider(resolved.provider.id()))?;
        Ok(match &resolved.merged {
            Some(merge) => merge.symbol.adopt(instrument),
            None => instrument,
        })
    }

    /// Bars of `resolved` opening in `span`, oldest first: cached closed bars
    /// plus whatever the cache lacks, fetched from the provider. Newly fetched
    /// closed bars are cached. `DATABENTO:` symbols are built from cached and
    /// bought minutes (see [`databento`]).
    pub async fn history(
        &self,
        db: &PgPool,
        resolved: &Resolved,
        timeframe: Timeframe,
        span: Span,
        now: TimestampMs,
    ) -> ApiResult<Vec<Bar>> {
        match (&resolved.databento, &resolved.merged) {
            (Some(route), _) => {
                self.databento_history(db, route, timeframe, span, now)
                    .await
            }
            (None, Some(merge)) => {
                self.merged_history(db, resolved, merge, timeframe, span, now)
                    .await
            }
            (None, None) => {
                self.provider_history(db, resolved, timeframe, span, now)
                    .await
            }
        }
    }

    /// `history` of an exchange symbol: the recent provider from the seam
    /// on (where its history of `timeframe` is sure to exist, [`seam`]),
    /// Databento before it. Without Databento, or for timeframes the recent
    /// provider keeps without an age limit (daily and longer), only the
    /// recent provider.
    async fn merged_history(
        &self,
        db: &PgPool,
        resolved: &Resolved,
        merge: &Merge,
        timeframe: Timeframe,
        span: Span,
        now: TimestampMs,
    ) -> ApiResult<Vec<Bar>> {
        let instrument = merge.symbol.databento().instrument();
        let start = resolved
            .provider
            .capabilities()
            .history_start(timeframe, &instrument, now);
        let (Some(older), Some(start)) = (&merge.older, start) else {
            return self
                .provider_history(db, resolved, timeframe, span, now)
                .await;
        };
        let seam = seam(timeframe, &instrument, start);
        let mut out = Vec::new();
        if span.from < seam
            && let Some(route) = &older.databento
            && self.older_exists(route, now).await?
        {
            out = self
                .databento_history(
                    db,
                    route,
                    timeframe,
                    Span::new(span.from, span.to.min(seam)),
                    now,
                )
                .await?;
        }
        if span.to > seam {
            let recent = Span::new(span.from.max(seam), span.to);
            out.extend(
                self.provider_history(db, resolved, timeframe, recent, now)
                    .await?,
            );
        }
        Ok(out)
    }

    /// Whether Databento has the market behind an exchange symbol: futures
    /// come from the catalog; stocks are checked with (free, cached)
    /// symbology, so an unknown one simply has no older bars.
    async fn older_exists(&self, route: &Route, now: TimestampMs) -> ApiResult<bool> {
        match (route.ticker.equity(), &self.databento) {
            (Some(t), Some(svc)) => svc
                .equity_exists(t, now)
                .await
                .map_err(|err| err.from_provider(DATABENTO)),
            (Some(_), None) => Ok(false),
            (None, _) => Ok(true),
        }
    }

    /// `history` of a `DATABENTO:` symbol: minutes before the boundary from
    /// the cache (buying missing days), newer minutes from the companion,
    /// resampled with the instrument's session. At most
    /// [`databento::lookback_cap`] before `span.to` is served.
    async fn databento_history(
        &self,
        db: &PgPool,
        route: &Route,
        timeframe: Timeframe,
        span: Span,
        now: TimestampMs,
    ) -> ApiResult<Vec<Bar>> {
        let Some(svc) = &self.databento else {
            return Err(ApiError::Unsupported(
                "Databento is not configured on this server".into(),
            ));
        };
        if span.is_empty() {
            return Ok(Vec::new());
        }
        if matches!(timeframe, Timeframe::Seconds(_)) {
            return Err(ApiError::Unsupported(
                "Databento history has 1-minute resolution; pick 1 minute or longer".into(),
            ));
        }
        let aligner = BarAligner::for_instrument(timeframe, &route.instrument);
        let start = aligner
            .bar_time(span.from)
            .unwrap_or(span.from)
            .min(span.from);
        // Overnight sessions open the day before their trading date.
        let first = if timeframe.is_intraday() {
            start
        } else {
            start - DAY
        };
        let cutoff = span.to - databento::lookback_cap(timeframe);
        // A bar opening at or after `cutoff` has all its minutes from here on.
        let from = first.max(cutoff - DAY).max(0);
        let keep_from = span.from.max(cutoff);

        let (range, boundary) = match svc.available(&route.dataset).await {
            Ok(r) => (Some(r), databento::floor_day(r.end.min(now))),
            Err(err) => {
                tracing::warn!(error = %err, dataset = %route.dataset, "Databento range unavailable");
                (None, from)
            }
        };
        let mut minutes = Vec::new();
        let bought = Span::new(from, span.to.min(boundary));
        if let Some(range) = range
            && !bought.is_empty()
        {
            minutes = svc
                .minutes(db, route, bought, range, boundary)
                .await
                .map_err(|err| err.from_provider(DATABENTO))?;
        }
        let tail = Span::new(from.max(boundary), span.to.min(now + 1));
        if let Some(companion) = &route.companion
            && !tail.is_empty()
        {
            match self
                .provider_history(db, companion, Timeframe::Minutes(1), tail, now)
                .await
            {
                Ok(bars) => minutes.extend(bars),
                Err(err) if !minutes.is_empty() => {
                    tracing::debug!(error = %err, "no recent minutes for a Databento symbol");
                }
                Err(err) => return Err(err),
            }
        }
        minutes.sort_by_key(|b| b.time);
        minutes.dedup_by_key(|b| b.time);
        let mut out = resample_session(&minutes, &route.instrument, timeframe);
        out.retain(|b| b.time >= keep_from && b.time < span.to);
        Ok(out)
    }

    async fn provider_history(
        &self,
        db: &PgPool,
        resolved: &Resolved,
        timeframe: Timeframe,
        span: Span,
        now: TimestampMs,
    ) -> ApiResult<Vec<Bar>> {
        if span.is_empty() {
            return Ok(Vec::new());
        }
        let symbol = resolved.source.to_string();
        let tf = timeframe.to_string();
        let grace = cache::grace(resolved.provider.capabilities().realtime);
        let horizon = cache::cacheable_end(timeframe, now, grace);

        let covered = cache::covered(db, &symbol, &tf, span).await?;
        let gaps = cache::coalesce(cache::missing(&covered, span), MAX_GAPS);
        let mut fresh = Vec::new();
        for gap in gaps {
            if gap.from > now {
                continue; // the future has no bars
            }
            let bars = resolved
                .provider
                .history(HistoryRequest {
                    ticker: resolved.source.ticker().to_owned(),
                    timeframe,
                    from: gap.from,
                    to: gap.to,
                })
                .await
                .map_err(|err| ApiError::from(err).from_provider(resolved.provider.id()))?;
            let closed_end = gap.to.min(horizon);
            if gap.from < closed_end {
                let closed: Vec<Bar> = bars
                    .iter()
                    .filter(|b| b.time < closed_end)
                    .copied()
                    .collect();
                cache::store(db, &symbol, &tf, Span::new(gap.from, closed_end), &closed).await?;
            }
            fresh.extend(bars);
        }

        let mut merged: BTreeMap<TimestampMs, Bar> = if covered.is_empty() {
            BTreeMap::new()
        } else {
            cache::load(db, &symbol, &tf, span)
                .await?
                .into_iter()
                .map(|b| (b.time, b))
                .collect()
        };
        for bar in fresh {
            if bar.time >= span.from && bar.time < span.to {
                merged.insert(bar.time, bar);
            }
        }
        Ok(merged.into_values().collect())
    }

    /// The last `limit` bars opening before `to`. The time window starts at
    /// `limit` nominal bar lengths and widens when sessions, weekends or
    /// listing dates leave it short.
    pub async fn last_bars(
        &self,
        db: &PgPool,
        resolved: &Resolved,
        timeframe: Timeframe,
        to: TimestampMs,
        limit: usize,
        now: TimestampMs,
    ) -> ApiResult<Vec<Bar>> {
        let limit_i = i64::try_from(limit).unwrap_or(i64::MAX);
        if let Some(route) = &resolved.databento {
            // One estimated window, widened once at most to the lookback cap:
            // every widening could buy history.
            let cap = databento::lookback_cap(timeframe);
            let est = databento::calendar_ms_per_bar(timeframe, &route.instrument)
                .saturating_mul(limit_i)
                .saturating_mul(5)
                / 4
                + 3 * DAY;
            let len = est.min(cap);
            let mut out = self
                .history(db, resolved, timeframe, Span::new(to - len, to), now)
                .await?;
            if out.len() < limit && len < cap {
                out = self
                    .history(db, resolved, timeframe, Span::new(to - cap, to), now)
                    .await?;
            }
            let excess = out.len().saturating_sub(limit);
            out.drain(..excess);
            return Ok(out);
        }
        let mut len = timeframe.nominal_ms().saturating_mul(limit_i);
        let mut upper = to;
        let mut out: Vec<Bar> = Vec::new();
        for attempt in 0..WIDEN_ATTEMPTS {
            let from = upper.saturating_sub(len).max(0);
            let part = match self
                .history(db, resolved, timeframe, Span::new(from, upper), now)
                .await
            {
                Ok(part) => part,
                // Deeper history may be refused (depth limits); keep what we have.
                Err(err) if attempt > 0 && !out.is_empty() => {
                    tracing::debug!(error = %err, "stopped widening history window");
                    break;
                }
                Err(err) => return Err(err),
            };
            out.splice(0..0, part);
            if out.len() >= limit || from == 0 {
                break;
            }
            upper = from;
            len = len.saturating_mul(WIDEN_FACTOR);
        }
        let excess = out.len().saturating_sub(limit);
        out.drain(..excess);
        Ok(out)
    }
}

impl Gateway {
    /// History that lets a new live aggregator start mid-bar (see [`live`]):
    /// for the [`hub::Seeder`] that [`hub::Subscription::add_timeframe`] gave.
    /// Failures give [`Seed::None`].
    pub async fn seed(
        &self,
        db: &PgPool,
        resolved: &Resolved,
        instrument: &Instrument,
        timeframe: Timeframe,
    ) -> Seed {
        let now = now_ms();
        let fetch = |tf: Timeframe, span: Span| async move {
            match self.history(db, resolved, tf, span, now).await {
                Ok(bars) => Some(bars),
                Err(err) => {
                    tracing::debug!(error = %err, "no seed history for live bars");
                    None
                }
            }
        };
        match LiveBars::seed_kind(timeframe) {
            SeedKind::None => Seed::None,
            SeedKind::Minutes => {
                let Some(start) = BarAligner::for_instrument(timeframe, instrument).bar_time(now)
                else {
                    return Seed::None;
                };
                fetch(Timeframe::Minutes(1), Span::new(start, now + 1))
                    .await
                    .map_or(Seed::None, Seed::Minutes)
            }
            SeedKind::Forming => {
                let from: TimestampMs = now - 2 * cache::max_bar_len(timeframe);
                fetch(timeframe, Span::new(from, now + 1))
                    .await
                    .and_then(|bars| bars.last().copied())
                    .map_or(Seed::None, Seed::Forming)
            }
        }
    }
}

/// Where an exchange symbol switches from Databento to the recent provider:
/// a day after `start` (the provider's history may begin a little later than
/// it promises), moved back to the open of the bar containing it, so no bar
/// is built from two sources.
fn seam(timeframe: Timeframe, instrument: &Instrument, start: TimestampMs) -> TimestampMs {
    let t = start + DAY;
    BarAligner::for_instrument(timeframe, instrument)
        .bar_time(t)
        .unwrap_or(t)
}

fn unknown_symbol_field() -> ApiError {
    ApiError::Validation(vec![FieldError {
        field: "symbol",
        message: "invalid symbol".into(),
    }])
}

impl From<candela_market::Error> for ApiError {
    fn from(err: candela_market::Error) -> Self {
        use candela_market::Error as E;
        match err {
            E::NotFound(_) => Self::UnknownSymbol,
            E::Unsupported(msg) => Self::Unsupported(msg),
            E::Unauthorized => Self::ProviderUnauthorized,
            E::RateLimited => Self::ProviderRateLimited,
            // Messages never contain credentials or signed URLs (crate guarantee).
            other => Self::Provider(other.to_string()),
        }
    }
}
