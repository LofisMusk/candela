//! Stateful built-ins added for Pine v6 coverage that `candela-ta` does not
//! provide: `ta.range`, `ta.max`, `ta.min`, `ta.mode`, the percentiles,
//! `ta.rci`, `ta.cmo`, the volume indices (`ta.accdist`, `ta.iii`, `ta.nvi`,
//! `ta.pvi`, `ta.pvt`, `ta.wad`, `ta.wvad`), anchored `ta.vwap` (with
//! standard-deviation bands), `ta.change` / `ta.valuewhen` for non-float
//! types and `math.random`.
//!
//! Same contract as `state.rs`: one state per call site, arguments in
//! parameter order, and an unconfirmed update (`confirmed = false`) never
//! changes the state (it runs on a copy).

use std::collections::VecDeque;

use candela_ta::{Indicator, PivotPoints, PivotType, pivot_levels};

use crate::types::Value;

/// Which extension state a call site holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExtKind {
    /// `ta.range(source, length)`
    Range,
    /// `ta.max(source)`: all-time high.
    AllMax,
    /// `ta.min(source)`: all-time low.
    AllMin,
    /// `ta.mode(source, length)`
    Mode,
    /// `ta.percentile_linear_interpolation(source, length, percentage)`
    PercentileLinear,
    /// `ta.percentile_nearest_rank(source, length, percentage)`
    PercentileNearest,
    /// `ta.rci(source, length)`
    Rci,
    /// `ta.cmo(source, length)`
    Cmo,
    /// `ta.accdist` (high, low, close, volume)
    Accdist,
    /// `ta.iii` (high, low, close, volume)
    Iii,
    /// `ta.nvi` (close, volume)
    Nvi,
    /// `ta.pvi` (close, volume)
    Pvi,
    /// `ta.pvt` (close, volume)
    Pvt,
    /// `ta.wad` (high, low, close)
    Wad,
    /// `ta.wvad` (open, high, low, close, volume)
    Wvad,
    /// `ta.change(int source, length)`
    ChangeInt,
    /// `ta.change(bool source, length)`
    ChangeBool,
    /// `ta.valuewhen` for `int`, `bool`, `string` and `color`.
    ValueWhenAny,
    /// `ta.vwap(source, anchor)` (source, anchor, volume)
    VwapAnchored,
    /// `ta.vwap(source, anchor, stdev_mult)` (source, anchor, mult, volume)
    VwapBands,
    /// `math.random(min, max, seed)`
    Random,
    /// `ta.pivot_point_levels(type, anchor, developing)` (type, anchor,
    /// developing, open, high, low, close). Yields a tuple of the levels; the
    /// VM turns it into an array.
    PivotLevels,
}

/// Checks the arguments of `ta.pivot_point_levels`.
pub(crate) fn check_pivot_args(a: &[Value]) -> Result<PivotType, String> {
    let name = match a.first() {
        Some(Value::Str(s)) => s.to_string(),
        _ => "na".to_owned(),
    };
    let Some(kind) = PivotType::parse(&name) else {
        return Err(format!(
            "invalid type \"{name}\"; use \"Traditional\", \"Fibonacci\", \"Woodie\", \"Classic\", \
             \"DM\" or \"Camarilla\""
        ));
    };
    if kind == PivotType::Woodie && a.get(2).is_some_and(Value::truthy) {
        return Err("'developing' cannot be true when 'type' is \"Woodie\"".to_owned());
    }
    Ok(kind)
}

fn f(a: &[Value], i: usize) -> f64 {
    a.get(i).map_or(f64::NAN, Value::f64)
}

fn length(a: &[Value], i: usize, what: &str, allow_zero: bool) -> Result<usize, String> {
    let n = match a.get(i) {
        Some(Value::Int(n)) => Some(*n),
        Some(Value::Float(x)) if x.is_finite() => Some(*x as i64),
        _ => None,
    };
    match n {
        Some(n) if (n > 0 || (allow_zero && n == 0)) && n <= 100_000 => Ok(n as usize),
        Some(n) if n > 100_000 => Err(format!("the '{what}' argument ({n}) is too large")),
        Some(n) => Err(format!(
            "invalid value of the '{what}' argument ({n}); it must be > 0"
        )),
        None => Err(format!("the '{what}' argument is na")),
    }
}

