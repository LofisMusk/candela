//! Crosses and helpers: `crossover, crossunder, cross, rising, falling, barssince,
//! valuewhen, pivothigh, pivotlow`.
//!
//! Boolean results never are `na` in Pine: any `NaN` involved makes the answer `false`.

use std::collections::VecDeque;

use crate::Indicator;
use crate::indicator::Window;

/// Which direction of crossing to report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrossKind {
    Over,
    Under,
    Either,
}

/// `crossover` / `crossunder` / `cross`. Input is `(a, b)`.
#[derive(Clone, Debug)]
pub struct Cross {
    kind: CrossKind,
    prev: (f64, f64),
}

impl Cross {
    pub fn new(kind: CrossKind) -> Self {
        Self {
            kind,
            prev: (f64::NAN, f64::NAN),
        }
    }
}

impl Indicator for Cross {
    type Input = (f64, f64);
    type Output = bool;
    fn update(&mut self, (a, b): (f64, f64)) -> bool {
        let (pa, pb) = std::mem::replace(&mut self.prev, (a, b));
        let over = a > b && pa <= pb;
        let under = a < b && pa >= pb;
        match self.kind {
            CrossKind::Over => over,
            CrossKind::Under => under,
            CrossKind::Either => over || under,
        }
    }
}

/// `src` greater than each of the previous `len` values (`NaN` ones are ignored).
#[derive(Clone, Debug)]
pub struct Rising(Window);

impl Rising {
    pub fn new(len: usize) -> Self {
        Self(Window::new(len.max(1) + 1))
    }
}

impl Indicator for Rising {
    type Input = f64;
    type Output = bool;
    fn update(&mut self, x: f64) -> bool {
        self.0.push(x);
        self.0.full() && beyond(&self.0, |v| x > v)
    }
}

/// `src` less than each of the previous `len` values (`NaN` ones are ignored).
#[derive(Clone, Debug)]
pub struct Falling(Window);

impl Falling {
    pub fn new(len: usize) -> Self {
        Self(Window::new(len.max(1) + 1))
    }
}

impl Indicator for Falling {
    type Input = f64;
    type Output = bool;
    fn update(&mut self, x: f64) -> bool {
        self.0.push(x);
        self.0.full() && beyond(&self.0, |v| x < v)
    }
}

/// `test` holds for every valid value before the newest one, and there is at least one.
fn beyond(w: &Window, test: impl Fn(f64) -> bool) -> bool {
    let mut valid = w
        .iter()
        .take(w.cap() - 1)
        .filter(|v| !v.is_nan())
        .peekable();
    valid.peek().is_some() && valid.all(test)
}

/// Bars since the condition was last `true` (`0` on that bar, `NaN` if never).
#[derive(Clone, Debug, Default)]
pub struct BarsSince(Option<u64>);

impl BarsSince {
    pub fn new() -> Self {
        Self(None)
    }
}

impl Indicator for BarsSince {
    type Input = bool;
    type Output = f64;
    fn update(&mut self, cond: bool) -> f64 {
        self.0 = if cond { Some(0) } else { self.0.map(|n| n + 1) };
        self.0.map_or(f64::NAN, |n| n as f64)
    }
}

/// The `src` value on the bar where the condition was true for the `occurrence`-th time
/// ago (`0` = most recent). Input is `(condition, src)`.
#[derive(Clone, Debug)]
pub struct ValueWhen {
    hits: VecDeque<f64>,
    keep: usize,
}

impl ValueWhen {
    pub fn new(occurrence: usize) -> Self {
        Self {
            hits: VecDeque::with_capacity(occurrence + 1),
            keep: occurrence + 1,
        }
    }
}

impl Indicator for ValueWhen {
    type Input = (bool, f64);
    type Output = f64;
    fn update(&mut self, (cond, src): (bool, f64)) -> f64 {
        if cond {
            if self.hits.len() == self.keep {
                self.hits.pop_front();
            }
            self.hits.push_back(src);
        }
        if self.hits.len() == self.keep {
            self.hits.front().copied().unwrap_or(f64::NAN)
        } else {
            f64::NAN
        }
    }
}

/// Pivot high/low detection.
///
/// A pivot is reported on the bar that *confirms* it, `right` bars after the pivot bar,
/// and the output is the pivot's value. The pivot must be strictly beyond the `left` bars
/// before it and at least as far as the `right` bars after it, so in a flat top/bottom the
/// first bar of the tie is the pivot.
#[derive(Clone, Debug)]
pub struct Pivot {
    w: Window,
    left: usize,
    high: bool,
}

impl Pivot {
    pub fn high(left: usize, right: usize) -> Self {
        Self {
            w: Window::new(left + right + 1),
            left,
            high: true,
        }
    }

    pub fn low(left: usize, right: usize) -> Self {
        Self {
            w: Window::new(left + right + 1),
            left,
            high: false,
        }
    }
}

