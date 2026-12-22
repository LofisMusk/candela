//! Stateful built-ins (`ta.*`, `math.sum`, `fixnan`), one state per call
//! site, backed by `candela-ta`'s incremental structs. Unconfirmed bars use
//! `Indicator::peek`, so the state only moves on confirmed bars.

use std::collections::VecDeque;

use candela_ta as ta;
use candela_ta::Indicator;

use crate::types::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StateKind {
    Sma,
    Ema,
    Rma,
    Wma,
    Hma,
    Swma,
    Alma,
    Linreg,
    Vwma,
    Rsi,
    Macd,
    Stoch,
    Cci,
    Mfi,
    Mom,
    Roc,
    Tr,
    TrVar,
    Atr,
    Bb,
    Bbw,
    Kc,
    Kcw,
    Dmi,
    Supertrend,
    Sar,
    Vwap,
    Obv,
    Cum,
    Change,
    Highest,
    HighestRev,
    Lowest,
    LowestRev,
    HighestBars,
    HighestBarsRev,
    LowestBars,
    LowestBarsRev,
    Crossover,
    Crossunder,
    Cross,
    Rising,
    Falling,
    PivotHigh,
    PivotHighRev,
    PivotLow,
    PivotLowRev,
    ValueWhen,
    BarsSince,
    Stdev,
    Variance,
    Dev,
    Median,
    PercentRank,
    Correlation,
    Cog,
    Wpr,
    Tsi,
    Sum,
    FixNan,
    /// Extension states (`src/state_ext.rs`).
    Ext(crate::state_ext::ExtKind),
}

/// `math.sum`: sum of the last `len` valid values, `na` until there are that
/// many.
#[derive(Clone, Debug)]
pub(crate) struct Sum {
    buf: VecDeque<f64>,
    len: usize,
}

impl Indicator for Sum {
    type Input = f64;
    type Output = f64;
    fn update(&mut self, x: f64) -> f64 {
        if !x.is_nan() {
            if self.buf.len() == self.len {
                self.buf.pop_front();
            }
            self.buf.push_back(x);
        }
        if self.buf.len() < self.len {
            f64::NAN
        } else {
            self.buf.iter().sum()
        }
    }
}

/// `fixnan`: replaces `na` with the last non-`na` value.
#[derive(Clone, Debug)]
pub(crate) struct FixNan(Value);

impl FixNan {
    fn step(&mut self, x: &Value, confirmed: bool) -> Value {
        if x.is_na() {
            return self.0.clone();
        }
        if confirmed {
            self.0 = x.clone();
        }
        x.clone()
    }
}

/// Anchored VWAP that restarts at each new UTC day.
#[derive(Clone, Debug)]
pub(crate) struct DailyVwap {
    vwap: ta::Vwap,
    day: Option<i64>,
}

impl Indicator for DailyVwap {
    type Input = (f64, f64, i64);
    type Output = f64;
    fn update(&mut self, (src, vol, time): (f64, f64, i64)) -> f64 {
        let day = time.div_euclid(86_400_000);
        let new = self.day != Some(day);
        self.day = Some(day);
        self.vwap.update((src, vol, new))
    }
}

#[derive(Clone, Debug)]
pub(crate) enum BState {
    Sma(ta::Sma),
    Ema(ta::Ema),
    Rma(ta::Rma),
    Wma(ta::Wma),
    Hma(ta::Hma),
    Swma(ta::Swma),
    Alma(ta::Alma),
    Linreg(ta::Linreg),
    Vwma(ta::Vwma),
    Rsi(ta::Rsi),
    Macd(ta::Macd),
    Stoch(ta::Stoch),
    Cci(ta::Cci),
    Mfi(ta::Mfi),
    Change(ta::Change),
    Roc(ta::Roc),
    Tr(ta::Tr),
    Atr(ta::Atr),
    Bb(ta::Bb),
    Kc(ta::Kc),
    Dmi(ta::Dmi),
    Supertrend(ta::Supertrend),
    Sar(ta::Sar),
    Vwap(DailyVwap),
    Obv(ta::Obv),
    Cum(ta::Cum),
    Highest(ta::Highest),
    Lowest(ta::Lowest),
    Bars(ta::HighestBars),
    Cross(ta::Cross),
    Rising(ta::Rising),
    Falling(ta::Falling),
    Pivot(ta::Pivot),
    ValueWhen(ta::ValueWhen),
    BarsSince(ta::BarsSince),
    Stdev(ta::Stdev),
    Variance(ta::Variance),
    Dev(ta::Dev),
    Median(ta::Median),
    PercentRank(ta::PercentRank),
    Correlation(ta::Correlation),
    Cog(ta::Cog),
    Wpr(ta::Wpr),
    Tsi(ta::Tsi),
    Sum(Sum),
    FixNan(FixNan),
    Ext(Box<crate::state_ext::ExtState>),
}