/// A fixed-length window of the last values.
#[derive(Clone, Debug)]
pub(crate) struct Win<T> {
    buf: VecDeque<T>,
    len: usize,
}

impl<T: Clone> Win<T> {
    fn new(len: usize) -> Self {
        Self {
            buf: VecDeque::with_capacity(len),
            len,
        }
    }

    fn push(&mut self, x: T) {
        if self.buf.len() == self.len {
            self.buf.pop_front();
        }
        self.buf.push_back(x);
    }

    fn full(&self) -> bool {
        self.buf.len() == self.len
    }
}

impl Win<f64> {
    /// Pushes `x` unless it is `na`: the window holds the last valid values.
    fn push_valid(&mut self, x: f64) {
        if !x.is_nan() {
            self.push(x);
        }
    }

    /// The valid values of a full window, if there are any.
    fn valid_values(&self) -> Option<Vec<f64>> {
        let v: Vec<f64> = self.buf.iter().copied().filter(|x| !x.is_nan()).collect();
        (self.full() && !v.is_empty()).then_some(v)
    }

    /// The window when it is full and holds no `na`.
    fn values(&self) -> Option<Vec<f64>> {
        (self.full() && self.buf.iter().all(|x| !x.is_nan()))
            .then(|| self.buf.iter().copied().collect())
    }
}

#[derive(Clone, Debug)]
pub(crate) enum ExtState {
    Window(Win<f64>),
    Extreme(f64),
    /// Running value and the previous close/volume/value.
    Running {
        value: f64,
        prev_close: f64,
        prev_volume: f64,
    },
    Cmo {
        prev: f64,
        gains: Win<f64>,
        losses: Win<f64>,
    },
    Change(Win<Value>),
    ValueWhen {
        occurrence: usize,
        hits: VecDeque<Value>,
    },
    Vwap {
        sum_v: f64,
        sum_pv: f64,
        sum_p2v: f64,
        started: bool,
    },
    Random(u64),
    Pivots(PivotPoints),
}

/// xorshift64* step.
fn next_random(state: &mut u64) -> f64 {
    let mut x = *state;
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    *state = x;
    let r = x.wrapping_mul(0x2545_F491_4F6C_DD1D);
    (r >> 11) as f64 / (1u64 << 53) as f64
}

impl ExtState {
    /// Creates the state on the first call.
    pub(crate) fn new(kind: ExtKind, a: &[Value]) -> Result<ExtState, String> {
        use ExtKind as K;
        let running = || ExtState::Running {
            value: f64::NAN,
            prev_close: f64::NAN,
            prev_volume: f64::NAN,
        };
        Ok(match kind {
            K::PivotLevels => ExtState::Pivots(PivotPoints::new()),
            K::Range | K::Mode | K::PercentileLinear | K::PercentileNearest | K::Rci => {
                ExtState::Window(Win::new(length(a, 1, "length", false)?))
            }
            K::AllMax => ExtState::Extreme(f64::NEG_INFINITY),
            K::AllMin => ExtState::Extreme(f64::INFINITY),
            K::Cmo => {
                let n = length(a, 1, "length", false)?;
                ExtState::Cmo {
                    prev: f64::NAN,
                    gains: Win::new(n),
                    losses: Win::new(n),
                }
            }
            K::Accdist | K::Iii | K::Pvt | K::Wad | K::Wvad => running(),
            K::Nvi | K::Pvi => running(),
            K::ChangeInt | K::ChangeBool => {
                ExtState::Change(Win::new(length(a, 1, "length", true)? + 1))
            }
            K::ValueWhenAny => ExtState::ValueWhen {
                occurrence: length(a, 2, "occurrence", true)?,
                hits: VecDeque::new(),
            },
            K::VwapAnchored | K::VwapBands => ExtState::Vwap {
                sum_v: 0.0,
                sum_pv: 0.0,
                sum_p2v: 0.0,
                started: false,
            },
            K::Random => {
                let seed = match a.get(2) {
                    Some(Value::Int(s)) => *s as u64,
                    _ => 0x853C_49E6_748F_EA9B,
                };
                // Mix the seed so small seeds give unrelated sequences.
                let mut s = seed ^ 0x9E37_79B9_7F4A_7C15;
                next_random(&mut s);
                ExtState::Random(s.max(1))
            }
        })
    }

