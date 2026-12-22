//! Technical analysis functions backing Pine's `ta.*` namespace.
//!
//! See `crates/AGENTS.md` for the design and current status.
//!
//! # Design
//!
//! Every indicator is an incremental state struct implementing [`Indicator`]:
//!
//! * [`Indicator::update`] feeds a **confirmed** bar and commits it to the state.
//! * [`Indicator::peek`] evaluates an **unconfirmed** (realtime) bar without touching the
//!   state, so a Pine runtime can recalculate the last bar on every tick and only call
//!   `update` when the bar closes. [`Indicator::step`] wraps both behind a `confirmed` flag.
//!
//! The batch functions (`sma(&[f64], len) -> Vec<f64>`, ...) simply run the incremental
//! state over a slice, so batch and streaming results are identical by construction.
//!
//! # `na` semantics
//!
//! `na` is `f64::NAN`. Warm-up bars return `NaN`. What a `NaN` input does follows the
//! remarks of Pine's reference manual:
//!
//! * `sma, wma, hma, vwma, variance, stdev, bb, dev, median, correlation, cog, cci, mfi`
//!   skip `NaN` bars: they work on the last `len` *valid* values (and repeat their last
//!   result on a `NaN` bar);
//! * `highest, lowest, highestbars, lowestbars, stoch, wpr, rising, falling` look at the
//!   last `len` *bars* and ignore the `NaN` ones among them;
//! * `alma, linreg, swma, change, mom, roc, percentrank` return `NaN` while a `NaN` is in
//!   the window.
//!
//! Recursive indicators (`ema`, `rma`, `cum`, ...) return `NaN` for a `NaN` input and leave
//! their state untouched, so they resume once valid data returns.
//!
//! Lengths of `0` are clamped to `1`; the Pine front-end is expected to reject them with a
//! proper script error before calling in here.

#![forbid(unsafe_code)]

pub mod charttypes;
pub mod extra;
mod indicator;
pub mod logic;
pub mod ma;
pub mod osc;
pub mod pivots;
pub mod stats;
pub mod trend;
pub mod vol;

pub use extra::{
    Alma, Cog, Correlation, Dev, HighestBars, Linreg, LowestBars, Median, PercentRank, Swma, Tsi,
    alma, cog, correlation, dev, highestbars, linreg, lowestbars, median, percentrank, swma, tsi,
};
pub use indicator::{Indicator, run, run2, run3, run4};
pub use logic::{
    BarsSince, Cross, CrossKind, Falling, Pivot, Rising, ValueWhen, barssince, cross, crossover,
    crossunder, falling, pivothigh, pivotlow, rising, valuewhen,
};
pub use ma::{Ema, Hma, Rma, Sma, Vwma, Wma, ema, hma, rma, sma, vwma, wma};
pub use osc::{
    Cci, Macd, MacdOut, Mfi, Mom, Roc, Rsi, Stoch, Wpr, cci, macd, mfi, mom, roc, rsi, stoch, wpr,
};
pub use pivots::{
    PivotLevels, PivotPeriod, PivotPeriods, PivotPoints, PivotType, pivot_levels,
    pivot_point_levels,
};
pub use stats::{
    Change, Cum, Highest, Lowest, Stdev, Variance, change, cum, highest, lowest, stdev, variance,
};
pub use trend::{
    Dmi, DmiOut, Obv, Sar, Supertrend, SupertrendOut, Vwap, adx, dmi, obv, sar, supertrend, vwap,
};
pub use vol::{Atr, Bb, BbOut, Kc, KcOut, Tr, atr, bb, bbw, kc, kcw, tr};

/// Tolerance used by this crate's tests.
#[cfg(test)]
pub(crate) const EPS: f64 = 1e-9;

/// Asserts two series are equal element-wise, treating `NaN == NaN`.
#[cfg(test)]
pub(crate) fn assert_series(actual: &[f64], expected: &[f64]) {
    assert_eq!(
        actual.len(),
        expected.len(),
        "length mismatch: {actual:?} vs {expected:?}"
    );
    for (i, (a, e)) in actual.iter().zip(expected).enumerate() {
        let ok = (a.is_nan() && e.is_nan()) || (a - e).abs() < EPS;
        assert!(
            ok,
            "index {i}: got {a}, expected {e}\n actual:   {actual:?}\n expected: {expected:?}"
        );
    }
}