fn f(args: &[Value], i: usize) -> f64 {
    args.get(i).map_or(f64::NAN, Value::f64)
}

fn b(args: &[Value], i: usize) -> bool {
    args.get(i).is_some_and(Value::truthy)
}

fn length(args: &[Value], i: usize, what: &str, allow_zero: bool) -> Result<usize, String> {
    let v = args.get(i).unwrap_or(&Value::Na);
    let n = match v {
        Value::Int(n) => Some(*n),
        Value::Float(x) if x.is_finite() => Some(*x as i64),
        _ => None,
    };
    match n {
        Some(n) if n > 0 || (allow_zero && n == 0) => {
            if n > 100_000 {
                Err(format!("the '{what}' argument ({n}) is too large"))
            } else {
                Ok(n as usize)
            }
        }
        Some(n) => Err(format!(
            "invalid value of the '{what}' argument ({n}); it must be > 0"
        )),
        None => Err(format!("the '{what}' argument is na")),
    }
}

fn int_or_na(x: f64) -> Value {
    if x.is_finite() {
        Value::Int(x as i64)
    } else {
        Value::Na
    }
}

fn tuple(items: &[f64]) -> Value {
    Value::Tuple(items.iter().map(|x| Value::float(*x)).collect())
}

impl BState {
    /// Creates the state on the first call, from the call's `simple` arguments.
    pub fn new(kind: StateKind, a: &[Value]) -> Result<BState, String> {
        use StateKind as K;
        let len1 = || length(a, 1, "length", false);
        let len0 = || length(a, 0, "length", false);
        Ok(match kind {
            K::Sma => BState::Sma(ta::Sma::new(len1()?)),
            K::Ema => BState::Ema(ta::Ema::new(len1()?)),
            K::Rma => BState::Rma(ta::Rma::new(len1()?)),
            K::Wma => BState::Wma(ta::Wma::new(len1()?)),
            K::Hma => BState::Hma(ta::Hma::new(len1()?)),
            K::Swma => BState::Swma(ta::Swma::new()),
            K::Alma => BState::Alma(ta::Alma::new(len1()?, f(a, 2), f(a, 3))),
            K::Linreg => {
                let off = a.get(2).map_or(0.0, Value::f64);
                BState::Linreg(ta::Linreg::new(
                    len1()?,
                    if off.is_finite() { off as i64 } else { 0 },
                ))
            }
            K::Vwma => BState::Vwma(ta::Vwma::new(len1()?)),
            K::Rsi => BState::Rsi(ta::Rsi::new(len1()?)),
            K::Macd => BState::Macd(ta::Macd::new(
                length(a, 1, "fastlen", false)?,
                length(a, 2, "slowlen", false)?,
                length(a, 3, "siglen", false)?,
            )),
            K::Stoch => BState::Stoch(ta::Stoch::new(length(a, 3, "length", false)?)),
            K::Cci => BState::Cci(ta::Cci::new(len1()?)),
            K::Mfi => BState::Mfi(ta::Mfi::new(len1()?)),
            K::Mom | K::Change => BState::Change(ta::Change::new(len1()?)),
            K::Roc => BState::Roc(ta::Roc::new(len1()?)),
            K::Tr | K::TrVar => BState::Tr(ta::Tr::new()),
            K::Atr => BState::Atr(ta::Atr::new(len0()?)),
            K::Bb | K::Bbw => BState::Bb(ta::Bb::new(len1()?, f(a, 2))),
            K::Kc | K::Kcw => BState::Kc(ta::Kc::new(len1()?, f(a, 2), b(a, 3))),
            K::Dmi => BState::Dmi(ta::Dmi::new(
                length(a, 0, "diLength", false)?,
                length(a, 1, "adxSmoothing", false)?,
            )),
            K::Supertrend => BState::Supertrend(ta::Supertrend::new(
                f(a, 0),
                length(a, 1, "atrPeriod", false)?,
            )),
            K::Sar => BState::Sar(ta::Sar::new(f(a, 0), f(a, 1), f(a, 2))),
            K::Vwap => BState::Vwap(DailyVwap {
                vwap: ta::Vwap::new(),
                day: None,
            }),
            K::Obv => BState::Obv(ta::Obv::new()),
            K::Cum => BState::Cum(ta::Cum::new()),
            K::Highest => BState::Highest(ta::Highest::new(len1()?)),
            K::HighestRev => BState::Highest(ta::Highest::new(len0()?)),
            K::Lowest => BState::Lowest(ta::Lowest::new(len1()?)),
            K::LowestRev => BState::Lowest(ta::Lowest::new(len0()?)),
            K::HighestBars => BState::Bars(ta::HighestBars::highest(len1()?)),
            K::HighestBarsRev => BState::Bars(ta::HighestBars::highest(len0()?)),
            K::LowestBars => BState::Bars(ta::HighestBars::lowest(len1()?)),
            K::LowestBarsRev => BState::Bars(ta::HighestBars::lowest(len0()?)),
            K::Crossover => BState::Cross(ta::Cross::new(ta::CrossKind::Over)),
            K::Crossunder => BState::Cross(ta::Cross::new(ta::CrossKind::Under)),
            K::Cross => BState::Cross(ta::Cross::new(ta::CrossKind::Either)),
            K::Rising => BState::Rising(ta::Rising::new(len1()?)),
            K::Falling => BState::Falling(ta::Falling::new(len1()?)),
            K::PivotHigh => BState::Pivot(ta::Pivot::high(
                length(a, 1, "leftbars", true)?,
                length(a, 2, "rightbars", true)?,
            )),
            K::PivotHighRev => BState::Pivot(ta::Pivot::high(
                length(a, 0, "leftbars", true)?,
                length(a, 1, "rightbars", true)?,
            )),
            K::PivotLow => BState::Pivot(ta::Pivot::low(
                length(a, 1, "leftbars", true)?,
                length(a, 2, "rightbars", true)?,
            )),
            K::PivotLowRev => BState::Pivot(ta::Pivot::low(
                length(a, 0, "leftbars", true)?,
                length(a, 1, "rightbars", true)?,
            )),
            K::ValueWhen => {
                BState::ValueWhen(ta::ValueWhen::new(length(a, 2, "occurrence", true)?))
            }
            K::BarsSince => BState::BarsSince(ta::BarsSince::new()),
            K::Stdev => BState::Stdev(ta::Stdev::new(len1()?, a.get(2).is_none_or(Value::truthy))),
            K::Variance => BState::Variance(ta::Variance::new(
                len1()?,
                a.get(2).is_none_or(Value::truthy),
            )),
            K::Dev => BState::Dev(ta::Dev::new(len1()?)),
            K::Median => BState::Median(ta::Median::new(len1()?)),
            K::PercentRank => BState::PercentRank(ta::PercentRank::new(len1()?)),
            K::Correlation => {
                BState::Correlation(ta::Correlation::new(length(a, 2, "length", false)?))
            }
            K::Cog => BState::Cog(ta::Cog::new(len1()?)),
            K::Wpr => BState::Wpr(ta::Wpr::new(len0()?)),
            K::Tsi => BState::Tsi(ta::Tsi::new(
                length(a, 1, "short_length", false)?,
                length(a, 2, "long_length", false)?,
            )),
            K::Sum => BState::Sum(Sum {
                buf: VecDeque::new(),
                len: len1()?,
            }),
            K::FixNan => BState::FixNan(FixNan(Value::Na)),
            K::Ext(k) => BState::Ext(Box::new(crate::state_ext::ExtState::new(k, a)?)),
        })
    }

