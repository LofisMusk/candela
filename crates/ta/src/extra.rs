//! Further windowed functions: `swma, alma, linreg, dev, median, highestbars, lowestbars,
//! percentrank, correlation, cog, tsi`.

use crate::indicator::Window;
use crate::stats::Change;
use crate::{Ema, Indicator, run, run2};

/// Symmetrically weighted moving average over 4 bars, weights `1, 2, 2, 1` (oldest first).
#[derive(Clone, Debug)]
pub struct Swma(Window);

impl Swma {
    pub fn new() -> Self {
        Self(Window::new(4))
    }
}

impl Default for Swma {
    fn default() -> Self {
        Self::new()
    }
}

impl Indicator for Swma {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        self.0.push(x);
        if !self.0.full() {
            return f64::NAN;
        }
        (self.0.get(0) + 2.0 * self.0.get(1) + 2.0 * self.0.get(2) + self.0.get(3)) / 6.0
    }
}

/// Arnaud Legoux moving average: a Gaussian-weighted average whose peak sits at
/// `floor(offset * (len - 1))` in the window (oldest bar = index 0) and whose width is
/// `len / sigma`.
#[derive(Clone, Debug)]
pub struct Alma {
    w: Window,
    weights: Vec<f64>,
    norm: f64,
}

impl Alma {
    pub fn new(len: usize, offset: f64, sigma: f64) -> Self {
        let len = len.max(1);
        let m = (offset * (len as f64 - 1.0)).floor();
        let s = len as f64 / sigma;
        let weights: Vec<f64> = (0..len)
            .map(|i| {
                let d = i as f64 - m;
                (-(d * d) / (2.0 * s * s)).exp()
            })
            .collect();
        let norm = weights.iter().sum();
        Self {
            w: Window::new(len),
            weights,
            norm,
        }
    }
}

impl Indicator for Alma {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        self.w.push(x);
        if !self.w.full() {
            return f64::NAN;
        }
        self.w
            .iter()
            .zip(&self.weights)
            .map(|(v, w)| v * w)
            .sum::<f64>()
            / self.norm
    }
}

/// Least-squares regression line over `len` bars, evaluated `offset` bars before the
/// current one (`offset = 0` is the line's value at the current bar).
#[derive(Clone, Debug)]
pub struct Linreg {
    w: Window,
    offset: f64,
}

impl Linreg {
    pub fn new(len: usize, offset: i64) -> Self {
        Self {
            w: Window::new(len),
            offset: offset as f64,
        }
    }
}

impl Indicator for Linreg {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, y: f64) -> f64 {
        self.w.push(y);
        if !self.w.full() {
            return f64::NAN;
        }
        let n = self.w.cap() as f64;
        let (mut sx, mut sy, mut sxy, mut sxx) = (0.0, 0.0, 0.0, 0.0);
        for (i, v) in self.w.iter().enumerate() {
            let x = i as f64;
            sx += x;
            sy += v;
            sxy += x * v;
            sxx += x * x;
        }
        let slope = (n * sxy - sx * sy) / (n * sxx - sx * sx);
        let intercept = (sy - slope * sx) / n;
        intercept + slope * (n - 1.0 - self.offset)
    }
}

/// Mean absolute deviation around the mean, over the last `len` valid values.
#[derive(Clone, Debug)]
pub struct Dev(Window);

impl Dev {
    pub fn new(len: usize) -> Self {
        Self(Window::new(len))
    }
}

impl Indicator for Dev {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        self.0.push_valid(x);
        if self.0.full() {
            self.0.mean_abs_dev()
        } else {
            f64::NAN
        }
    }
}

/// Rolling median of the last `len` valid values (mean of the two middle values for an even
/// `len`).
#[derive(Clone, Debug)]
pub struct Median(Window);

impl Median {
    pub fn new(len: usize) -> Self {
        Self(Window::new(len))
    }
}

impl Indicator for Median {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        self.0.push_valid(x);
        if !self.0.full() {
            return f64::NAN;
        }
        let mut v: Vec<f64> = self.0.iter().collect();
        v.sort_by(f64::total_cmp);
        let n = v.len();
        if n % 2 == 1 {
            v[n / 2]
        } else {
            (v[n / 2 - 1] + v[n / 2]) / 2.0
        }
    }
}

/// Offset (`0`, `-1`, ...) from the current bar to the highest (or lowest) bar of the last
/// `len` bars. On ties the most recent bar wins. `NaN` bars are ignored.
#[derive(Clone, Debug)]
pub struct HighestBars {
    w: Window,
    high: bool,
}

/// See [`HighestBars`]; the lowest-bar variant.
pub type LowestBars = HighestBars;

impl HighestBars {
    pub fn highest(len: usize) -> Self {
        Self {
            w: Window::new(len),
            high: true,
        }
    }

    pub fn lowest(len: usize) -> Self {
        Self {
            w: Window::new(len),
            high: false,
        }
    }
}

