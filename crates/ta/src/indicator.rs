use std::collections::VecDeque;

/// An incremental (bar-by-bar) indicator.
pub trait Indicator: Clone {
    /// Value consumed per bar.
    type Input: Copy;
    /// Value produced per bar.
    type Output;

    /// Feeds a confirmed bar and commits it to the state.
    fn update(&mut self, input: Self::Input) -> Self::Output;

    /// Evaluates `input` as the *current, unconfirmed* bar without changing the state.
    ///
    /// The default clones the state, which costs the same order as one `update` for
    /// every indicator in this crate.
    fn peek(&self, input: Self::Input) -> Self::Output {
        self.clone().update(input)
    }

    /// `update` when `confirmed`, `peek` otherwise (a realtime tick).
    fn step(&mut self, input: Self::Input, confirmed: bool) -> Self::Output {
        if confirmed {
            self.update(input)
        } else {
            self.peek(input)
        }
    }
}

/// Runs an indicator over a slice of inputs.
pub fn run<I: Indicator>(mut ind: I, inputs: &[I::Input]) -> Vec<I::Output> {
    inputs.iter().map(|&x| ind.update(x)).collect()
}

/// Runs a two-input indicator over two equally long slices (extra elements are ignored).
pub fn run2<I: Indicator<Input = (f64, f64)>>(mut ind: I, a: &[f64], b: &[f64]) -> Vec<I::Output> {
    a.iter().zip(b).map(|(&x, &y)| ind.update((x, y))).collect()
}

/// Runs a three-input indicator over three equally long slices.
pub fn run3<I: Indicator<Input = (f64, f64, f64)>>(
    mut ind: I,
    a: &[f64],
    b: &[f64],
    c: &[f64],
) -> Vec<I::Output> {
    a.iter()
        .zip(b)
        .zip(c)
        .map(|((&x, &y), &z)| ind.update((x, y, z)))
        .collect()
}

/// Runs a four-input indicator over four equally long slices.
pub fn run4<I: Indicator<Input = (f64, f64, f64, f64)>>(
    mut ind: I,
    a: &[f64],
    b: &[f64],
    c: &[f64],
    d: &[f64],
) -> Vec<I::Output> {
    a.iter()
        .zip(b)
        .zip(c)
        .zip(d)
        .map(|(((&w, &x), &y), &z)| ind.update((w, x, y, z)))
        .collect()
}

/// Fixed-capacity sliding window over the most recent values (NaNs included).
#[derive(Clone, Debug)]
pub(crate) struct Window {
    buf: VecDeque<f64>,
    cap: usize,
}

impl Window {
    pub fn new(cap: usize) -> Self {
        let cap = cap.max(1);
        Self {
            buf: VecDeque::with_capacity(cap),
            cap,
        }
    }

    pub fn push(&mut self, v: f64) {
        if self.buf.len() == self.cap {
            self.buf.pop_front();
        }
        self.buf.push_back(v);
    }

    /// Pushes `v` unless it is `NaN`, so the window holds the last `cap` *valid* values.
    pub fn push_valid(&mut self, v: f64) {
        if !v.is_nan() {
            self.push(v);
        }
    }

    pub fn cap(&self) -> usize {
        self.cap
    }

    pub fn full(&self) -> bool {
        self.buf.len() == self.cap
    }

    pub fn iter(&self) -> impl Iterator<Item = f64> + '_ {
        self.buf.iter().copied()
    }

    pub fn get(&self, i: usize) -> f64 {
        self.buf.get(i).copied().unwrap_or(f64::NAN)
    }

    pub fn oldest(&self) -> f64 {
        self.buf.front().copied().unwrap_or(f64::NAN)
    }

    pub fn newest(&self) -> f64 {
        self.buf.back().copied().unwrap_or(f64::NAN)
    }

    /// `true` when the window is full and contains no `NaN`.
    pub fn ready(&self) -> bool {
        self.full() && self.buf.iter().all(|v| !v.is_nan())
    }

    /// `true` when the window is full and holds at least one valid value.
    pub fn any_valid(&self) -> bool {
        self.full() && self.buf.iter().any(|v| !v.is_nan())
    }

    /// Mean absolute deviation around the mean (`NaN` if any element is `NaN`).
    pub fn mean_abs_dev(&self) -> f64 {
        let n = self.buf.len() as f64;
        let mean = self.sum() / n;
        self.buf.iter().map(|v| (v - mean).abs()).sum::<f64>() / n
    }

    /// Sum of the window (`NaN` if any element is `NaN`).
    pub fn sum(&self) -> f64 {
        self.buf.iter().sum()
    }
}

/// Seeded exponential smoothing shared by `ema`, `rma` and friends.
///
/// The first `len` valid values are averaged (SMA seed); afterwards
/// `y = alpha * x + (1 - alpha) * y_prev`. `NaN` inputs are skipped.
#[derive(Clone, Debug)]
pub(crate) struct Smoothed {
    len: usize,
    alpha: f64,
    count: usize,
    sum: f64,
    value: f64,
}

impl Smoothed {
    pub fn new(len: usize, alpha: f64) -> Self {
        Self {
            len: len.max(1),
            alpha,
            count: 0,
            sum: 0.0,
            value: f64::NAN,
        }
    }

    pub fn update(&mut self, x: f64) -> f64 {
        if x.is_nan() {
            return f64::NAN;
        }
        if self.count < self.len {
            self.count += 1;
            self.sum += x;
            if self.count == self.len {
                self.value = self.sum / self.len as f64;
            }
        } else {
            self.value = self.alpha * x + (1.0 - self.alpha) * self.value;
        }
        self.value
    }
}
