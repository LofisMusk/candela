//! Request, response and capability types of the provider contract.

use candela_model::{Bar, Quote, Symbol, Tick, Timeframe, TimestampMs};
use serde::{Deserialize, Serialize};

/// How fresh a provider's real-time data is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum Realtime {
    /// Live data.
    Live,
    /// Delayed by roughly this many minutes.
    Delayed {
        /// Typical delay in minutes.
        minutes: u32,
    },
}

/// Intraday history depth limit: bars of timeframes up to `up_to` exist only
/// for the last `max_age_days` days.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryLimit {
    /// Largest timeframe the limit applies to.
    pub up_to: Timeframe,
    /// How far back such bars are available.
    pub max_age_days: u32,
}

/// What a provider supports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    /// Timeframes the provider serves directly. Other timeframes are
    /// resampled from the largest compatible native one.
    pub native_timeframes: Vec<Timeframe>,
    /// Whether the user must supply an API key.
    pub needs_key: bool,
    /// Real-time freshness of `subscribe`.
    pub realtime: Realtime,
    /// Whether `subscribe` can deliver top-of-book quotes.
    pub quotes: bool,
    /// History depth limits, if any (smallest `up_to` first).
    pub history_limits: Vec<HistoryLimit>,
}

/// A history query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryRequest {
    /// Provider ticker, without the `PROVIDER:` prefix.
    pub ticker: String,
    /// Bar interval.
    pub timeframe: Timeframe,
    /// Start (inclusive), UTC ms. A bar containing `from` is included.
    pub from: TimestampMs,
    /// End (exclusive), UTC ms.
    pub to: TimestampMs,
}

/// A real-time subscription.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamRequest {
    /// Provider tickers, without the `PROVIDER:` prefix.
    pub tickers: Vec<String>,
    /// Deliver trades.
    pub trades: bool,
    /// Deliver top-of-book quotes (ignored if the provider has none).
    pub quotes: bool,
    /// Deliver bar updates of this timeframe.
    pub bars: Option<Timeframe>,
}

/// One real-time event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum StreamEvent {
    /// A trade print.
    Trade {
        /// Instrument.
        symbol: Symbol,
        /// The trade.
        tick: Tick,
    },
    /// A top-of-book change.
    Quote {
        /// Instrument.
        symbol: Symbol,
        /// The quote.
        quote: Quote,
    },
    /// A new or updated bar. The same `bar.time` may arrive many times while
    /// the bar forms; the last one wins.
    Bar {
        /// Instrument.
        symbol: Symbol,
        /// Bar interval.
        timeframe: Timeframe,
        /// The bar so far.
        bar: Bar,
        /// `true` once the bar is final.
        closed: bool,
    },
}