impl Indicator for HighestBars {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        self.w.push(x);
        if !self.w.any_valid() {
            return f64::NAN;
        }
        let mut best = 0;
        for i in 0..self.w.cap() {
            let (v, b) = (self.w.get(i), self.w.get(best));
            if b.is_nan() || (self.high && v >= b) || (!self.high && v <= b) {
                best = i;
            }
        }
        best as f64 - (self.w.cap() - 1) as f64
    }
}

/// Percent of the previous `len` values that are less than or equal to the current one.
#[derive(Clone, Debug)]
pub struct PercentRank(Window);

impl PercentRank {
    pub fn new(len: usize) -> Self {
        Self(Window::new(len.max(1) + 1))
    }
}

impl Indicator for PercentRank {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        self.0.push(x);
        if !self.0.ready() {
            return f64::NAN;
        }
        let n = self.0.cap() - 1;
        let le = self.0.iter().take(n).filter(|&v| v <= x).count();
        100.0 * le as f64 / n as f64
    }
}

/// Pearson correlation over the last `len` bars where both series are valid. Input is
/// `(a, b)`; a constant series gives `NaN`.
#[derive(Clone, Debug)]
pub struct Correlation {
    a: Window,
    b: Window,
}

impl Correlation {
    pub fn new(len: usize) -> Self {
        Self {
            a: Window::new(len),
            b: Window::new(len),
        }
    }
}

impl Indicator for Correlation {
    type Input = (f64, f64);
    type Output = f64;
    fn update(&mut self, (a, b): (f64, f64)) -> f64 {
        if !a.is_nan() && !b.is_nan() {
            self.a.push(a);
            self.b.push(b);
        }
        if !self.a.full() {
            return f64::NAN;
        }
        let n = self.a.cap() as f64;
        let (ma, mb) = (self.a.sum() / n, self.b.sum() / n);
        let (mut cov, mut va, mut vb) = (0.0, 0.0, 0.0);
        for (x, y) in self.a.iter().zip(self.b.iter()) {
            cov += (x - ma) * (y - mb);
            va += (x - ma) * (x - ma);
            vb += (y - mb) * (y - mb);
        }
        let den = (va * vb).sqrt();
        if den == 0.0 { f64::NAN } else { cov / den }
    }
}

/// Center of gravity: `-sum(src[i] * (i + 1)) / sum(src[i])` with `i = 0` the most recent
/// valid value (`NaN` bars are skipped).
#[derive(Clone, Debug)]
pub struct Cog(Window);

impl Cog {
    pub fn new(len: usize) -> Self {
        Self(Window::new(len))
    }
}

impl Indicator for Cog {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        self.0.push_valid(x);
        if !self.0.full() {
            return f64::NAN;
        }
        let n = self.0.cap();
        let num: f64 = self
            .0
            .iter()
            .enumerate()
            .map(|(k, v)| v * (n - k) as f64)
            .sum();
        -num / self.0.sum()
    }
}

/// True strength index as a ratio in `[-1, 1]` (multiply by 100 for the usual scale):
/// `ema(ema(change, long), short) / ema(ema(abs(change), long), short)`.
#[derive(Clone, Debug)]
pub struct Tsi {
    change: Change,
    num: (Ema, Ema),
    den: (Ema, Ema),
}

impl Tsi {
    pub fn new(short: usize, long: usize) -> Self {
        Self {
            change: Change::new(1),
            num: (Ema::new(long), Ema::new(short)),
            den: (Ema::new(long), Ema::new(short)),
        }
    }
}

impl Indicator for Tsi {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        let ch = self.change.update(x);
        let num = self.num.1.update(self.num.0.update(ch));
        let den = self.den.1.update(self.den.0.update(ch.abs()));
        num / den
    }
}