    /// Feeds one call; an unconfirmed call runs on a copy of the state.
    pub(crate) fn step(&mut self, kind: ExtKind, a: &[Value], confirmed: bool) -> Value {
        if confirmed {
            self.update(kind, a)
        } else {
            self.clone().update(kind, a)
        }
    }

    fn update(&mut self, kind: ExtKind, a: &[Value]) -> Value {
        use ExtKind as K;
        let x = f(a, 0);
        match (self, kind) {
            (ExtState::Window(w), K::Range) => {
                w.push_valid(x);
                Value::float(w.values().map_or(f64::NAN, |v| {
                    let hi = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                    let lo = v.iter().copied().fold(f64::INFINITY, f64::min);
                    hi - lo
                }))
            }
            (ExtState::Window(w), K::Mode) => {
                w.push_valid(x);
                Value::float(w.values().map_or(f64::NAN, |v| mode(&v)))
            }
            (ExtState::Window(w), K::PercentileLinear | K::PercentileNearest) => {
                w.push(x);
                let p = f(a, 2);
                let values = if kind == K::PercentileNearest {
                    w.valid_values()
                } else {
                    w.values()
                };
                Value::float(match values {
                    Some(mut v) if !p.is_nan() => {
                        v.sort_by(f64::total_cmp);
                        if kind == K::PercentileLinear {
                            percentile_linear(&v, p)
                        } else {
                            percentile_nearest(&v, p)
                        }
                    }
                    _ => f64::NAN,
                })
            }
            (ExtState::Window(w), K::Rci) => {
                w.push(x);
                Value::float(w.values().map_or(f64::NAN, |v| rci(&v)))
            }
            (ExtState::Extreme(m), K::AllMax) => {
                if x > *m {
                    *m = x;
                }
                Value::float(if m.is_finite() { *m } else { f64::NAN })
            }
            (ExtState::Extreme(m), K::AllMin) => {
                if x < *m {
                    *m = x;
                }
                Value::float(if m.is_finite() { *m } else { f64::NAN })
            }
            (
                ExtState::Cmo {
                    prev,
                    gains,
                    losses,
                },
                K::Cmo,
            ) => {
                if !x.is_nan() {
                    let mom = x - *prev;
                    *prev = x;
                    gains.push(if mom >= 0.0 { mom } else { 0.0 });
                    losses.push(if mom >= 0.0 { 0.0 } else { -mom });
                }
                Value::float(match (gains.values(), losses.values()) {
                    (Some(g), Some(l)) => {
                        let (g, l): (f64, f64) = (g.iter().sum(), l.iter().sum());
                        if g + l == 0.0 {
                            f64::NAN
                        } else {
                            100.0 * (g - l) / (g + l)
                        }
                    }
                    _ => f64::NAN,
                })
            }
            (
                ExtState::Running {
                    value,
                    prev_close,
                    prev_volume,
                },
                k,
            ) => Value::float(running(k, a, value, prev_close, prev_volume)),
            (ExtState::Change(w), K::ChangeInt | K::ChangeBool) => {
                w.push(a.first().cloned().unwrap_or(Value::Na));
                if !w.full() {
                    return Value::Na;
                }
                let (old, cur) = (&w.buf[0], &w.buf[w.buf.len() - 1]);
                match (kind, old, cur) {
                    (K::ChangeInt, Value::Int(o), Value::Int(c)) => Value::Int(c.wrapping_sub(*o)),
                    (K::ChangeBool, Value::Bool(o), Value::Bool(c)) => Value::Bool(o != c),
                    (K::ChangeBool, _, _) => Value::Bool(false),
                    _ => Value::Na,
                }
            }
            (ExtState::ValueWhen { occurrence, hits }, K::ValueWhenAny) => {
                if a.first().is_some_and(Value::truthy) {
                    hits.push_front(a.get(1).cloned().unwrap_or(Value::Na));
                    hits.truncate(*occurrence + 1);
                }
                hits.get(*occurrence).cloned().unwrap_or(Value::Na)
            }
            (
                ExtState::Vwap {
                    sum_v,
                    sum_pv,
                    sum_p2v,
                    started,
                },
                K::VwapAnchored | K::VwapBands,
            ) => {
                let anchor = a.get(1).is_some_and(Value::truthy);
                let vol = f(a, if kind == K::VwapBands { 3 } else { 2 });
                if anchor || !*started {
                    *sum_v = 0.0;
                    *sum_pv = 0.0;
                    *sum_p2v = 0.0;
                    *started = true;
                }
                if !x.is_nan() && !vol.is_nan() {
                    *sum_v += vol;
                    *sum_pv += x * vol;
                    *sum_p2v += x * x * vol;
                }
                let vwap = if *sum_v == 0.0 {
                    f64::NAN
                } else {
                    *sum_pv / *sum_v
                };
                if kind == K::VwapAnchored {
                    return Value::float(vwap);
                }
                let dev = if *sum_v == 0.0 {
                    f64::NAN
                } else {
                    (*sum_p2v / *sum_v - vwap * vwap).max(0.0).sqrt()
                };
                let mult = f(a, 2);
                Value::Tuple(
                    vec![
                        Value::float(vwap),
                        Value::float(vwap + mult * dev),
                        Value::float(vwap - mult * dev),
                    ]
                    .into(),
                )
            }
            (ExtState::Pivots(s), K::PivotLevels) => {
                let anchor = a.get(1).is_some_and(Value::truthy);
                let p = s.update((anchor, f(a, 3), f(a, 4), f(a, 5), f(a, 6)));
                let period = if a.get(2).is_some_and(Value::truthy) {
                    Some(p.developing)
                } else {
                    p.completed
                };
                let levels = match (check_pivot_args(a), period) {
                    (Ok(kind), Some(p)) => pivot_levels(kind, &p),
                    _ => [f64::NAN; 11],
                };
                Value::Tuple(levels.iter().map(|x| Value::float(*x)).collect())
            }
            (ExtState::Random(s), K::Random) => {
                let (lo, hi) = (
                    a.first().map_or(0.0, Value::f64),
                    a.get(1).map_or(1.0, Value::f64),
                );
                let u = next_random(s);
                Value::float(lo + (hi - lo) * u)
            }
            _ => Value::Na,
        }
    }
}

