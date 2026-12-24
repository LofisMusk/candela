//! Market data provider trait and adapters. Used only by `candela-server`.
//!
//! Every adapter normalises provider data to `candela-model` types: UTC
//! milliseconds, `f64` prices and volumes, bars stamped by
//! [`candela_model::BarAligner`]'s conventions. Timeframes a provider lacks
//! are built by the shared [`resample`] module.
//!
//! See `crates/market/AGENTS.md` for the design, status and provider gotchas.

#![forbid(unsafe_code)]

pub mod alpaca;
pub mod binance;
pub mod databento;
pub mod exchange;
pub mod popular;
pub mod yahoo;

mod catalogue;
mod error;
mod health;
mod http;
mod rate_limit;
mod resample;
mod types;
mod ws;

use async_trait::async_trait;
use candela_model::{Bar, Instrument};
use futures_util::stream::BoxStream;

pub use candela_model::{BarBuilder, resample, resample_session};
pub use error::{Error, Result};
pub use rate_limit::{RateLimit, RetryPolicy, TokenBucket};
pub use resample::source_timeframe;
pub use types::{Capabilities, HistoryLimit, HistoryRequest, Realtime, StreamEvent, StreamRequest};

/// Maximum results returned by catalog searches.
const SEARCH_LIMIT: usize = 50;

/// Ranks cached instruments against a query: exact ticker, ticker prefix,
/// ticker substring, then name substring (case-insensitive).
pub(crate) fn search_catalog<'a>(
    catalog: impl IntoIterator<Item = &'a Instrument>,
    query: &str,
) -> Vec<Instrument> {
    let q = query.trim().to_ascii_uppercase();
    if q.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<(u8, &Instrument)> = catalog
        .into_iter()
        .filter_map(|i| {
            let t = i.symbol.ticker().to_ascii_uppercase();
            let rank = if t == q {
                0
            } else if t.starts_with(&q) {
                1
            } else if t.contains(&q) {
                2
            } else if i.name.to_ascii_uppercase().contains(&q) {
                3
            } else {
                return None;
            };
            Some((rank, i))
        })
        .collect();
    hits.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.symbol.ticker().cmp(b.1.symbol.ticker()))
    });
    hits.into_iter()
        .take(SEARCH_LIMIT)
        .map(|(_, i)| i.clone())
        .collect()
}

/// A live stream of market events. WebSocket streams end (or yield an error)
/// when the connection drops; reconnecting is the caller's job. Polling
/// streams (Yahoo) may yield an error for one poll and keep going.
pub type EventStream = BoxStream<'static, Result<StreamEvent>>;

/// A market data provider. One instance per credential set (or one shared
/// instance for keyless providers); rate limits are tracked per instance.
#[async_trait]
pub trait Provider: Send + Sync {
    /// Provider id used as the symbol prefix, e.g. `BINANCE`.
    fn id(&self) -> &'static str;

    /// What this provider supports.
    fn capabilities(&self) -> Capabilities;

    /// Finds instruments matching a free-text query (ticker or name).
    async fn search(&self, query: &str) -> Result<Vec<Instrument>>;

    /// Metadata for one provider ticker (without the `PROVIDER:` prefix).
    async fn instrument(&self, ticker: &str) -> Result<Instrument>;

    /// Bars in `[from, to)`, oldest first, paginated and resampled as needed.
    /// The last bar may still be forming.
    async fn history(&self, req: HistoryRequest) -> Result<Vec<Bar>>;

    /// Opens a real-time stream for the requested tickers.
    async fn subscribe(&self, req: StreamRequest) -> Result<EventStream>;
}
