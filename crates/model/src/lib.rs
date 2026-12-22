//! Shared domain types for Candela.
//!
//! These types are part of the wire format between the server and all clients,
//! so changes here are API changes. See `crates/AGENTS.md`.

#![forbid(unsafe_code)]

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

mod align;
mod instrument;
mod resample;
mod session;

pub use align::BarAligner;
pub use instrument::{Instrument, InstrumentKind, Quote, Tick};
pub use resample::{BarBuilder, preview_timeframe, resample, resample_session};
pub use session::{Session, SessionWindow, Timezone};

/// Milliseconds since the Unix epoch, UTC.
pub type TimestampMs = i64;

/// A fully qualified symbol: `PROVIDER:TICKER`, e.g. `BINANCE:BTCUSDT`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Symbol {
    provider: String,
    ticker: String,
}

/// Errors produced when parsing model types from strings.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ParseError {
    /// The symbol is not in `PROVIDER:TICKER` form.
    #[error("invalid symbol `{0}`, expected PROVIDER:TICKER")]
    Symbol(String),
    /// The timeframe string is not recognised.
    #[error("invalid timeframe `{0}`")]
    Timeframe(String),
    /// The session string is not valid (see [`Session`]).
    #[error("invalid session `{0}`")]
    Session(String),
    /// The timezone is not a known IANA name.
    #[error("unknown timezone `{0}`")]
    Timezone(String),
}

impl Symbol {
    /// Creates a symbol from its parts. The provider is upper-cased.
    pub fn new(provider: &str, ticker: &str) -> Result<Self, ParseError> {
        let provider = provider.trim();
        let ticker = ticker.trim();
        if provider.is_empty() || ticker.is_empty() || provider.contains(':') {
            return Err(ParseError::Symbol(format!("{provider}:{ticker}")));
        }
        Ok(Self {
            provider: provider.to_ascii_uppercase(),
            ticker: ticker.to_owned(),
        })
    }

    /// The data provider id, e.g. `BINANCE`.
    pub fn provider(&self) -> &str {
        &self.provider
    }

    /// The provider-specific ticker, e.g. `BTCUSDT`.
    pub fn ticker(&self) -> &str {
        &self.ticker
    }
}

impl fmt::Display for Symbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.provider, self.ticker)
    }
}

impl FromStr for Symbol {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (provider, ticker) = s
            .split_once(':')
            .ok_or_else(|| ParseError::Symbol(s.to_owned()))?;
        Self::new(provider, ticker)
    }
}

impl TryFrom<String> for Symbol {
    type Error = ParseError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<Symbol> for String {
    fn from(value: Symbol) -> Self {
        value.to_string()
    }
}

/// A chart timeframe (bar interval), using Pine Script's notation:
/// `1S`, `30S`, `1`, `5`, `60`, `240`, `1D`, `1W`, `1M`, `3M`, `12M`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Timeframe {
    /// `n` seconds.
    Seconds(u32),
    /// `n` minutes (hours are expressed in minutes, as in Pine: `60`, `240`).
    Minutes(u32),
    /// `n` days.
    Days(u32),
    /// `n` weeks.
    Weeks(u32),
    /// `n` months.
    Months(u32),
}

impl Timeframe {
    /// Nominal duration in milliseconds (months count as 30 days). Use only
    /// for estimates; calendar logic must use exchange sessions.
    pub fn nominal_ms(self) -> i64 {
        const S: i64 = 1_000;
        match self {
            Self::Seconds(n) => i64::from(n) * S,
            Self::Minutes(n) => i64::from(n) * 60 * S,
            Self::Days(n) => i64::from(n) * 86_400 * S,
            Self::Weeks(n) => i64::from(n) * 7 * 86_400 * S,
            Self::Months(n) => i64::from(n) * 30 * 86_400 * S,
        }
    }

    /// Whether this is a seconds or minutes timeframe.
    pub fn is_intraday(self) -> bool {
        matches!(self, Self::Seconds(_) | Self::Minutes(_))
    }

    /// Exact bar length in milliseconds for intraday timeframes, else `None`.
    pub fn intraday_ms(self) -> Option<i64> {
        self.is_intraday().then(|| self.nominal_ms())
    }

    /// Whether bars of `self` can be built by merging consecutive bars of
    /// `base` under [`BarAligner`]'s conventions. Session alignment of
    /// intraday bars still has to be checked against the instrument.
    pub fn can_resample_from(self, base: Timeframe) -> bool {
        use Timeframe::{Days, Months, Weeks};
        match (base, self) {
            (b, t) if b.is_intraday() && t.is_intraday() => t.nominal_ms() % b.nominal_ms() == 0,
            (b, _) if b.is_intraday() => true,
            (Days(b), Days(t)) | (Weeks(b), Weeks(t)) | (Months(b), Months(t)) => t % b == 0,
            (Days(1), Weeks(_) | Months(_)) => true,
            _ => false,
        }
    }
}