    /// Feeds one call. `confirmed = false` evaluates without committing.
    pub fn step(&mut self, kind: StateKind, a: &[Value], c: bool) -> Value {
        use StateKind as K;
        let x = f(a, 0);
        match self {
            BState::Sma(s) => Value::float(s.step(x, c)),
            BState::Ema(s) => Value::float(s.step(x, c)),
            BState::Rma(s) => Value::float(s.step(x, c)),
            BState::Wma(s) => Value::float(s.step(x, c)),
            BState::Hma(s) => Value::float(s.step(x, c)),
            BState::Swma(s) => Value::float(s.step(x, c)),
            BState::Alma(s) => Value::float(s.step(x, c)),
            BState::Linreg(s) => Value::float(s.step(x, c)),
            BState::Vwma(s) => Value::float(s.step((x, f(a, 2)), c)),
            BState::Rsi(s) => Value::float(s.step(x, c)),
            BState::Macd(s) => {
                let o = s.step(x, c);
                tuple(&[o.macd, o.signal, o.hist])
            }
            BState::Stoch(s) => Value::float(s.step((x, f(a, 1), f(a, 2)), c)),
            BState::Cci(s) => Value::float(s.step(x, c)),
            BState::Mfi(s) => Value::float(s.step((x, f(a, 2)), c)),
            BState::Change(s) => Value::float(s.step(x, c)),
            BState::Roc(s) => Value::float(s.step(x, c)),
            BState::Tr(s) => {
                let (h, l, cl) = if kind == K::TrVar {
                    (0, 1, 2)
                } else {
                    (1, 2, 3)
                };
                Value::float(s.step((f(a, h), f(a, l), f(a, cl)), c))
            }
            BState::Atr(s) => Value::float(s.step((f(a, 1), f(a, 2), f(a, 3)), c)),
            BState::Bb(s) => {
                let o = s.step(x, c);
                if kind == K::Bbw {
                    Value::float(o.width())
                } else {
                    tuple(&[o.basis, o.upper, o.lower])
                }
            }
            BState::Kc(s) => {
                let o = s.step((x, f(a, 4), f(a, 5), f(a, 6)), c);
                if kind == K::Kcw {
                    Value::float(o.width())
                } else {
                    tuple(&[o.basis, o.upper, o.lower])
                }
            }
            BState::Dmi(s) => {
                let o = s.step((f(a, 2), f(a, 3), f(a, 4)), c);
                tuple(&[o.plus, o.minus, o.adx])
            }
            BState::Supertrend(s) => {
                s.set_factor(x);
                let o = s.step((f(a, 2), f(a, 3), f(a, 4)), c);
                Value::Tuple(vec![Value::float(o.value), int_or_na(o.direction)].into())
            }
            BState::Sar(s) => Value::float(s.step((f(a, 3), f(a, 4), f(a, 5)), c)),
            BState::Vwap(s) => {
                let t = match a.get(2) {
                    Some(Value::Int(t)) => *t,
                    _ => 0,
                };
                Value::float(s.step((x, f(a, 1), t), c))
            }
            BState::Obv(s) => Value::float(s.step((x, f(a, 1)), c)),
            BState::Cum(s) => Value::float(s.step(x, c)),
            BState::Highest(s) => Value::float(s.step(src_rev(kind, a), c)),
            BState::Lowest(s) => Value::float(s.step(src_rev(kind, a), c)),
            BState::Bars(s) => int_or_na(s.step(src_rev(kind, a), c)),
            BState::Cross(s) => Value::Bool(s.step((x, f(a, 1)), c)),
            BState::Rising(s) => Value::Bool(s.step(x, c)),
            BState::Falling(s) => Value::Bool(s.step(x, c)),
            BState::Pivot(s) => Value::float(s.step(src_rev(kind, a), c)),
            BState::ValueWhen(s) => Value::float(s.step((b(a, 0), f(a, 1)), c)),
            BState::BarsSince(s) => int_or_na(s.step(b(a, 0), c)),
            BState::Stdev(s) => Value::float(s.step(x, c)),
            BState::Variance(s) => Value::float(s.step(x, c)),
            BState::Dev(s) => Value::float(s.step(x, c)),
            BState::Median(s) => Value::float(s.step(x, c)),
            BState::PercentRank(s) => Value::float(s.step(x, c)),
            BState::Correlation(s) => Value::float(s.step((x, f(a, 1)), c)),
            BState::Cog(s) => Value::float(s.step(x, c)),
            BState::Wpr(s) => Value::float(s.step((f(a, 1), f(a, 2), f(a, 3)), c)),
            BState::Tsi(s) => Value::float(s.step(x, c)),
            BState::Sum(s) => Value::float(s.step(x, c)),
            BState::FixNan(s) => s.step(a.first().unwrap_or(&Value::Na), c),
            BState::Ext(s) => match kind {
                K::Ext(k) => s.step(k, a, c),
                _ => Value::Na,
            },
        }
    }
}

