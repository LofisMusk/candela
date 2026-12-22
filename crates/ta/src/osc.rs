//! Oscillators: `rsi, macd, stoch, cci, mom, roc, mfi, wpr`.
//!
//! Multi-series inputs follow Pine's argument order where Pine takes them explicitly
//! (`stoch(src, high, low)`), and `(high, low, close)` where Pine reads the chart's OHLC.

use crate::indicator::Window;
use crate::stats::{Change, Highest, Lowest};
use crate::{Ema, Indicator, Rma, run, run2, run3};

/// Relative strength index. `down == 0` gives 100, `up == 0` gives 0 (Pine's order).
#[derive(Clone, Debug)]
pub struct Rsi {
    prev: f64,
    up: Rma,
    down: Rma,
}

impl Rsi {
    pub fn new(len: usize) -> Self {
        Self {
            prev: f64::NAN,
            up: Rma::new(len),
            down: Rma::new(len),
        }
    }
}

impl Indicator for Rsi {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        let ch = x - self.prev;
        self.prev = x;
        // `f64::max` would turn NaN into 0, so keep `na` explicit.
        let (u, d) = if ch.is_nan() {
            (f64::NAN, f64::NAN)
        } else {
            (ch.max(0.0), (-ch).max(0.0))
        };
        let (up, down) = (self.up.update(u), self.down.update(d));
        if up.is_nan() || down.is_nan() {
            f64::NAN
        } else if down == 0.0 {
            100.0
        } else if up == 0.0 {
            0.0
        } else {
            100.0 - 100.0 / (1.0 + up / down)
        }
    }
}

/// One MACD bar.
#[derive(Clone, Copy, Debug)]
pub struct MacdOut {
    pub macd: f64,
    pub signal: f64,
    pub hist: f64,
}

/// Moving average convergence/divergence (EMA based).
#[derive(Clone, Debug)]
pub struct Macd {
    fast: Ema,
    slow: Ema,
    signal: Ema,
}

impl Macd {
    pub fn new(fast: usize, slow: usize, signal: usize) -> Self {
        Self {
            fast: Ema::new(fast),
            slow: Ema::new(slow),
            signal: Ema::new(signal),
        }
    }
}

impl Indicator for Macd {
    type Input = f64;
    type Output = MacdOut;
    fn update(&mut self, x: f64) -> MacdOut {
        let macd = self.fast.update(x) - self.slow.update(x);
        let signal = self.signal.update(macd);
        MacdOut {
            macd,
            signal,
            hist: macd - signal,
        }
    }
}

/// Raw stochastic %K: `100 * (src - lowest(low)) / (highest(high) - lowest(low))`.
/// Input is `(src, high, low)`. A zero range gives `NaN`; `NaN` highs and lows are ignored.
#[derive(Clone, Debug)]
pub struct Stoch {
    hh: Highest,
    ll: Lowest,
}

impl Stoch {
    pub fn new(len: usize) -> Self {
        Self {
            hh: Highest::new(len),
            ll: Lowest::new(len),
        }
    }
}

impl Indicator for Stoch {
    type Input = (f64, f64, f64);
    type Output = f64;
    fn update(&mut self, (src, high, low): (f64, f64, f64)) -> f64 {
        let (hh, ll) = (self.hh.update(high), self.ll.update(low));
        if hh == ll {
            f64::NAN
        } else {
            100.0 * (src - ll) / (hh - ll)
        }
    }
}

/// Commodity channel index: `(src - sma) / (0.015 * meanabsdev)` over the last `len` valid
/// values.
#[derive(Clone, Debug)]
pub struct Cci(Window);

impl Cci {
    pub fn new(len: usize) -> Self {
        Self(Window::new(len))
    }
}

impl Indicator for Cci {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        self.0.push_valid(x);
        if !self.0.full() {
            return f64::NAN;
        }
        let mean = self.0.sum() / self.0.cap() as f64;
        let dev = self.0.mean_abs_dev();
        if dev == 0.0 {
            f64::NAN
        } else {
            (self.0.newest() - mean) / (0.015 * dev)
        }
    }
}

/// Momentum: `src - src[len]`.
pub type Mom = Change;

