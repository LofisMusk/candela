//! Moving averages: `sma, ema, rma, wma, vwma, hma`.

use crate::indicator::{Smoothed, Window};
use crate::{Indicator, run, run2};

/// Simple moving average of the last `len` valid values (`NaN` bars are skipped).
#[derive(Clone, Debug)]
pub struct Sma(Window);

impl Sma {
    pub fn new(len: usize) -> Self {
        Self(Window::new(len))
    }
}

impl Indicator for Sma {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        self.0.push_valid(x);
        if self.0.full() {
            self.0.sum() / self.0.cap() as f64
        } else {
            f64::NAN
        }
    }
}

/// Exponential moving average, `alpha = 2 / (len + 1)`, seeded with the SMA of the first
/// `len` valid values.
#[derive(Clone, Debug)]
pub struct Ema(Smoothed);

impl Ema {
    pub fn new(len: usize) -> Self {
        Self(Smoothed::new(len, 2.0 / (len.max(1) as f64 + 1.0)))
    }
}

impl Indicator for Ema {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        self.0.update(x)
    }
}

/// Wilder's running moving average, `alpha = 1 / len`, seeded with the SMA.
#[derive(Clone, Debug)]
pub struct Rma(Smoothed);

impl Rma {
    pub fn new(len: usize) -> Self {
        Self(Smoothed::new(len, 1.0 / len.max(1) as f64))
    }
}

impl Indicator for Rma {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        self.0.update(x)
    }
}

/// Weighted moving average of the last `len` valid values: the newest has weight `len`, the
/// oldest weight 1.
#[derive(Clone, Debug)]
pub struct Wma(Window);

impl Wma {
    pub fn new(len: usize) -> Self {
        Self(Window::new(len))
    }
}

impl Indicator for Wma {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        self.0.push_valid(x);
        if !self.0.full() {
            return f64::NAN;
        }
        let n = self.0.cap() as f64;
        let num: f64 = self
            .0
            .iter()
            .enumerate()
            .map(|(i, v)| (i + 1) as f64 * v)
            .sum();
        num / (n * (n + 1.0) / 2.0)
    }
}

/// Volume-weighted moving average. Input is `(source, volume)`; bars where either is `NaN`
/// are skipped.
#[derive(Clone, Debug)]
pub struct Vwma {
    pv: Window,
    vol: Window,
}

impl Vwma {
    pub fn new(len: usize) -> Self {
        Self {
            pv: Window::new(len),
            vol: Window::new(len),
        }
    }
}

impl Indicator for Vwma {
    type Input = (f64, f64);
    type Output = f64;
    fn update(&mut self, (src, volume): (f64, f64)) -> f64 {
        if !(src * volume).is_nan() {
            self.pv.push(src * volume);
            self.vol.push(volume);
        }
        if self.pv.full() {
            self.pv.sum() / self.vol.sum()
        } else {
            f64::NAN
        }
    }
}

/// Hull moving average: `wma(2 * wma(x, len / 2) - wma(x, len), floor(sqrt(len)))`.
/// `NaN` bars are skipped.
#[derive(Clone, Debug)]
pub struct Hma {
    half: Wma,
    full: Wma,
    out: Wma,
}

impl Hma {
    pub fn new(len: usize) -> Self {
        let len = len.max(1);
        Self {
            half: Wma::new(len / 2),
            full: Wma::new(len),
            out: Wma::new((len as f64).sqrt().floor() as usize),
        }
    }
}

impl Indicator for Hma {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        let raw = if x.is_nan() {
            f64::NAN
        } else {
            2.0 * self.half.update(x) - self.full.update(x)
        };
        self.out.update(raw)
    }
}

