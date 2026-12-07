//! Volatility and bands: `tr, atr, bb, bbw, kc, kcw`.

use crate::{Ema, Indicator, Rma, Sma, Stdev, run, run3, run4};

/// True range. Input is `(high, low, close)`; the first bar (no previous close) is
/// `high - low`.
#[derive(Clone, Debug)]
pub struct Tr {
    prev_close: f64,
}

impl Tr {
    pub fn new() -> Self {
        Self {
            prev_close: f64::NAN,
        }
    }
}

impl Default for Tr {
    fn default() -> Self {
        Self::new()
    }
}

impl Indicator for Tr {
    type Input = (f64, f64, f64);
    type Output = f64;
    fn update(&mut self, (high, low, close): (f64, f64, f64)) -> f64 {
        let pc = std::mem::replace(&mut self.prev_close, close);
        let hl = high - low;
        if pc.is_nan() {
            return hl;
        }
        let (hc, lc) = ((high - pc).abs(), (low - pc).abs());
        if hl.is_nan() || hc.is_nan() || lc.is_nan() {
            f64::NAN
        } else {
            hl.max(hc).max(lc)
        }
    }
}

/// Average true range: `rma(tr, len)`. Input is `(high, low, close)`.
#[derive(Clone, Debug)]
pub struct Atr {
    tr: Tr,
    rma: Rma,
}

impl Atr {
    pub fn new(len: usize) -> Self {
        Self {
            tr: Tr::new(),
            rma: Rma::new(len),
        }
    }
}

impl Indicator for Atr {
    type Input = (f64, f64, f64);
    type Output = f64;
    fn update(&mut self, bar: (f64, f64, f64)) -> f64 {
        let tr = self.tr.update(bar);
        self.rma.update(tr)
    }
}

/// One Bollinger Bands bar.
#[derive(Clone, Copy, Debug)]
pub struct BbOut {
    pub basis: f64,
    pub upper: f64,
    pub lower: f64,
}

impl BbOut {
    /// Band width relative to the basis (`bbw`).
    pub fn width(&self) -> f64 {
        (self.upper - self.lower) / self.basis
    }
}

/// Bollinger Bands: `sma ± mult * stdev` (biased, as in Pine).
#[derive(Clone, Debug)]
pub struct Bb {
    sma: Sma,
    stdev: Stdev,
    mult: f64,
}

impl Bb {
    pub fn new(len: usize, mult: f64) -> Self {
        Self {
            sma: Sma::new(len),
            stdev: Stdev::new(len, true),
            mult,
        }
    }
}

impl Indicator for Bb {
    type Input = f64;
    type Output = BbOut;
    fn update(&mut self, x: f64) -> BbOut {
        let basis = self.sma.update(x);
        let dev = self.mult * self.stdev.update(x);
        BbOut {
            basis,
            upper: basis + dev,
            lower: basis - dev,
        }
    }
}

/// One Keltner Channels bar.
#[derive(Clone, Copy, Debug)]
pub struct KcOut {
    pub basis: f64,
    pub upper: f64,
    pub lower: f64,
}

impl KcOut {
    /// Channel width relative to the basis (`kcw`).
    pub fn width(&self) -> f64 {
        (self.upper - self.lower) / self.basis
    }
}

/// Keltner Channels: `ema(src) ± mult * ema(range)`, where `range` is the true range
/// (`use_true_range`) or `high - low`. Input is `(src, high, low, close)`.
#[derive(Clone, Debug)]
pub struct Kc {
    basis: Ema,
    range: Ema,
    tr: Tr,
    mult: f64,
    use_true_range: bool,
}

impl Kc {
    pub fn new(len: usize, mult: f64, use_true_range: bool) -> Self {
        Self {
            basis: Ema::new(len),
            range: Ema::new(len),
            tr: Tr::new(),
            mult,
            use_true_range,
        }
    }
}

impl Indicator for Kc {
    type Input = (f64, f64, f64, f64);
    type Output = KcOut;
    fn update(&mut self, (src, high, low, close): (f64, f64, f64, f64)) -> KcOut {
        let range = if self.use_true_range {
            self.tr.update((high, low, close))
        } else {
            high - low
        };
        let basis = self.basis.update(src);
        let band = self.mult * self.range.update(range);
        KcOut {
            basis,
            upper: basis + band,
            lower: basis - band,
        }
    }
}