/// How a windowed function picks the bars it looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Span {
    /// The last `n` bars.
    Bars(usize),
    /// The last `n` bars on which the arguments with these indices are valid.
    Valid(usize, &'static [usize]),
}

/// The arguments that set the window of a function, by parameter index.
pub(crate) fn length_params(kind: StateKind) -> &'static [usize] {
    use crate::state_ext::ExtKind as X;
    use StateKind as K;
    match kind {
        K::Sma | K::Wma | K::Alma | K::Linreg | K::Vwma | K::Cci | K::Mfi | K::Mom | K::Roc => &[1],
        K::Bb | K::Bbw | K::Change | K::Rising | K::Falling | K::Stdev | K::Variance => &[1],
        K::Highest | K::Lowest | K::HighestBars | K::LowestBars | K::Dev | K::Median => &[1],
        K::PercentRank | K::Cog | K::Sum => &[1],
        K::HighestRev | K::LowestRev | K::HighestBarsRev | K::LowestBarsRev | K::Wpr => &[0],
        K::Stoch => &[3],
        K::Correlation => &[2],
        K::PivotHigh | K::PivotLow => &[1, 2],
        K::PivotHighRev | K::PivotLowRev => &[0, 1],
        K::Ext(
            X::Range
            | X::Mode
            | X::PercentileLinear
            | X::PercentileNearest
            | X::Cmo
            | X::ChangeInt
            | X::ChangeBool,
        ) => &[1],
        _ => &[],
    }
}