impl Indicator for Pivot {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        self.w.push(x);
        if !self.w.ready() {
            return f64::NAN;
        }
        let cand = self.w.get(self.left);
        // `beats(v)`: candidate is strictly beyond v; `holds(v)`: at least as far as v.
        let high = self.high;
        let beats = |v: f64| if high { cand > v } else { cand < v };
        let holds = |v: f64| if high { cand >= v } else { cand <= v };
        let left_ok = (0..self.left).all(|i| beats(self.w.get(i)));
        let right_ok = (self.left + 1..self.w.cap()).all(|i| holds(self.w.get(i)));
        if left_ok && right_ok { cand } else { f64::NAN }
    }
}

fn run_bool<I: Indicator<Input = (f64, f64), Output = bool>>(
    mut ind: I,
    a: &[f64],
    b: &[f64],
) -> Vec<bool> {
    a.iter().zip(b).map(|(&x, &y)| ind.update((x, y))).collect()
}

pub fn crossover(a: &[f64], b: &[f64]) -> Vec<bool> {
    run_bool(Cross::new(CrossKind::Over), a, b)
}
pub fn crossunder(a: &[f64], b: &[f64]) -> Vec<bool> {
    run_bool(Cross::new(CrossKind::Under), a, b)
}
pub fn cross(a: &[f64], b: &[f64]) -> Vec<bool> {
    run_bool(Cross::new(CrossKind::Either), a, b)
}
pub fn rising(src: &[f64], len: usize) -> Vec<bool> {
    crate::run(Rising::new(len), src)
}
pub fn falling(src: &[f64], len: usize) -> Vec<bool> {
    crate::run(Falling::new(len), src)
}
pub fn barssince(cond: &[bool]) -> Vec<f64> {
    crate::run(BarsSince::new(), cond)
}
pub fn valuewhen(cond: &[bool], src: &[f64], occurrence: usize) -> Vec<f64> {
    let mut ind = ValueWhen::new(occurrence);
    cond.iter()
        .zip(src)
        .map(|(&c, &s)| ind.update((c, s)))
        .collect()
}
pub fn pivothigh(src: &[f64], left: usize, right: usize) -> Vec<f64> {
    crate::run(Pivot::high(left, right), src)
}
pub fn pivotlow(src: &[f64], left: usize, right: usize) -> Vec<f64> {
    crate::run(Pivot::low(left, right), src)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assert_series;

    const N: f64 = f64::NAN;
    const T: bool = true;
    const F: bool = false;

    #[test]
    fn crosses() {
        let b = [2.0; 4];
        assert_eq!(crossover(&[1.0, 2.0, 3.0, 4.0], &b), [F, F, T, F]);
        assert_eq!(crossunder(&[3.0, 2.0, 1.0, 0.0], &b), [F, F, T, F]);
        assert_eq!(cross(&[1.0, 3.0, 1.0, 1.0], &b), [F, T, T, F]);
        // `na` on the previous bar means no cross
        assert_eq!(crossover(&[1.0, N, 3.0], &[2.0; 3]), [F, F, F]);
    }

    #[test]
    fn rising_falling() {
        assert_eq!(rising(&[1.0, 2.0, 3.0, 4.0, 3.0], 2), [F, F, T, T, F]);
        assert_eq!(falling(&[5.0, 4.0, 3.0, 4.0], 2), [F, F, T, F]);
        assert_eq!(rising(&[1.0, N, 3.0, 4.0], 1), [F, F, F, T]);
        // NaN bars inside the window are ignored
        assert_eq!(rising(&[1.0, N, 3.0, 2.0], 2), [F, F, T, F]);
        assert_eq!(falling(&[3.0, N, 1.0, N], 2), [F, F, T, F]);
    }

    #[test]
    fn barssince_counts() {
        assert_series(
            &barssince(&[F, T, F, F, T, F]),
            &[N, 0.0, 1.0, 2.0, 0.0, 1.0],
        );
    }

    #[test]
    fn valuewhen_occurrences() {
        let cond = [F, T, F, T, F];
        let src = [1.0, 2.0, 3.0, 4.0, 5.0];
        assert_series(&valuewhen(&cond, &src, 0), &[N, 2.0, 2.0, 4.0, 4.0]);
        assert_series(&valuewhen(&cond, &src, 1), &[N, N, N, 2.0, 2.0]);
    }

    #[test]
    fn pivots() {
        let h = [1.0, 2.0, 5.0, 2.0, 1.0, 2.0];
        assert_series(&pivothigh(&h, 2, 2), &[N, N, N, N, 5.0, N]);
        let l = [5.0, 4.0, 1.0, 4.0, 5.0, 4.0];
        assert_series(&pivotlow(&l, 2, 2), &[N, N, N, N, 1.0, N]);
        // flat top: the first bar of the tie is the pivot
        let flat = [1.0, 2.0, 3.0, 3.0, 2.0, 1.0];
        assert_series(&pivothigh(&flat, 2, 2), &[N, N, N, N, 3.0, N]);
    }
}
