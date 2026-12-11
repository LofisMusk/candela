//! Built-in script library: popular indicators and example strategies written by us in
//! Pine v6.
//!
//! The sources live in `crates/pine/library/*.pine` and are compiled into the binary, so
//! every platform offers the same list. They use only the public Pine reference and our own
//! formulas (see `candela-ta`); none is copied from TradingView or GPL code. Golden tests
//! (`tests/library.rs`) compare their outputs with `candela-ta` directly.

/// One built-in script: an indicator, or an example strategy (category `"Strategies"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuiltinScript {
    /// Stable identifier (used by hosts to store "which built-in" and to look the source up).
    pub id: &'static str,
    /// Display title (the script's `indicator()` or `strategy()` title).
    pub title: &'static str,
    /// Short title (the script's `shorttitle`).
    pub short_title: &'static str,
    /// Category for the indicators dialog; strategies use `"Strategies"`.
    pub category: &'static str,
    /// Pine v6 source.
    pub source: &'static str,
}

macro_rules! script {
    ($id:literal, $title:literal, $short:literal, $cat:expr) => {
        BuiltinScript {
            id: $id,
            title: $title,
            short_title: $short,
            category: $cat,
            source: include_str!(concat!("../library/", $id, ".pine")),
        }
    };
}

const MA: &str = "Moving averages";
const BANDS: &str = "Bands and channels";
const OSC: &str = "Oscillators";
const VOL: &str = "Volume";
const VOLA: &str = "Volatility";
const TREND: &str = "Trend";
const STRAT: &str = "Strategies";

static SCRIPTS: [BuiltinScript; 19] = [
    script!("sma", "Simple Moving Average", "SMA", MA),
    script!("ema", "Exponential Moving Average", "EMA", MA),
    script!("wma", "Weighted Moving Average", "WMA", MA),
    script!("vwap", "Volume Weighted Average Price", "VWAP", MA),
    script!("bb", "Bollinger Bands", "BB", BANDS),
    script!("donchian", "Donchian Channels", "DC", BANDS),
    script!("keltner", "Keltner Channels", "KC", BANDS),
    script!("rsi", "Relative Strength Index", "RSI", OSC),
    script!("macd", "MACD", "MACD", OSC),
    script!("stoch", "Stochastic", "Stoch", OSC),
    script!("cci", "Commodity Channel Index", "CCI", OSC),
    script!("volume", "Volume", "Vol", VOL),
    script!("obv", "On Balance Volume", "OBV", VOL),
    script!("atr", "Average True Range", "ATR", VOLA),
    script!("supertrend", "Supertrend", "Supertrend", TREND),
    script!("dmi", "Directional Movement Index", "DMI", TREND),
    script!("ma_cross", "MA Cross Strategy", "MA Cross", STRAT),
    script!(
        "rsi_reversion",
        "RSI Mean Reversion Strategy",
        "RSI MR",
        STRAT
    ),
    script!("breakout", "Channel Breakout Strategy", "Breakout", STRAT),
];

/// All built-in scripts, grouped by category (indicators first, then strategies).
pub fn builtin_scripts() -> &'static [BuiltinScript] {
    &SCRIPTS
}

/// The built-in script with `id`.
pub fn builtin_script(id: &str) -> Option<&'static BuiltinScript> {
    SCRIPTS.iter().find(|s| s.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_builtin_compiles_and_matches_its_metadata() {
        let mut ids = std::collections::HashSet::new();
        for s in builtin_scripts() {
            assert!(ids.insert(s.id), "duplicate id {}", s.id);
            let program = match crate::compile(s.source) {
                Ok(p) => p,
                Err(d) => panic!("{}: {d:?}", s.id),
            };
            assert_eq!(program.info().title, s.title, "{}", s.id);
            assert_eq!(program.info().shorttitle, s.short_title, "{}", s.id);
        }
        assert_eq!(
            builtin_script("rsi").map(|s| s.title),
            Some("Relative Strength Index")
        );
        assert!(builtin_script("nope").is_none());
    }
}