/// The bars `kind` needs to compute its value from scratch.
fn span(kind: StateKind, lens: &[usize]) -> Span {
    use crate::state_ext::ExtKind as X;
    use StateKind as K;
    let n = lens.iter().sum::<usize>();
    match kind {
        K::Sma | K::Wma | K::Cci | K::Bb | K::Bbw | K::Stdev | K::Variance => Span::Valid(n, &[0]),
        K::Dev | K::Median | K::Cog | K::Sum => Span::Valid(n, &[0]),
        K::Ext(X::Range | X::Mode) => Span::Valid(n, &[0]),
        K::Ext(X::Cmo) => Span::Valid(n + 1, &[0]),
        K::Vwma => Span::Valid(n, &[0, 2]),
        K::Mfi => Span::Valid(n + 1, &[0, 2]),
        K::Correlation => Span::Valid(n, &[0, 1]),
        K::Change | K::Mom | K::Roc | K::Rising | K::Falling | K::PercentRank => Span::Bars(n + 1),
        K::Ext(X::ChangeInt | X::ChangeBool) => Span::Bars(n + 1),
        K::PivotHigh | K::PivotLow | K::PivotHighRev | K::PivotLowRev => Span::Bars(n + 1),
        _ => Span::Bars(n),
    }
}

/// A windowed function whose length is a `series`: it keeps the arguments of
/// the past calls and computes each value from the bars its current length
/// covers, so the length may change on every bar. With a constant length the
/// result equals the incremental state's.
#[derive(Clone, Debug, Default)]
pub(crate) struct Rolling {
    rows: VecDeque<Box<[Value]>>,
}

impl Rolling {
    /// Feeds one call. `cap` limits the window and the arguments kept.
    pub fn step(
        &mut self,
        kind: StateKind,
        a: &[Value],
        confirmed: bool,
        cap: usize,
    ) -> Result<Value, String> {
        let out = self.value(kind, a, cap);
        if confirmed {
            if self.rows.len() >= cap {
                self.rows.pop_front();
            }
            self.rows.push_back(a.into());
        }
        out
    }

    fn value(&self, kind: StateKind, a: &[Value], cap: usize) -> Result<Value, String> {
        let params = length_params(kind);
        if params.iter().any(|&i| a.get(i).is_none_or(Value::is_na)) {
            return Ok(na_result(kind));
        }
        // Reports lengths that are not positive.
        let mut state = BState::new(kind, a)?;
        let lens: Vec<usize> = params.iter().map(|&i| f(a, i) as usize).collect();
        let (need, valid): (usize, &[usize]) = match span(kind, &lens) {
            Span::Bars(n) => (n, &[]),
            Span::Valid(n, cols) => (n, cols),
        };
        if need > cap {
            return Err(format!(
                "a window of {need} bars exceeds max_bars_back ({cap})"
            ));
        }
        let counts = |row: &[Value]| valid.iter().all(|&i| !f(row, i).is_nan());
        let mut left = need.saturating_sub(usize::from(counts(a)));
        let mut from = self.rows.len();
        while left > 0 && from > 0 {
            from -= 1;
            left -= usize::from(counts(&self.rows[from]));
        }
        for row in self.rows.range(from..) {
            state.step(kind, row, true);
        }
        Ok(state.step(kind, a, true))
    }
}

/// The result of a windowed function without a length.
fn na_result(kind: StateKind) -> Value {
    use crate::state_ext::ExtKind as X;
    match kind {
        StateKind::Bb => Value::Tuple(vec![Value::Na; 3].into()),
        StateKind::Rising | StateKind::Falling | StateKind::Ext(X::ChangeBool) => {
            Value::Bool(false)
        }
        _ => Value::Na,
    }
}

/// Source of the overloads whose source is a hidden trailing parameter.
fn src_rev(kind: StateKind, a: &[Value]) -> f64 {
    use StateKind as K;
    match kind {
        K::HighestRev | K::LowestRev | K::HighestBarsRev | K::LowestBarsRev => f(a, 1),
        K::PivotHighRev | K::PivotLowRev => f(a, 2),
        _ => f(a, 0),
    }
}
