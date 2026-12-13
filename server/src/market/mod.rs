//! Market-data gateway: users' provider keys, bar history with a PostgreSQL
//! cache, symbol search and real-time fan-out (see `ws.rs` for the socket).
//!
//! Apps never talk to providers. A symbol `PROVIDER:TICKER` is resolved to a
//! provider instance: the shared one for keyless providers, the user's own for
//! keyed ones. A user without Alpaca keys asking for `ALPACA:X` is served
//! Yahoo's `X` instead (best-effort fallback); responses name the `source`.
//! Cached bars are keyed by the source symbol, so users who fall back to Yahoo
//! never read Alpaca data fetched with someone else's key.

pub mod cache;
pub mod credentials;
pub mod crypto;
mod handlers;
pub mod hub;
pub mod live;
pub mod providers;
pub mod schema;

use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, PoisonError},
};

use axum::{
    Router,
    routing::{get, put},
};
use candela_market::{HistoryRequest, Provider};
use candela_model::{Bar, BarAligner, Instrument, Symbol, Timeframe, TimestampMs};
use sqlx::PgPool;
use uuid::Uuid;

pub use handlers::*;

use self::{
    cache::Span,
    crypto::SecretBox,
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
        .route("/symbols/resolve", get(handlers::resolve))
}

/// A symbol mapped to the provider instance that serves it.
#[derive(Clone)]
pub struct Resolved {
    /// The symbol the data comes from (differs from the request on fallback).
    pub source: Symbol,
    pub provider: Arc<dyn Provider>,
    pub owner: Owner,
}

type KeyedCache = HashMap<(Uuid, &'static str), Option<Arc<dyn Provider>>>;

/// Provider instances, credentials and the real-time hub.
pub struct Gateway {
    providers: Arc<dyn ProviderFactory>,
    secrets: SecretBox,
    /// Per-user instances of keyed providers (`None`: the user has no key).
    keyed: Mutex<KeyedCache>,
    pub hub: Hub,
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
        }
    }

    pub fn secrets(&self) -> &SecretBox {
        &self.secrets
    }

    /// Forgets a user's cached instance and ends their streams after their
    /// keys changed.
    pub fn invalidate(&self, user: Uuid, provider: &'static str) {
        self.keyed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&(user, provider));
        self.hub.close_user(user, provider);
    }

    /// The user's own instance of a keyed provider, if they stored keys.
    pub async fn keyed_provider(
        &self,
        db: &PgPool,
        user: Uuid,
        provider: &'static str,
    ) -> ApiResult<Option<Arc<dyn Provider>>> {
        if let Some(hit) = self
            .keyed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&(user, provider))
        {
            return Ok(hit.clone());
        }
        let instance = credentials::load(db, &self.secrets, user, provider)
            .await?
            .and_then(|(creds, env)| self.providers.keyed(provider, &creds, env));
        self.keyed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert((user, provider), instance.clone());
        Ok(instance)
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
                })
            }
            ALPACA => match self.keyed_provider(db, user, ALPACA).await? {
                Some(provider) => Ok(Resolved {
                    source: symbol.clone(),
                    provider,
                    owner: Owner::User(user),
                }),
                None => {
                    let ticker = providers::alpaca_to_yahoo(symbol.ticker());
                    let source = Symbol::new(YAHOO, &ticker).map_err(|_| unknown_symbol_field())?;
                    Ok(Resolved {
                        source,
                        provider: self.shared(YAHOO)?,
                        owner: Owner::Shared,
                    })
                }
            },
            COINBASE => Err(ApiError::Validation(vec![FieldError {
                field: "symbol",
                message: "the Coinbase provider is not available yet".into(),
            }])),
            other => Err(ApiError::Validation(vec![FieldError {
                field: "symbol",
                message: format!("unknown provider `{other}` (expected BINANCE, ALPACA or YAHOO)"),
            }])),
        }
    }

    /// Bars of `resolved` opening in `span`, oldest first: cached closed bars
    /// plus whatever the cache lacks, fetched from the provider. Newly fetched
    /// closed bars are cached.
    pub async fn history(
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
                .await?;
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
    /// call after [`hub::Subscription::add_timeframe`] returned `true`.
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
