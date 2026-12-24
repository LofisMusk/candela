//! History and symbol endpoints: `/api/v1/bars`, `/api/v1/symbols*`.

use std::time::Duration;

use axum::{Json, extract::State};
use candela_market::{
    Provider, Realtime,
    exchange::ExchangeSymbol,
    popular::{self, PopularSymbol},
};
use candela_model::{Bar, Instrument, Symbol, Timeframe, TimestampMs};
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::{
    cache::Span,
    providers::{self, PROVIDERS},
    schema::{BarSchema, InstrumentSchema, PopularSymbolSchema, RealtimeSchema},
};
use crate::{
    AppState,
    auth::AuthUser,
    error::{ApiError, ApiResult, FieldError, Problem},
    extract::ApiQuery,
};

/// Default `limit` of `/bars`.
pub const DEFAULT_LIMIT: usize = 1_000;
/// Largest `limit` of `/bars`.
pub const MAX_LIMIT: usize = 5_000;
/// Largest `[from, to)` span of `/bars`, in nominal bars.
pub const MAX_SPAN_BARS: i64 = 50_000;
/// Search results returned at most.
const SEARCH_LIMIT: usize = 50;
/// Per-provider time budget of a search.
const SEARCH_TIMEOUT: Duration = Duration::from_secs(8);

