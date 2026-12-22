//! Basics and rolling statistics: `change, cum, highest, lowest, variance, stdev`.

use crate::indicator::Window;
use crate::{Indicator, run};

/// `src - src[len]`.
#[derive(Clone, Debug)]
pub struct Change(Window);

impl Change {
    pub fn new(len: usize) -> Self {
        Self(Window::new(len.max(1) + 1))
    }
}

impl Indicator for Change {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        self.0.push(x);
        if self.0.full() {
            self.0.newest() - self.0.oldest()
        } else {
            f64::NAN
        }
    }
}

/// Cumulative sum. `NaN` inputs are skipped (output `NaN`, running total kept).
#[derive(Clone, Debug, Default)]
pub struct Cum(f64);

impl Cum {
    pub fn new() -> Self {
        Self(0.0)
    }
}

impl Indicator for Cum {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        if x.is_nan() {
            return f64::NAN;
        }
        self.0 += x;
        self.0
    }
}

/// Highest value of the last `len` bars (current included). `NaN` bars are ignored.
#[derive(Clone, Debug)]
pub struct Highest(Window);

impl Highest {
    pub fn new(len: usize) -> Self {
        Self(Window::new(len))
    }
}

impl Indicator for Highest {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        self.0.push(x);
        if self.0.any_valid() {
            self.0.iter().fold(f64::NEG_INFINITY, f64::max)
        } else {
            f64::NAN
        }
    }
}

/// Lowest value of the last `len` bars (current included). `NaN` bars are ignored.
#[derive(Clone, Debug)]
pub struct Lowest(Window);

impl Lowest {
    pub fn new(len: usize) -> Self {
        Self(Window::new(len))
    }
}

impl Indicator for Lowest {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        self.0.push(x);
        if self.0.any_valid() {
            self.0.iter().fold(f64::INFINITY, f64::min)
        } else {
            f64::NAN
        }
    }
}

/// Rolling variance of the last `len` valid values. `biased = true` divides by `len` (Pine's default), otherwise `len - 1`.
#[derive(Clone, Debug)]
pub struct Variance {
    w: Window,
    biased: bool,
}

impl Variance {
    pub fn new(len: usize, biased: bool) -> Self {
        Self {
            w: Window::new(len),
            biased,
        }
    }
}

impl Indicator for Variance {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        self.w.push_valid(x);
        if !self.w.full() {
            return f64::NAN;
        }
        let n = self.w.cap() as f64;
        let mean = self.w.sum() / n;
        let ss: f64 = self.w.iter().map(|v| (v - mean) * (v - mean)).sum();
        ss / if self.biased { n } else { n - 1.0 }
    }
}

/// Rolling standard deviation (square root of [`Variance`]).
#[derive(Clone, Debug)]
pub struct Stdev(Variance);

impl Stdev {
    pub fn new(len: usize, biased: bool) -> Self {
        Self(Variance::new(len, biased))
    }
}

impl Indicator for Stdev {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        self.0.update(x).sqrt()
    }
}

pub fn change(src: &[f64], len: usize) -> Vec<f64> {
    run(Change::new(len), src)
}
pub fn cum(src: &[f64]) -> Vec<f64> {
    run(Cum::new(), src)
}
pub fn highest(src: &[f64], len: usize) -> Vec<f64> {
    run(Highest::new(len), src)
}
pub fn lowest(src: &[f64], len: usize) -> Vec<f64> {
    run(Lowest::new(len), src)
}
pub fn variance(src: &[f64], len: usize, biased: bool) -> Vec<f64> {
    run(Variance::new(len, biased), src)
}
pub fn stdev(src: &[f64], len: usize, biased: bool) -> Vec<f64> {
    run(Stdev::new(len, biased), src)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assert_series;

    const N: f64 = f64::NAN;

    #[test]
    fn change_len_1_and_2() {
        assert_series(&change(&[1.0, 3.0, 6.0, 10.0], 1), &[N, 2.0, 3.0, 4.0]);
        assert_series(&change(&[1.0, 3.0, 6.0, 10.0], 2), &[N, N, 5.0, 7.0]);
    }

    #[test]
    fn cum_skips_na() {
        assert_series(&cum(&[1.0, 2.0, 3.0]), &[1.0, 3.0, 6.0]);
        assert_series(&cum(&[1.0, N, 2.0]), &[1.0, N, 3.0]);
    }

    #[test]
    fn highest_lowest() {
        let s = [3.0, 1.0, 4.0, 1.0, 5.0];
        assert_series(&highest(&s, 3), &[N, N, 4.0, 4.0, 5.0]);
        assert_series(&lowest(&s, 3), &[N, N, 1.0, 1.0, 1.0]);
        // NaN bars are skipped, the window still spans `len` bars
        assert_series(&highest(&[1.0, N, 3.0], 2), &[N, 1.0, 3.0]);
        assert_series(&lowest(&[2.0, N, N, 3.0], 2), &[N, 2.0, N, 3.0]);
    }

    #[test]
    fn variance_and_stdev() {
        let s = [1.0, 2.0, 3.0, 4.0, 5.0];
        // mean 3, squared deviations 4+1+0+1+4 = 10
        assert_series(&variance(&s, 5, true), &[N, N, N, N, 2.0]);
        assert_series(&variance(&s, 5, false), &[N, N, N, N, 2.5]);
        assert_series(&stdev(&s, 5, true), &[N, N, N, N, 2.0_f64.sqrt()]);
        // the last three valid values; a NaN bar keeps the result
        assert_series(
            &variance(&[1.0, N, 2.0, 3.0, N], 3, true),
            &[N, N, N, 2.0 / 3.0, 2.0 / 3.0],
        );
        // len 1, unbiased: 0/0 = na
        assert_series(&variance(&[1.0, 2.0], 1, false), &[N, N]);
    }
}