/// Rate of change in percent: `100 * (src - src[len]) / src[len]`.
#[derive(Clone, Debug)]
pub struct Roc(Window);

impl Roc {
    pub fn new(len: usize) -> Self {
        Self(Window::new(len.max(1) + 1))
    }
}

impl Indicator for Roc {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        self.0.push(x);
        if !self.0.full() {
            return f64::NAN;
        }
        let old = self.0.oldest();
        100.0 * (x - old) / old
    }
}

/// Money flow index. Input is `(src, volume)`, `src` is conventionally `hlc3`. Bars where
/// either is `NaN` are skipped.
#[derive(Clone, Debug)]
pub struct Mfi {
    prev: f64,
    upper: Window,
    lower: Window,
}

impl Mfi {
    pub fn new(len: usize) -> Self {
        Self {
            prev: f64::NAN,
            upper: Window::new(len),
            lower: Window::new(len),
        }
    }
}

impl Indicator for Mfi {
    type Input = (f64, f64);
    type Output = f64;
    fn update(&mut self, (src, volume): (f64, f64)) -> f64 {
        if !src.is_nan() && !volume.is_nan() {
            let ch = src - self.prev;
            self.prev = src;
            // The first valid bar has no change yet; it takes a slot as `na`.
            if ch.is_nan() {
                self.upper.push(f64::NAN);
                self.lower.push(f64::NAN);
            } else {
                self.upper.push(if ch <= 0.0 { 0.0 } else { volume * src });
                self.lower.push(if ch >= 0.0 { 0.0 } else { volume * src });
            }
        }
        if !self.upper.full() {
            return f64::NAN;
        }
        100.0 - 100.0 / (1.0 + self.upper.sum() / self.lower.sum())
    }
}

/// Williams %R. Input is `(high, low, close)`.
#[derive(Clone, Debug)]
pub struct Wpr {
    hh: Highest,
    ll: Lowest,
}

impl Wpr {
    pub fn new(len: usize) -> Self {
        Self {
            hh: Highest::new(len),
            ll: Lowest::new(len),
        }
    }
}

impl Indicator for Wpr {
    type Input = (f64, f64, f64);
    type Output = f64;
    fn update(&mut self, (high, low, close): (f64, f64, f64)) -> f64 {
        let (hh, ll) = (self.hh.update(high), self.ll.update(low));
        if hh == ll {
            f64::NAN
        } else {
            100.0 * (close - hh) / (hh - ll)
        }
    }
}