pub fn tr(high: &[f64], low: &[f64], close: &[f64]) -> Vec<f64> {
    run3(Tr::new(), high, low, close)
}
pub fn atr(high: &[f64], low: &[f64], close: &[f64], len: usize) -> Vec<f64> {
    run3(Atr::new(len), high, low, close)
}
/// Returns `(basis, upper, lower)`.
pub fn bb(src: &[f64], len: usize, mult: f64) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let out = run(Bb::new(len, mult), src);
    (
        out.iter().map(|o| o.basis).collect(),
        out.iter().map(|o| o.upper).collect(),
        out.iter().map(|o| o.lower).collect(),
    )
}
pub fn bbw(src: &[f64], len: usize, mult: f64) -> Vec<f64> {
    run(Bb::new(len, mult), src)
        .iter()
        .map(BbOut::width)
        .collect()
}
/// Returns `(basis, upper, lower)`.
pub fn kc(
    src: &[f64],
    high: &[f64],
    low: &[f64],
    close: &[f64],
    len: usize,
    mult: f64,
    use_true_range: bool,
) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let out = run4(Kc::new(len, mult, use_true_range), src, high, low, close);
    (
        out.iter().map(|o| o.basis).collect(),
        out.iter().map(|o| o.upper).collect(),
        out.iter().map(|o| o.lower).collect(),
    )
}
pub fn kcw(
    src: &[f64],
    high: &[f64],
    low: &[f64],
    close: &[f64],
    len: usize,
    mult: f64,
    use_true_range: bool,
) -> Vec<f64> {
    run4(Kc::new(len, mult, use_true_range), src, high, low, close)
        .iter()
        .map(KcOut::width)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assert_series;

    const N: f64 = f64::NAN;
    const HIGH: [f64; 3] = [10.0, 12.0, 15.0];
    const LOW: [f64; 3] = [8.0, 9.0, 13.0];
    const CLOSE: [f64; 3] = [9.0, 11.0, 14.0];

    #[test]
    fn tr_uses_previous_close() {
        // bar0 10-8 ; bar1 max(3, |12-9|, |9-9|) ; bar2 max(2, |15-11|, |13-11|)
        assert_series(&tr(&HIGH, &LOW, &CLOSE), &[2.0, 3.0, 4.0]);
    }

    #[test]
    fn atr_is_rma_of_tr() {
        // rma(2): seed (2+3)/2 = 2.5, then 0.5*4 + 0.5*2.5
        assert_series(&atr(&HIGH, &LOW, &CLOSE, 2), &[N, 2.5, 3.25]);
    }

    #[test]
    fn bollinger_bands() {
        let src = [1.0, 2.0, 3.0, 4.0];
        let sd = (2.0_f64 / 3.0).sqrt(); // biased stdev of three consecutive integers
        let (basis, upper, lower) = bb(&src, 3, 2.0);
        assert_series(&basis, &[N, N, 2.0, 3.0]);
        assert_series(&upper, &[N, N, 2.0 + 2.0 * sd, 3.0 + 2.0 * sd]);
        assert_series(&lower, &[N, N, 2.0 - 2.0 * sd, 3.0 - 2.0 * sd]);
        assert_series(&bbw(&src, 3, 2.0), &[N, N, 4.0 * sd / 2.0, 4.0 * sd / 3.0]);
    }

    #[test]
    fn keltner_channels() {
        // ema2(close): 10, 38/3 ; ema2(tr 2,3,4): 2.5, 3.5
        let (basis, upper, lower) = kc(&CLOSE, &HIGH, &LOW, &CLOSE, 2, 1.5, true);
        assert_series(&basis, &[N, 10.0, 38.0 / 3.0]);
        assert_series(&upper, &[N, 10.0 + 1.5 * 2.5, 38.0 / 3.0 + 1.5 * 3.5]);
        assert_series(&lower, &[N, 10.0 - 1.5 * 2.5, 38.0 / 3.0 - 1.5 * 3.5]);
        let w = kcw(&CLOSE, &HIGH, &LOW, &CLOSE, 2, 1.5, true);
        assert_series(&w, &[N, 7.5 / 10.0, 10.5 / (38.0 / 3.0)]);
        // high-low range: 2, 3, 2 -> ema2 2.5, 2.5*2/3+... checked on the first valid bar
        let (_, up, _) = kc(&CLOSE, &HIGH, &LOW, &CLOSE, 2, 1.0, false);
        assert_series(&up[..2], &[N, 10.0 + 2.5]);
    }
}