pub fn sma(src: &[f64], len: usize) -> Vec<f64> {
    run(Sma::new(len), src)
}
pub fn ema(src: &[f64], len: usize) -> Vec<f64> {
    run(Ema::new(len), src)
}
pub fn rma(src: &[f64], len: usize) -> Vec<f64> {
    run(Rma::new(len), src)
}
pub fn wma(src: &[f64], len: usize) -> Vec<f64> {
    run(Wma::new(len), src)
}
pub fn vwma(src: &[f64], volume: &[f64], len: usize) -> Vec<f64> {
    run2(Vwma::new(len), src, volume)
}
pub fn hma(src: &[f64], len: usize) -> Vec<f64> {
    run(Hma::new(len), src)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assert_series;

    const N: f64 = f64::NAN;

    #[test]
    fn sma_basic_and_na() {
        assert_series(&sma(&[1.0, 2.0, 3.0, 4.0, 5.0], 3), &[N, N, 2.0, 3.0, 4.0]);
        // NaN bars are skipped: the window holds the last two valid values.
        assert_series(&sma(&[1.0, N, 3.0, 4.0, N], 2), &[N, N, 2.0, 3.5, 3.5]);
    }

    #[test]
    fn ema_seed_and_recursion() {
        // seed = (1+2+3)/3 = 2, alpha = 0.5: 0.5*4+0.5*2 = 3, 0.5*5+0.5*3 = 4
        assert_series(&ema(&[1.0, 2.0, 3.0, 4.0, 5.0], 3), &[N, N, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn ema_skips_na_and_resumes() {
        let out = ema(&[N, 1.0, 2.0, 3.0, N, 5.0], 3);
        assert_series(&out, &[N, N, N, 2.0, N, 3.5]);
    }

    #[test]
    fn rma_seed_and_recursion() {
        // seed 2, alpha 1/3: 4/3 + 2/3*2 = 8/3 ; 5/3 + 2/3*8/3 = 31/9
        let out = rma(&[1.0, 2.0, 3.0, 4.0, 5.0], 3);
        assert_series(&out, &[N, N, 2.0, 8.0 / 3.0, 31.0 / 9.0]);
    }

    #[test]
    fn wma_weights() {
        // (1*1+2*2+3*3)/6 = 14/6 ; (2*1+3*2+4*3)/6 = 20/6
        assert_series(
            &wma(&[1.0, 2.0, 3.0, 4.0], 3),
            &[N, N, 14.0 / 6.0, 20.0 / 6.0],
        );
        // (1*1 + 2*4)/3 with the NaN bar skipped
        assert_series(&wma(&[1.0, N, 4.0, N], 2), &[N, N, 3.0, 3.0]);
    }

    #[test]
    fn vwma_weights() {
        // (1*1+2*1)/2 = 1.5 ; (2*1+3*2)/3 = 8/3
        assert_series(
            &vwma(&[1.0, 2.0, 3.0], &[1.0, 1.0, 2.0], 2),
            &[N, 1.5, 8.0 / 3.0],
        );
        // (1*1 + 3*3)/4: the bar without a source does not count
        assert_series(&vwma(&[1.0, N, 3.0], &[1.0, 9.0, 3.0], 2), &[N, N, 2.5]);
    }

    #[test]
    fn hma_has_zero_lag_on_a_line() {
        // WMA(n) of a line lags by (n-1)/3, so 2*WMA(2)-WMA(4) = t + 1/3 and the final
        // WMA(2) lags 1/3 again: the HMA reproduces the line exactly.
        let src: Vec<f64> = (1..=10).map(f64::from).collect();
        let out = hma(&src, 4);
        assert_series(&out[..4], &[N, N, N, N]);
        assert_series(&out[4..], &src[4..]);
        // a NaN bar repeats the value and changes nothing afterwards
        let mut gap = src.clone();
        gap.insert(6, N);
        let with_gap = hma(&gap, 4);
        assert_series(&with_gap[4..], &[5.0, 6.0, 6.0, 7.0, 8.0, 9.0, 10.0]);
    }

    #[test]
    fn peek_does_not_commit() {
        let mut ema = Ema::new(3);
        for x in [1.0, 2.0, 3.0] {
            ema.update(x);
        }
        let a = ema.peek(10.0);
        let b = ema.peek(10.0);
        assert!((a - b).abs() < crate::EPS);
        assert!((a - 6.0).abs() < crate::EPS); // 0.5*10 + 0.5*2
        assert!((ema.step(4.0, false) - 3.0).abs() < crate::EPS);
        assert!((ema.step(4.0, true) - 3.0).abs() < crate::EPS);
        assert!((ema.update(5.0) - 4.0).abs() < crate::EPS);
    }
}