/// The volume-based running indicators.
fn running(
    k: ExtKind,
    a: &[Value],
    value: &mut f64,
    prev_close: &mut f64,
    prev_vol: &mut f64,
) -> f64 {
    use ExtKind as K;
    match k {
        K::Accdist => {
            let (h, l, c, v) = (f(a, 0), f(a, 1), f(a, 2), f(a, 3));
            let mfm = if h == l {
                0.0
            } else {
                ((c - l) - (h - c)) / (h - l)
            };
            let add = mfm * v;
            if !add.is_nan() {
                *value = if value.is_nan() { add } else { *value + add };
            }
            *value
        }
        K::Iii => {
            let (h, l, c, v) = (f(a, 0), f(a, 1), f(a, 2), f(a, 3));
            let d = (h - l) * v;
            if d == 0.0 {
                f64::NAN
            } else {
                (2.0 * c - h - l) / d
            }
        }
        K::Wvad => {
            let (o, h, l, c, v) = (f(a, 0), f(a, 1), f(a, 2), f(a, 3), f(a, 4));
            if h == l {
                f64::NAN
            } else {
                (c - o) / (h - l) * v
            }
        }
        K::Nvi | K::Pvi => {
            let (c, v) = (f(a, 0), f(a, 1));
            let prev = if value.is_nan() || *value == 0.0 {
                1.0
            } else {
                *value
            };
            let take = if k == K::Nvi {
                v < *prev_vol
            } else {
                v > *prev_vol
            };
            *value = if c.is_nan() || c == 0.0 || prev_close.is_nan() || *prev_close == 0.0 {
                prev
            } else if take {
                prev + (c - *prev_close) / *prev_close * prev
            } else {
                prev
            };
            *prev_close = c;
            *prev_vol = v;
            *value
        }
        K::Pvt => {
            let (c, v) = (f(a, 0), f(a, 1));
            let add = (c - *prev_close) / *prev_close * v;
            *prev_close = c;
            if !add.is_nan() {
                *value = if value.is_nan() { add } else { *value + add };
            }
            *value
        }
        K::Wad => {
            let (h, l, c) = (f(a, 0), f(a, 1), f(a, 2));
            let pc = *prev_close;
            *prev_close = c;
            if pc.is_nan() {
                return f64::NAN;
            }
            let true_high = h.max(pc);
            let true_low = l.min(pc);
            let gain = if c > pc {
                c - true_low
            } else if c < pc {
                c - true_high
            } else {
                0.0
            };
            if !gain.is_nan() {
                *value = if value.is_nan() { gain } else { *value + gain };
            }
            *value
        }
        _ => f64::NAN,
    }
}