pub fn swma(src: &[f64]) -> Vec<f64> {
    run(Swma::new(), src)
}
pub fn alma(src: &[f64], len: usize, offset: f64, sigma: f64) -> Vec<f64> {
    run(Alma::new(len, offset, sigma), src)
}
pub fn linreg(src: &[f64], len: usize, offset: i64) -> Vec<f64> {
    run(Linreg::new(len, offset), src)
}
pub fn dev(src: &[f64], len: usize) -> Vec<f64> {
    run(Dev::new(len), src)
}
pub fn median(src: &[f64], len: usize) -> Vec<f64> {
    run(Median::new(len), src)
}
pub fn highestbars(src: &[f64], len: usize) -> Vec<f64> {
    run(HighestBars::highest(len), src)
}
pub fn lowestbars(src: &[f64], len: usize) -> Vec<f64> {
    run(HighestBars::lowest(len), src)
}
pub fn percentrank(src: &[f64], len: usize) -> Vec<f64> {
    run(PercentRank::new(len), src)
}
pub fn correlation(a: &[f64], b: &[f64], len: usize) -> Vec<f64> {
    run2(Correlation::new(len), a, b)
}
pub fn cog(src: &[f64], len: usize) -> Vec<f64> {
    run(Cog::new(len), src)
}
pub fn tsi(src: &[f64], short: usize, long: usize) -> Vec<f64> {
    run(Tsi::new(short, long), src)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assert_series;

    const N: f64 = f64::NAN;

    #[test]
    fn swma_weights() {
        // (1 + 2*2 + 2*3 + 4)/6 = 15/6 ; (2 + 2*3 + 2*4 + 5)/6 = 21/6
        assert_series(&swma(&[1.0, 2.0, 3.0, 4.0, 5.0]), &[N, N, N, 2.5, 3.5]);
    }

    #[test]
    fn alma_weights() {
        // symmetric peak (m = 1, s = 0.5): result is the middle value
        assert_series(&alma(&[1.0, 2.0, 3.0], 3, 0.85, 6.0), &[N, N, 2.0]);
        // offset 1: peak on the newest bar, weights e^-8, e^-2, 1
        let (a, b) = ((-8.0_f64).exp(), (-2.0_f64).exp());
        let expect = (a + 2.0 * b + 3.0) / (a + b + 1.0);
        assert_series(&alma(&[1.0, 2.0, 3.0], 3, 1.0, 6.0), &[N, N, expect]);
    }

    #[test]
    fn linreg_on_a_line() {
        // y = 2x + 1 over x = 0..2: value at the last bar 5, one bar back 3
        assert_series(&linreg(&[1.0, 3.0, 5.0], 3, 0), &[N, N, 5.0]);
        assert_series(&linreg(&[1.0, 3.0, 5.0], 3, 1), &[N, N, 3.0]);
        // y = 1, 3, 2: slope 0.5, intercept 1.5 + ... = (6 - 0.5*3)/3 = 1.5 -> at x=2: 2.5
        assert_series(&linreg(&[1.0, 3.0, 2.0], 3, 0), &[N, N, 2.5]);
    }

    #[test]
    fn dev_median() {
        assert_series(&dev(&[1.0, 2.0, 6.0], 3), &[N, N, 2.0]);
        assert_series(&median(&[5.0, 1.0, 3.0, 9.0], 3), &[N, N, 3.0, 3.0]);
        assert_series(&median(&[4.0, 1.0, 3.0, 2.0], 4), &[N, N, N, 2.5]);
        // NaN bars are skipped
        assert_series(&dev(&[1.0, N, 2.0, 6.0], 3), &[N, N, N, 2.0]);
        assert_series(&median(&[5.0, N, 1.0, N], 2), &[N, N, 3.0, 3.0]);
    }

    #[test]
    fn highest_lowest_bars() {
        let s = [3.0, 5.0, 4.0, 5.0, 1.0];
        // idx3: window 5,4,5 -> most recent 5 is the current bar
        assert_series(&highestbars(&s, 3), &[N, N, -1.0, 0.0, -1.0]);
        // lowest: 3 two bars back, 4 one bar back, 1 on the current bar
        assert_series(&lowestbars(&s, 3), &[N, N, -2.0, -1.0, 0.0]);
        // NaN bars are ignored but keep their place in the window
        assert_series(
            &highestbars(&[4.0, 2.0, N, N, N], 3),
            &[N, N, -2.0, -2.0, N],
        );
    }

    #[test]
    fn percentrank_counts_previous_bars() {
        // idx3: previous [1,2,3], current 2 -> 2 of 3 are <= 2
        assert_series(
            &percentrank(&[1.0, 2.0, 3.0, 2.0], 3),
            &[N, N, N, 200.0 / 3.0],
        );
    }

    #[test]
    fn correlation_values() {
        assert_series(
            &correlation(&[1.0, 2.0, 3.0], &[2.0, 4.0, 6.0], 3),
            &[N, N, 1.0],
        );
        assert_series(
            &correlation(&[1.0, 2.0, 3.0], &[3.0, 2.0, 1.0], 3),
            &[N, N, -1.0],
        );
        // pairs with a NaN are skipped
        assert_series(
            &correlation(&[1.0, 9.0, 2.0, 3.0], &[2.0, N, 4.0, 6.0], 3),
            &[N, N, N, 1.0],
        );
        // cov 1, var 2 and 2 -> 1/2
        assert_series(
            &correlation(&[1.0, 2.0, 3.0], &[1.0, 3.0, 2.0], 3),
            &[N, N, 0.5],
        );
        assert_series(
            &correlation(&[1.0, 1.0, 1.0], &[1.0, 2.0, 3.0], 3),
            &[N, N, N],
        );
    }

    #[test]
    fn cog_value() {
        // weights newest-first 1,2,3 on 3,2,1: 3+4+3 = 10 ; sum 6
        assert_series(&cog(&[1.0, 2.0, 3.0], 3), &[N, N, -10.0 / 6.0]);
        assert_series(&cog(&[1.0, N, 3.0], 2), &[N, N, -5.0 / 4.0]);
    }

    #[test]
    fn tsi_ratio() {
        // len 1 EMAs are identity: change / |change| = sign
        assert_series(&tsi(&[1.0, 2.0, 1.0], 1, 1), &[N, 1.0, -1.0]);
        assert_series(
            &tsi(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], 2, 3)[4..],
            &[1.0, 1.0],
        );
    }
}