pub(crate) fn now_ms() -> TimestampMs {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct BarsQuery {
    /// `PROVIDER:TICKER`, e.g. `BINANCE:BTCUSDT`.
    #[param(example = "BINANCE:BTCUSDT")]
    pub symbol: String,
    /// Pine notation: `1S`, `1`, `5`, `60`, `240`, `1D`, `1W`, `1M`.
    #[param(example = "60")]
    pub timeframe: String,
    /// Start (inclusive), UTC ms: bars opening at or after it. Omit to get the
    /// last `limit` bars before `to`.
    pub from: Option<i64>,
    /// End (exclusive), UTC ms. Default: now (includes the forming bar).
    pub to: Option<i64>,
    /// At most this many bars, the most recent ones. Default 1000, max 5000.
    pub limit: Option<usize>,
}

/// Bars of one symbol and timeframe.
#[derive(Debug, Serialize, ToSchema)]
pub struct BarsResponse {
    /// The symbol as requested.
    #[schema(example = "ALPACA:AAPL")]
    pub symbol: String,
    /// Where the data comes from; differs from `symbol` on fallback (e.g.
    /// `YAHOO:AAPL` when the user has no Alpaca keys).
    #[schema(example = "YAHOO:AAPL")]
    pub source: String,
    #[schema(example = "60")]
    pub timeframe: String,
    /// Oldest first. The last bar may still be forming.
    #[schema(value_type = Vec<BarSchema>)]
    pub bars: Vec<Bar>,
}

fn field(field: &'static str, message: impl Into<String>) -> FieldError {
    FieldError {
        field,
        message: message.into(),
    }
}

fn parse_symbol(raw: &str, errors: &mut Vec<FieldError>) -> Option<Symbol> {
    match raw.parse::<Symbol>() {
        Ok(s) => Some(s),
        Err(_) => {
            errors.push(field(
                "symbol",
                "expected PROVIDER:TICKER, e.g. BINANCE:BTCUSDT",
            ));
            None
        }
    }
}

fn parse_timeframe(raw: &str, errors: &mut Vec<FieldError>) -> Option<Timeframe> {
    match raw.parse::<Timeframe>() {
        Ok(tf) => Some(tf),
        Err(_) => {
            errors.push(field(
                "timeframe",
                "expected Pine notation, e.g. 1, 60, 1D, 1W",
            ));
            None
        }
    }
}

/// Historical bars, served from the shared cache where possible.
///
/// Without `from`, returns the last `limit` bars before `to` (page backwards
/// by passing the oldest bar's `time` as the next `to`). With `from`, returns
/// the bars opening in `[from, to)`, at most `limit` (the most recent ones).
#[utoipa::path(get, path = "/api/v1/bars", tag = "market", operation_id = "get_bars",
    security(("bearer" = [])),
    params(BarsQuery),
    responses(
        (status = 200, description = "Bars, oldest first", body = BarsResponse),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`provider_unauthorized`: the provider rejected the user's key", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`unknown_symbol`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed` or `unsupported`", body = Problem, content_type = "application/problem+json"),
        (status = 402, description = "`databento_budget_exceeded`: buying this history from Databento would exceed the server's monthly budget", body = Problem, content_type = "application/problem+json"),
        (status = 502, description = "`provider_error`", body = Problem, content_type = "application/problem+json"),
        (status = 503, description = "`provider_rate_limited` (with `Retry-After`)", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn bars(
    State(state): State<AppState>,
    user: AuthUser,
    ApiQuery(q): ApiQuery<BarsQuery>,
) -> ApiResult<Json<BarsResponse>> {
    let now = now_ms();
    let mut errors = Vec::new();
    let symbol = parse_symbol(&q.symbol, &mut errors);
    let timeframe = parse_timeframe(&q.timeframe, &mut errors);
    let to = q.to.unwrap_or(now + 1);
    if q.limit.is_some_and(|l| l == 0 || l > MAX_LIMIT) {
        errors.push(field("limit", format!("must be between 1 and {MAX_LIMIT}")));
    }
    if let Some(from) = q.from {
        if from >= to {
            errors.push(field("from", "must be before `to`"));
        } else if let Some(tf) = timeframe
            && (to - from) / tf.nominal_ms() > MAX_SPAN_BARS
        {
            errors.push(field(
                "from",
                format!(
                    "range too large: at most {MAX_SPAN_BARS} bars per request; page with `limit`"
                ),
            ));
        }
    }
    let (Some(symbol), Some(timeframe)) = (symbol, timeframe) else {
        return Err(ApiError::Validation(errors));
    };
    if !errors.is_empty() {
        return Err(ApiError::Validation(errors));
    }

    let resolved = state
        .market
        .resolve(&state.db, user.user_id, &symbol)
        .await?;
    let bars = match q.from {
        Some(from) => {
            let mut bars = state
                .market
                .history(&state.db, &resolved, timeframe, Span::new(from, to), now)
                .await?;
            if let Some(limit) = q.limit {
                let excess = bars.len().saturating_sub(limit);
                bars.drain(..excess);
            }
            bars
        }
        None => {
            let limit = q.limit.unwrap_or(DEFAULT_LIMIT);
            state
                .market
                .last_bars(&state.db, &resolved, timeframe, to, limit, now)
                .await?
        }
    };
    Ok(Json(BarsResponse {
        symbol: symbol.to_string(),
        source: resolved.source.to_string(),
        timeframe: timeframe.to_string(),
        bars,
    }))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SearchQuery {
    /// Ticker or name, e.g. `btc` or `apple`.
    #[param(example = "AAPL")]
    pub q: String,
    /// Search only this provider, e.g. `BINANCE`.
    pub provider: Option<String>,
}

/// Find symbols across the providers available to the caller.
///
/// Searches Binance and Yahoo, plus Alpaca when the user stored Alpaca keys,
/// plus Databento's catalog (CME futures, US equities) when the server has a
/// Databento key. Exchange symbols come first (`CME:NQ1!`, `NASDAQ:AAPL`: one
/// per market, merged from those providers), then each provider's own
/// symbols. Within both groups exact ticker matches come first, then
/// providers in this order: Binance, Alpaca, Yahoo, Databento. Providers that
/// fail or time out are skipped. With `provider`, only that provider's own
/// symbols.
#[utoipa::path(get, path = "/api/v1/symbols", tag = "market", operation_id = "search_symbols",
    security(("bearer" = [])),
    params(SearchQuery),
    responses(
        (status = 200, description = "Up to 50 instruments", body = [InstrumentSchema]),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`", body = Problem, content_type = "application/problem+json"),
        (status = 502, description = "`provider_error`: every provider failed", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn search(
    State(state): State<AppState>,
    user: AuthUser,
    ApiQuery(q): ApiQuery<SearchQuery>,
) -> ApiResult<Json<Vec<Instrument>>> {
    let query = q.q.trim();
    if query.is_empty() || query.len() > 64 {
        return Err(ApiError::Validation(vec![field(
            "q",
            "must be 1–64 characters",
        )]));
    }
    let only = match q.provider.as_deref() {
        Some(p) => Some(
            providers::info(p)
                .filter(|p| p.purpose == providers::Purpose::MarketData)
                .ok_or_else(|| ApiError::Validation(vec![field("provider", "unknown provider")]))?
                .id,
        ),
        None => None,
    };

    let mut targets: Vec<std::sync::Arc<dyn Provider>> = Vec::new();
    for info in PROVIDERS
        .iter()
        .filter(|p| p.purpose == providers::Purpose::MarketData)
        .filter(|p| p.available && p.id != providers::DATABENTO && only.is_none_or(|o| o == p.id))
    {
        let instance = if info.requires_keys {
            state
                .market
                .keyed_provider(&state.db, user.user_id, info.id)
                .await?
        } else {
            state.market.resolve_shared(info.id)
        };
        targets.extend(instance);
    }

    let results = join_all(targets.iter().map(|p| async move {
        match tokio::time::timeout(SEARCH_TIMEOUT, p.search(query)).await {
            Ok(Ok(hits)) => Ok(hits),
            Ok(Err(err)) => Err(err.to_string()),
            Err(_) => Err("timed out".to_owned()),
        }
    }))
    .await;

    let databento = match &state.market.databento {
        Some(svc) if only.is_none_or(|o| o == providers::DATABENTO) => {
            match tokio::time::timeout(SEARCH_TIMEOUT, databento_search(svc, query)).await {
                Ok(hits) => hits,
                Err(_) => {
                    tracing::warn!("Databento symbol check timed out");
                    Vec::new()
                }
            }
        }
        _ => Vec::new(),
    };

    let mut hits = Vec::new();
    let mut failures = 0;
    for (provider, result) in targets.iter().zip(results) {
        match result {
            Ok(list) => hits.extend(list),
            Err(err) => {
                failures += 1;
                tracing::warn!(provider = provider.id(), error = %err, "symbol search failed");
            }
        }
    }
    if hits.is_empty() && databento.is_empty() && failures > 0 && failures == targets.len() {
        return Err(ApiError::Provider("every provider failed".into()));
    }
    hits.extend(databento);
    // Stable: keeps each provider's ranking within the two groups.
    hits.sort_by_key(|i| !i.symbol.ticker().eq_ignore_ascii_case(query));
    let mut out = if only.is_none() {
        exchange_hits(query, &hits, state.market.databento.is_some())
    } else {
        Vec::new()
    };
    out.extend(hits);
    out.truncate(SEARCH_LIMIT);
    Ok(Json(out))
}

/// Popular symbols, to suggest before a search has answered.
///
/// A fixed list, best known first; the first dozen mixes futures, stocks,
/// coins, currencies and funds. Every symbol is one that the search returns
/// and that opens without the user's own keys. Read it once and keep it.
#[utoipa::path(get, path = "/api/v1/symbols/popular", tag = "market", operation_id = "list_popular_symbols",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Popular symbols, best known first", body = [PopularSymbolSchema]),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn popular(_user: AuthUser) -> Json<&'static [PopularSymbol]> {
    Json(popular::popular())
}

/// One exchange symbol per market found by the query or the providers' hits,
/// exact matches (`NQ1!` or `NQ` for `NQ1!`, `AAPL`) first. Second and later
/// futures months are offered only with Databento (they have no Yahoo series).
fn exchange_hits(query: &str, hits: &[Instrument], databento: bool) -> Vec<Instrument> {
    let mut out: Vec<Instrument> = Vec::new();
    let mut push = |instrument: Instrument| {
        if !out.iter().any(|i| i.symbol == instrument.symbol) {
            out.push(instrument);
        }
    };
    for ex in ExchangeSymbol::search_futures(query) {
        if let Some(i) = ex.future_instrument() {
            push(i);
        }
    }
    for hit in hits {
        if let Some(ex) = ExchangeSymbol::of_instrument(hit) {
            push(
                ex.future_instrument()
                    .unwrap_or_else(|| ex.adopt(hit.clone())),
            );
        }
    }
    out.retain(|i| {
        databento || !matches!(ExchangeSymbol::parse(&i.symbol), Ok(ExchangeSymbol::Future { rank, .. }) if rank > 1)
    });
    let exact = |i: &Instrument| {
        let t = i.symbol.ticker();
        t.eq_ignore_ascii_case(query)
            || t.strip_suffix("1!")
                .is_some_and(|root| root.eq_ignore_ascii_case(query))
    };
    out.sort_by_key(|i| !exact(i));
    out
}

/// Databento catalog hits: futures from the static catalog, a stock ticker
/// only after Databento's (free) symbology confirmed it.
async fn databento_search(svc: &super::Databento, query: &str) -> Vec<Instrument> {
    let mut out = Vec::new();
    for ticker in candela_market::databento::catalog::search(query) {
        if let Some(t) = ticker.equity() {
            match svc.equity_exists(t, now_ms()).await {
                Ok(true) => {}
                Ok(false) => continue,
                Err(err) => {
                    tracing::warn!(error = %err, "Databento symbol check failed");
                    continue;
                }
            }
        }
        out.push(ticker.instrument());
    }
    out
}

/// Month-to-date Databento spend (admins only).
///
/// Admins are the usernames in `CANDELA_ADMINS`. Works with Databento off too
/// (`enabled: false`, nothing spent).
#[utoipa::path(get, path = "/api/v1/admin/databento", tag = "market", operation_id = "get_databento_usage",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Spend this month", body = super::databento::DatabentoUsage),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 403, description = "`forbidden`: not an admin", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn databento_usage(
    State(state): State<AppState>,
    user: AuthUser,
) -> ApiResult<Json<super::databento::DatabentoUsage>> {
    let username = sqlx::query_scalar!(
        "SELECT username FROM users WHERE id = $1 AND email_verified_at IS NOT NULL",
        user.user_id
    )
    .fetch_optional(&state.db)
    .await?;
    let admin = username.is_some_and(|u| state.config.admins.contains(&u.to_lowercase()));
    if !admin {
        return Err(ApiError::Forbidden);
    }
    let usage = match &state.market.databento {
        Some(svc) => svc.usage(&state.db).await?,
        None => super::databento::usage(&state.db, None).await?,
    };
    Ok(Json(usage))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ResolveQuery {
    /// `PROVIDER:TICKER`.
    #[param(example = "ALPACA:AAPL")]
    pub symbol: String,
}

/// A symbol's metadata and where its data comes from.
#[derive(Debug, Serialize, ToSchema)]
pub struct SymbolInfo {
    /// The symbol as requested.
    #[schema(example = "ALPACA:AAPL")]
    pub symbol: String,
    /// The data source (differs from `symbol` on fallback).
    #[schema(example = "ALPACA:AAPL")]
    pub source: String,
    /// Freshness of real-time data from `source`.
    #[schema(value_type = RealtimeSchema)]
    pub realtime: Realtime,
    /// Metadata from `source` (its `symbol` is the source symbol), except for
    /// exchange symbols (`CME:NQ1!`): their own name, exchange and symbol.
    #[schema(value_type = InstrumentSchema)]
    pub instrument: Instrument,
}

/// Metadata of one symbol (name, tick size, timezone, session, data source).
#[utoipa::path(get, path = "/api/v1/symbols/resolve", tag = "market", operation_id = "resolve_symbol",
    security(("bearer" = [])),
    params(ResolveQuery),
    responses(
        (status = 200, description = "Instrument metadata", body = SymbolInfo),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "`unknown_symbol`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`", body = Problem, content_type = "application/problem+json"),
        (status = 502, description = "`provider_error`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn resolve(
    State(state): State<AppState>,
    user: AuthUser,
    ApiQuery(q): ApiQuery<ResolveQuery>,
) -> ApiResult<Json<SymbolInfo>> {
    let mut errors = Vec::new();
    let Some(symbol) = parse_symbol(&q.symbol, &mut errors) else {
        return Err(ApiError::Validation(errors));
    };
    let resolved = state
        .market
        .resolve(&state.db, user.user_id, &symbol)
        .await?;
    let instrument = state.market.instrument(&resolved).await?;
    Ok(Json(SymbolInfo {
        symbol: symbol.to_string(),
        source: resolved.source.to_string(),
        realtime: resolved.provider.capabilities().realtime,
        instrument,
    }))
}