impl fmt::Display for Timeframe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Seconds(n) => write!(f, "{n}S"),
            Self::Minutes(n) => write!(f, "{n}"),
            Self::Days(n) => write!(f, "{n}D"),
            Self::Weeks(n) => write!(f, "{n}W"),
            Self::Months(n) => write!(f, "{n}M"),
        }
    }
}

impl FromStr for Timeframe {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || ParseError::Timeframe(s.to_owned());
        let s = s.trim();
        let (digits, unit) = match s.find(|c: char| !c.is_ascii_digit()) {
            Some(i) => (&s[..i], &s[i..]),
            None => (s, ""),
        };
        // Pine allows omitting the multiplier: "D" == "1D".
        let n: u32 = if digits.is_empty() {
            1
        } else {
            digits.parse().map_err(|_| err())?
        };
        if n == 0 {
            return Err(err());
        }
        match unit {
            "" if !digits.is_empty() => Ok(Self::Minutes(n)),
            "S" => Ok(Self::Seconds(n)),
            "D" => Ok(Self::Days(n)),
            "W" => Ok(Self::Weeks(n)),
            "M" => Ok(Self::Months(n)),
            _ => Err(err()),
        }
    }
}

impl TryFrom<String> for Timeframe {
    type Error = ParseError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<Timeframe> for String {
    fn from(value: Timeframe) -> Self {
        value.to_string()
    }
}

/// One OHLCV bar. `time` is the bar's open time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Bar {
    /// Bar open time, UTC milliseconds.
    pub time: TimestampMs,
    /// Open price.
    pub open: f64,
    /// High price.
    pub high: f64,
    /// Low price.
    pub low: f64,
    /// Close price.
    pub close: f64,
    /// Traded volume (units depend on the instrument).
    pub volume: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbol_roundtrip() {
        let s: Symbol = "binance:BTCUSDT".parse().unwrap();
        assert_eq!(s.provider(), "BINANCE");
        assert_eq!(s.ticker(), "BTCUSDT");
        assert_eq!(s.to_string(), "BINANCE:BTCUSDT");
        assert!("BTCUSDT".parse::<Symbol>().is_err());
        assert!(":X".parse::<Symbol>().is_err());
    }

    #[test]
    fn symbol_serde_is_string() {
        let s: Symbol = "YAHOO:ES=F".parse().unwrap();
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(json, "\"YAHOO:ES=F\"");
        let back: Symbol = serde_json::from_str(&json).unwrap();
        assert_eq!(back, s);
        let tf: Timeframe = serde_json::from_str("\"15\"").unwrap();
        assert_eq!(tf, Timeframe::Minutes(15));
    }

    #[test]
    fn timeframe_parse_and_display() {
        for (input, expected) in [
            ("1", Timeframe::Minutes(1)),
            ("240", Timeframe::Minutes(240)),
            ("30S", Timeframe::Seconds(30)),
            ("D", Timeframe::Days(1)),
            ("1W", Timeframe::Weeks(1)),
            ("3M", Timeframe::Months(3)),
        ] {
            let tf: Timeframe = input.parse().unwrap();
            assert_eq!(tf, expected, "{input}");
        }
        assert_eq!(Timeframe::Days(1).to_string(), "1D");
        assert_eq!(Timeframe::Minutes(60).nominal_ms(), 3_600_000);
        for bad in ["", "0", "5X", "-1", "1H"] {
            assert!(bad.parse::<Timeframe>().is_err(), "{bad}");
        }
    }

    #[test]
    fn timeframe_resample_rules() {
        let tf = |s: &str| s.parse::<Timeframe>().unwrap();
        assert!(tf("15").can_resample_from(tf("5")));
        assert!(tf("1").can_resample_from(tf("30S")));
        assert!(!tf("15").can_resample_from(tf("10")));
        assert!(!tf("5").can_resample_from(tf("15")));
        assert!(tf("1D").can_resample_from(tf("30")));
        assert!(tf("1W").can_resample_from(tf("1D")));
        assert!(tf("3M").can_resample_from(tf("1D")));
        assert!(tf("3M").can_resample_from(tf("1M")));
        assert!(!tf("1M").can_resample_from(tf("1W")));
        assert!(!tf("1W").can_resample_from(tf("2D")));
        assert!(!tf("1").can_resample_from(tf("1D")));
        assert_eq!(tf("1D").intraday_ms(), None);
        assert_eq!(tf("5").intraday_ms(), Some(300_000));
    }

    #[test]
    fn instrument_wire_format() {
        let json = r#"{"symbol":"ALPACA:AAPL","name":"Apple Inc.","kind":"stock","exchange":"NASDAQ","currency":"USD","tick_size":0.01,"timezone":"America/New_York","session":"0930-1600:23456"}"#;
        let i: Instrument = serde_json::from_str(json).unwrap();
        assert_eq!(i.kind, InstrumentKind::Stock);
        assert_eq!(i.base_currency, None);
        assert_eq!(serde_json::to_string(&i).unwrap(), json);
        assert!(i.is_open_at(1_764_603_000_000)); // 2025-12-01 15:30Z
        let k: InstrumentKind = serde_json::from_str("\"bond\"").unwrap();
        assert_eq!(k, InstrumentKind::Other);
    }
}