pub fn rsi(src: &[f64], len: usize) -> Vec<f64> {
    run(Rsi::new(len), src)
}
/// Returns `(macd, signal, histogram)`.
pub fn macd(
    src: &[f64],
    fast: usize,
    slow: usize,
    signal: usize,
) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let out = run(Macd::new(fast, slow, signal), src);
    (
        out.iter().map(|o| o.macd).collect(),
        out.iter().map(|o| o.signal).collect(),
        out.iter().map(|o| o.hist).collect(),
    )
}
pub fn stoch(src: &[f64], high: &[f64], low: &[f64], len: usize) -> Vec<f64> {
    run3(Stoch::new(len), src, high, low)
}
pub fn cci(src: &[f64], len: usize) -> Vec<f64> {
    run(Cci::new(len), src)
}
pub fn mom(src: &[f64], len: usize) -> Vec<f64> {
    run(Mom::new(len), src)
}
pub fn roc(src: &[f64], len: usize) -> Vec<f64> {
    run(Roc::new(len), src)
}
pub fn mfi(src: &[f64], volume: &[f64], len: usize) -> Vec<f64> {
    run2(Mfi::new(len), src, volume)
}
pub fn wpr(high: &[f64], low: &[f64], close: &[f64], len: usize) -> Vec<f64> {
    run3(Wpr::new(len), high, low, close)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assert_series;

    const N: f64 = f64::NAN;

    #[test]
    fn rsi_hand_calc() {
        // changes: -, +1, -0.5, +1 ; rma(2) of ups: seed .5 then .75 ; of downs: .25 then .125
        let out = rsi(&[10.0, 11.0, 10.5, 11.5], 2);
        assert_series(&out, &[N, N, 100.0 - 100.0 / 3.0, 100.0 - 100.0 / 7.0]);
    }

    #[test]
    fn rsi_extremes() {
        assert_series(&rsi(&[1.0, 2.0, 3.0, 4.0], 2), &[N, N, 100.0, 100.0]);
        assert_series(&rsi(&[4.0, 3.0, 2.0, 1.0], 2), &[N, N, 0.0, 0.0]);
    }

    #[test]
    fn macd_on_a_line_is_constant() {
        // EMA(2) of a unit-slope line lags 0.5, EMA(3) lags 1, so macd = 0.5.
        let src: Vec<f64> = (1..=6).map(f64::from).collect();
        let (m, s, h) = macd(&src, 2, 3, 2);
        assert_series(&m, &[N, N, 0.5, 0.5, 0.5, 0.5]);
        assert_series(&s, &[N, N, N, 0.5, 0.5, 0.5]);
        assert_series(&h, &[N, N, N, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn macd_hand_calc() {
        // src 1,2,4,8,16 ; ema2: 1.5, 19/6, 115/18, 691/54 ; ema3: 7/3, 31/6, 127/12
        // macd: 5/6, 11/9, 239/108 ; signal(2): seed (5/6+11/9)/2 = 37/36, then 589/324
        let (m, s, h) = macd(&[1.0, 2.0, 4.0, 8.0, 16.0], 2, 3, 2);
        assert_series(&m, &[N, N, 5.0 / 6.0, 11.0 / 9.0, 239.0 / 108.0]);
        assert_series(&s, &[N, N, N, 37.0 / 36.0, 589.0 / 324.0]);
        assert_series(&h, &[N, N, N, 7.0 / 36.0, 32.0 / 81.0]);
    }

    #[test]
    fn stoch_hand_calc() {
        let high = [10.0, 12.0, 11.0, 13.0];
        let low = [8.0, 9.0, 7.0, 10.0];
        let close = [9.0, 11.0, 10.0, 12.0];
        // idx2: HH 12, LL 7 -> 100*3/5 ; idx3: HH 13, LL 7 -> 100*5/6
        assert_series(&stoch(&close, &high, &low, 3), &[N, N, 60.0, 500.0 / 6.0]);
        // wpr: idx2 100*(10-12)/5 ; idx3 100*(12-13)/6
        assert_series(&wpr(&high, &low, &close, 3), &[N, N, -40.0, -100.0 / 6.0]);
        // flat range is na
        assert_series(&stoch(&[1.0, 1.0], &[1.0, 1.0], &[1.0, 1.0], 2), &[N, N]);
    }

    #[test]
    fn cci_hand_calc() {
        // window 1,2,6: mean 3, mean abs dev (2+1+3)/3 = 2 -> (6-3)/(0.015*2) = 100
        assert_series(&cci(&[1.0, 2.0, 6.0], 3), &[N, N, 100.0]);
        assert_series(&cci(&[2.0, 2.0, 2.0], 3), &[N, N, N]);
        assert_series(&cci(&[1.0, N, 2.0, 6.0], 3), &[N, N, N, 100.0]);
    }

    #[test]
    fn mom_and_roc() {
        assert_series(&mom(&[1.0, 3.0, 6.0, 10.0], 2), &[N, N, 5.0, 7.0]);
        assert_series(&roc(&[1.0, 3.0, 6.0, 10.0], 2), &[N, N, 500.0, 700.0 / 3.0]);
    }

    #[test]
    fn mfi_hand_calc() {
        // changes -, +1, -1, +2 ; upper terms 2200, 0, 4800 ; lower terms 0, 3000, 0
        let out = mfi(&[10.0, 11.0, 10.0, 12.0], &[100.0, 200.0, 300.0, 400.0], 2);
        assert_series(
            &out,
            &[N, N, 100.0 - 100.0 * 3000.0 / 5200.0, 100.0 - 100.0 / 2.6],
        );
        // the same bars with a NaN one in between
        let gap = mfi(
            &[10.0, 11.0, N, 10.0, 12.0],
            &[100.0, 200.0, 1.0, 300.0, 400.0],
            2,
        );
        assert_series(
            &gap,
            &[
                N,
                N,
                N,
                100.0 - 100.0 * 3000.0 / 5200.0,
                100.0 - 100.0 / 2.6,
            ],
        );
    }
}
