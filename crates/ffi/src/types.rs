//! Plain records shared by the modules.

use candela_client::{Realtime, SymbolInfo, User};
use candela_model::{Bar, Instrument, InstrumentKind, Symbol, Timeframe};

use crate::{FfiError, FfiResult};

/// The signed-in user.
#[derive(Debug, Clone, uniffi::Record)]
pub struct UserInfo {
    /// Id.
    pub id: String,
    /// Email address.
    pub email: String,
    /// Username.
    pub username: String,
    /// Whether the email address is verified.
    pub email_verified: bool,
    /// `false` for accounts made with a passkey only.
    pub has_password: bool,
}

impl From<User> for UserInfo {
    fn from(u: User) -> Self {
        Self {
            id: u.id,
            email: u.email,
            username: u.username,
            email_verified: u.email_verified,
            has_password: u.has_password,
        }
    }
}

/// One OHLCV bar; `time` is its open time (UTC ms).
#[derive(Debug, Clone, Copy, uniffi::Record)]
pub struct BarData {
    /// Open time, UTC ms.
    pub time: i64,
    /// Open.
    pub open: f64,
    /// High.
    pub high: f64,
    /// Low.
    pub low: f64,
    /// Close.
    pub close: f64,
    /// Volume.
    pub volume: f64,
}

impl From<Bar> for BarData {
    fn from(b: Bar) -> Self {
        Self {
            time: b.time,
            open: b.open,
            high: b.high,
            low: b.low,
            close: b.close,
            volume: b.volume,
        }
    }
}

/// What kind of market an instrument trades on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AssetKind {
    /// A share.
    Stock,
    /// An ETF or other fund.
    Fund,
    /// An index.
    Index,
    /// A futures contract.
    Futures,
    /// A currency pair.
    Forex,
    /// A crypto pair (spot or perpetual).
    Crypto,
    /// Anything else.
    Other,
}

impl From<InstrumentKind> for AssetKind {
    fn from(k: InstrumentKind) -> Self {
        match k {
            InstrumentKind::Stock => Self::Stock,
            InstrumentKind::Fund => Self::Fund,
            InstrumentKind::Index => Self::Index,
            InstrumentKind::Futures => Self::Futures,
            InstrumentKind::Forex => Self::Forex,
            InstrumentKind::Crypto | InstrumentKind::Perpetual => Self::Crypto,
            _ => Self::Other,
        }
    }
}

/// A tradable instrument (search results, symbol details).
#[derive(Debug, Clone, uniffi::Record)]
pub struct InstrumentInfo {
    /// `PROVIDER:TICKER` or `EXCHANGE:TICKER`.
    pub symbol: String,
    /// The ticker alone.
    pub ticker: String,
    /// Full name.
    pub name: String,
    /// Kind of market.
    pub kind: AssetKind,
    /// Exchange shown to people.
    pub exchange: String,
    /// Quote currency.
    pub currency: String,
    /// Smallest price step.
    pub tick_size: f64,
    /// Decimals to show prices with (from the tick size).
    pub price_decimals: u32,
    /// IANA time zone of the exchange.
    pub timezone: String,
}

impl From<Instrument> for InstrumentInfo {
    fn from(i: Instrument) -> Self {
        Self {
            ticker: i.symbol.ticker().to_owned(),
            symbol: i.symbol.to_string(),
            name: i.name,
            kind: i.kind.into(),
            exchange: i.exchange,
            currency: i.currency,
            price_decimals: decimals_for_tick(i.tick_size),
            tick_size: i.tick_size,
            timezone: i.timezone.name().to_owned(),
        }
    }
}

/// A resolved symbol: the instrument plus where its data comes from.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SymbolDetails {
    /// The instrument.
    pub instrument: InstrumentInfo,
    /// The provider symbol that serves recent bars and live updates.
    pub source: String,
    /// `None` = live; else the delay in minutes.
    pub delay_minutes: Option<u32>,
}

impl From<SymbolInfo> for SymbolDetails {
    fn from(s: SymbolInfo) -> Self {
        Self {
            instrument: s.instrument.into(),
            source: s.source.to_string(),
            delay_minutes: match s.realtime {
                Realtime::Live => None,
                Realtime::Delayed { minutes } => Some(minutes),
            },
        }
    }
}

/// Decimals that show every multiple of `tick` (0.01 → 2, 0.25 → 2, 1 → 0), at most 10.
pub fn decimals_for_tick(tick: f64) -> u32 {
    if !(tick.is_finite() && tick > 0.0) {
        return 2;
    }
    let mut decimals = 0;
    let mut scaled = tick;
    while decimals < 10 && (scaled - scaled.round()).abs() > 1e-9 * scaled.max(1.0) {
        scaled *= 10.0;
        decimals += 1;
    }
    decimals
}

pub(crate) fn parse_symbol(symbol: &str) -> FfiResult<Symbol> {
    symbol
        .trim()
        .parse()
        .map_err(|_| FfiError::invalid(format!("“{symbol}” is not a symbol")))
}

pub(crate) fn parse_timeframe(timeframe: &str) -> FfiResult<Timeframe> {
    timeframe
        .trim()
        .parse()
        .map_err(|_| FfiError::invalid(format!("“{timeframe}” is not a timeframe")))
}

/// Decimals for prices with this tick size (as in [`InstrumentInfo::price_decimals`]).
#[uniffi::export]
pub fn price_decimals(tick_size: f64) -> u32 {
    decimals_for_tick(tick_size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimals_follow_the_tick() {
        assert_eq!(decimals_for_tick(0.01), 2);
        assert_eq!(decimals_for_tick(0.25), 2);
        assert_eq!(decimals_for_tick(1.0), 0);
        assert_eq!(decimals_for_tick(0.00001), 5);
        assert_eq!(decimals_for_tick(0.5), 1);
        assert_eq!(decimals_for_tick(0.0), 2);
    }
}
