//! Instrument metadata and real-time trade/quote types.

use serde::{Deserialize, Serialize};

use crate::{Session, Symbol, TimestampMs, Timezone};

/// What kind of market an instrument trades in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstrumentKind {
    /// A company share.
    Stock,
    /// An exchange-traded fund or other fund.
    Fund,
    /// A market index (not directly tradable).
    Index,
    /// A dated futures contract, or a continuous futures series.
    Futures,
    /// A currency pair.
    Forex,
    /// A crypto spot pair.
    Crypto,
    /// A crypto perpetual swap (no expiry).
    Perpetual,
    /// Anything else. Unknown kinds from newer servers deserialise to this.
    #[serde(other)]
    Other,
}

/// Static metadata of a tradable or chartable instrument.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Instrument {
    /// Fully qualified symbol, e.g. `BINANCE:BTCUSDT`.
    pub symbol: Symbol,
    /// Human-readable description, e.g. `Apple Inc.`.
    pub name: String,
    /// Market type.
    pub kind: InstrumentKind,
    /// Listing exchange or venue as shown to users, e.g. `NASDAQ`, `CME`.
    pub exchange: String,
    /// Currency the price is quoted in, e.g. `USD`, `USDT`.
    pub currency: String,
    /// Base asset for pairs (crypto, forex), e.g. `BTC` in `BTCUSDT`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_currency: Option<String>,
    /// Minimum price increment. Some providers only report a precision, in
    /// which case this is `10^-precision` and may be finer than the real tick.
    pub tick_size: f64,
    /// Exchange timezone, used for session and calendar logic.
    pub timezone: Timezone,
    /// Regular trading hours in `timezone`.
    pub session: Session,
}

impl Instrument {
    /// Whether the instrument is in its regular session at instant `t`.
    pub fn is_open_at(&self, t: TimestampMs) -> bool {
        self.session.contains(self.timezone, t)
    }
}

/// One trade (last-sale print).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Tick {
    /// Trade time, UTC milliseconds.
    pub time: TimestampMs,
    /// Trade price.
    pub price: f64,
    /// Traded quantity (0 when the provider does not report it).
    pub size: f64,
}

/// Top of the order book.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Quote {
    /// Quote time, UTC milliseconds (receive time if the provider omits it).
    pub time: TimestampMs,
    /// Best bid price.
    pub bid: f64,
    /// Quantity at the best bid.
    pub bid_size: f64,
    /// Best ask price.
    pub ask: f64,
    /// Quantity at the best ask.
    pub ask_size: f64,
}