/// Most frequent value; ties (and no repeats) give the smallest one.
fn mode(v: &[f64]) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    let (mut best, mut best_n) = (f64::NAN, 0usize);
    let mut i = 0;
    while i < s.len() {
        let mut j = i;
        while j < s.len() && s[j] == s[i] {
            j += 1;
        }
        if j - i > best_n {
            best = s[i];
            best_n = j - i;
        }
        i = j;
    }
    best
}

/// Linear interpolation between the closest ranks: `p` percent of the way
/// from the smallest (rank 0) to the largest (rank n − 1) value.
fn percentile_linear(sorted: &[f64], p: f64) -> f64 {
    let n = sorted.len();
    if n == 0 {
        return f64::NAN;
    }
    let pos = (p.clamp(0.0, 100.0) / 100.0) * (n - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    sorted[lo] + (sorted[hi] - sorted[lo]) * (pos - lo as f64)
}

/// The value at rank `ceil(p / 100 × n)` (at least 1).
fn percentile_nearest(sorted: &[f64], p: f64) -> f64 {
    let n = sorted.len();
    if n == 0 {
        return f64::NAN;
    }
    let rank = ((p.clamp(0.0, 100.0) / 100.0) * n as f64).ceil() as usize;
    sorted[rank.clamp(1, n) - 1]
}

/// Average ranks (1 = largest), ties share the mean rank.
fn ranks_desc(v: &[f64]) -> Vec<f64> {
    let mut idx: Vec<usize> = (0..v.len()).collect();
    idx.sort_by(|&a, &b| v[b].total_cmp(&v[a]));
    let mut ranks = vec![0.0; v.len()];
    let mut i = 0;
    while i < idx.len() {
        let mut j = i;
        while j + 1 < idx.len() && v[idx[j + 1]] == v[idx[i]] {
            j += 1;
        }
        let r = (i + j) as f64 / 2.0 + 1.0;
        for k in &idx[i..=j] {
            ranks[*k] = r;
        }
        i = j + 1;
    }
    ranks
}

/// Rank correlation index: Spearman's correlation between the price ranks
/// (highest = 1) and the time ranks (newest = 1), times 100.
fn rci(window: &[f64]) -> f64 {
    let n = window.len();
    if n < 2 {
        return f64::NAN;
    }
    let price = ranks_desc(window);
    let d2: f64 = price
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let time_rank = (n - i) as f64; // the last value is the newest
            (time_rank - p).powi(2)
        })
        .sum();
    let n = n as f64;
    (1.0 - 6.0 * d2 / (n * (n * n - 1.0))) * 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(kind: ExtKind, params: &[Value], xs: &[Vec<Value>]) -> Vec<Value> {
        let mut first = xs[0].clone();
        first.extend_from_slice(params);
        let mut st = ExtState::new(kind, &first).unwrap_or(ExtState::Extreme(0.0));
        xs.iter()
            .map(|x| {
                let mut a = x.clone();
                a.extend_from_slice(params);
                // A preview must not change the state.
                let peek = st.step(kind, &a, false);
                let v = st.step(kind, &a, true);
                assert_eq!(format!("{peek:?}"), format!("{v:?}"));
                v
            })
            .collect()
    }

    fn fl(xs: &[f64]) -> Vec<Vec<Value>> {
        xs.iter().map(|x| vec![Value::float(*x)]).collect()
    }

    fn nums(v: &[Value]) -> Vec<f64> {
        v.iter().map(Value::f64).collect()
    }

    fn assert_close(a: &[f64], b: &[f64]) {
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(b) {
            assert!(
                (x.is_nan() && y.is_nan()) || (x - y).abs() < 1e-9,
                "{a:?} != {b:?}"
            );
        }
    }

    #[test]
    fn range_max_min_mode() {
        let xs = fl(&[3.0, 1.0, 4.0, 1.0, 5.0]);
        let r = run(ExtKind::Range, &[Value::Int(3)], &xs);
        assert_close(&nums(&r), &[f64::NAN, f64::NAN, 3.0, 3.0, 4.0]);
        let m = run(ExtKind::AllMax, &[], &xs);
        assert_close(&nums(&m), &[3.0, 3.0, 4.0, 4.0, 5.0]);
        let m = run(ExtKind::AllMin, &[], &fl(&[f64::NAN, 2.0, 3.0, 1.0]));
        assert_close(&nums(&m), &[f64::NAN, 2.0, 2.0, 1.0]);
        let m = run(
            ExtKind::Mode,
            &[Value::Int(4)],
            &fl(&[2.0, 7.0, 7.0, 2.0, 9.0]),
        );
        // [2,7,7,2] → tie → 2; [7,7,2,9] → 7.
        assert_close(&nums(&m), &[f64::NAN, f64::NAN, f64::NAN, 2.0, 7.0]);
    }

    #[test]
    fn percentiles() {
        let xs = fl(&[15.0, 20.0, 35.0, 40.0, 50.0]);
        let p = [Value::Int(5), Value::Float(40.0)];
        let lin = run(ExtKind::PercentileLinear, &p, &xs);
        // pos = 0.4 * 4 = 1.6 → 20 + 0.6 * 15 = 29
        assert_close(&nums(&lin)[4..], &[29.0]);
        let near = run(ExtKind::PercentileNearest, &p, &xs);
        // rank = ceil(0.4 * 5) = 2 → 20
        assert_close(&nums(&near)[4..], &[20.0]);
    }

    #[test]
    fn rci_and_cmo() {
        let up = run(ExtKind::Rci, &[Value::Int(4)], &fl(&[1.0, 2.0, 3.0, 4.0]));
        assert_close(&nums(&up)[3..], &[100.0]);
        let down = run(ExtKind::Rci, &[Value::Int(4)], &fl(&[4.0, 3.0, 2.0, 1.0]));
        assert_close(&nums(&down)[3..], &[-100.0]);
        // Changes: +2, -1, +3 → gains 5, losses 1 → 100 * 4 / 6.
        let c = run(
            ExtKind::Cmo,
            &[Value::Int(3)],
            &fl(&[10.0, 12.0, 11.0, 14.0]),
        );
        assert_close(&nums(&c), &[f64::NAN, f64::NAN, f64::NAN, 400.0 / 6.0]);
    }

    #[test]
    fn volume_indices() {
        let bars = |rows: &[[f64; 4]]| -> Vec<Vec<Value>> {
            rows.iter()
                .map(|r| r.iter().map(|x| Value::float(*x)).collect())
                .collect()
        };
        // high, low, close, volume
        let hlcv = bars(&[[10.0, 8.0, 9.5, 100.0], [11.0, 9.0, 9.0, 200.0]]);
        let ad = run(ExtKind::Accdist, &[], &hlcv);
        // mfm1 = (1.5 - 0.5) / 2 = 0.5 → 50; mfm2 = (0 - 2) / 2 = -1 → -200.
        assert_close(&nums(&ad), &[50.0, -150.0]);
        let iii = run(ExtKind::Iii, &[], &hlcv);
        assert_close(&nums(&iii), &[1.0 / 200.0, -2.0 / 400.0]);
        let cv = |rows: &[[f64; 2]]| -> Vec<Vec<Value>> {
            rows.iter()
                .map(|r| r.iter().map(|x| Value::float(*x)).collect())
                .collect()
        };
        let data = cv(&[[10.0, 100.0], [11.0, 50.0], [12.0, 80.0]]);
        let nvi = run(ExtKind::Nvi, &[], &data);
        // bar 2: volume fell → 1 + 0.1; bar 3: rose → unchanged.
        assert_close(&nums(&nvi), &[1.0, 1.1, 1.1]);
        let pvi = run(ExtKind::Pvi, &[], &data);
        assert_close(&nums(&pvi), &[1.0, 1.0, 1.0 + 1.0 / 11.0]);
        let pvt = run(ExtKind::Pvt, &[], &data);
        assert_close(&nums(&pvt), &[f64::NAN, 5.0, 5.0 + 80.0 / 11.0]);
        let hlc = bars(&[
            [10.0, 8.0, 9.0, 0.0],
            [11.0, 9.5, 10.5, 0.0],
            [10.0, 7.0, 8.0, 0.0],
        ]);
        let wad = run(ExtKind::Wad, &[], &hlc);
        // bar 2: up, true low = min(9.5, 9) = 9 → 1.5; bar 3: down, true high = max(10, 10.5) → -2.5
        assert_close(&nums(&wad), &[f64::NAN, 1.5, -1.0]);
    }

    #[test]
    fn typed_change_and_valuewhen() {
        let ints: Vec<Vec<Value>> = [5, 7, 4].iter().map(|x| vec![Value::Int(*x)]).collect();
        let c = run(ExtKind::ChangeInt, &[Value::Int(1)], &ints);
        assert_eq!(c, vec![Value::Na, Value::Int(2), Value::Int(-3)]);
        let bools: Vec<Vec<Value>> = [true, true, false]
            .iter()
            .map(|x| vec![Value::Bool(*x)])
            .collect();
        let c = run(ExtKind::ChangeBool, &[Value::Int(1)], &bools);
        assert_eq!(c, vec![Value::Na, Value::Bool(false), Value::Bool(true)]);
        let rows: Vec<Vec<Value>> = [(true, "a"), (false, "b"), (true, "c")]
            .iter()
            .map(|(c, s)| vec![Value::Bool(*c), Value::str(s)])
            .collect();
        let v = run(ExtKind::ValueWhenAny, &[Value::Int(1)], &rows);
        assert_eq!(v, vec![Value::Na, Value::Na, Value::str("a")]);
    }

    #[test]
    fn anchored_vwap_with_bands() {
        let rows: Vec<Vec<Value>> = [(10.0, true, 1.0), (20.0, false, 1.0), (30.0, true, 2.0)]
            .iter()
            .map(|(p, a, v)| {
                vec![
                    Value::Float(*p),
                    Value::Bool(*a),
                    Value::Float(2.0),
                    Value::Float(*v),
                ]
            })
            .collect();
        let mut st = ExtState::new(ExtKind::VwapBands, &rows[0]).unwrap_or(ExtState::Extreme(0.0));
        let out: Vec<Value> = rows
            .iter()
            .map(|r| st.step(ExtKind::VwapBands, r, true))
            .collect();
        // bar 2: vwap 15, stdev 5 → bands 25 / 5; bar 3 re-anchors.
        assert_eq!(
            out[1],
            Value::Tuple(vec![Value::Float(15.0), Value::Float(25.0), Value::Float(5.0)].into())
        );
        assert_eq!(
            out[2],
            Value::Tuple(vec![Value::Float(30.0), Value::Float(30.0), Value::Float(30.0)].into())
        );
    }

    #[test]
    fn random_is_deterministic_and_bounded() {
        let params = [Value::Float(5.0), Value::Float(10.0), Value::Int(42)];
        let mut a = ExtState::new(ExtKind::Random, &params).unwrap_or(ExtState::Extreme(0.0));
        let mut b = a.clone();
        for _ in 0..100 {
            let x = a.step(ExtKind::Random, &params, true);
            assert_eq!(x, b.step(ExtKind::Random, &params, true));
            let v = x.f64();
            assert!((5.0..10.0).contains(&v));
        }
    }
}
