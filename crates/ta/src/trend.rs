//! Trend and volume indicators: `dmi, adx, supertrend, sar, vwap, obv`.

use crate::stats::{Change, Cum};
use crate::{Atr, Indicator, Rma, Tr};

/// One DMI bar.
#[derive(Clone, Copy, Debug)]
pub struct DmiOut {
    pub plus: f64,
    pub minus: f64,
    pub adx: f64,
}

/// Directional movement index. Input is `(high, low, close)`.
///
/// Follows the documented Pine definition (directional movement smoothed with `rma`,
/// divided by the `rma` of the true range). Unlike Pine, `fixnan` is not applied: a `NaN`
/// input bar stays `NaN` in the output.
#[derive(Clone, Debug)]
pub struct Dmi {
    prev: (f64, f64),
    tr: Tr,
    tr_rma: Rma,
    plus_rma: Rma,
    minus_rma: Rma,
    adx_rma: Rma,
}

impl Dmi {
    pub fn new(di_len: usize, adx_smoothing: usize) -> Self {
        Self {
            prev: (f64::NAN, f64::NAN),
            tr: Tr::new(),
            tr_rma: Rma::new(di_len),
            plus_rma: Rma::new(di_len),
            minus_rma: Rma::new(di_len),
            adx_rma: Rma::new(adx_smoothing),
        }
    }
}

impl Indicator for Dmi {
    type Input = (f64, f64, f64);
    type Output = DmiOut;
    fn update(&mut self, (high, low, close): (f64, f64, f64)) -> DmiOut {
        let (ph, pl) = std::mem::replace(&mut self.prev, (high, low));
        let (up, down) = (high - ph, pl - low);
        let (plus_dm, minus_dm) = if up.is_nan() || down.is_nan() {
            (f64::NAN, f64::NAN)
        } else {
            (
                if up > down && up > 0.0 { up } else { 0.0 },
                if down > up && down > 0.0 { down } else { 0.0 },
            )
        };
        let tr = self.tr_rma.update(self.tr.update((high, low, close)));
        let plus = 100.0 * self.plus_rma.update(plus_dm) / tr;
        let minus = 100.0 * self.minus_rma.update(minus_dm) / tr;
        let sum = plus + minus;
        let dx = (plus - minus).abs() / if sum == 0.0 { 1.0 } else { sum };
        DmiOut {
            plus,
            minus,
            adx: 100.0 * self.adx_rma.update(dx),
        }
    }
}

/// One Supertrend bar. `direction` is `-1` in an up-trend (line below price) and `1` in a
/// down-trend; both are `NaN` during warm-up.
#[derive(Clone, Copy, Debug)]
pub struct SupertrendOut {
    pub value: f64,
    pub direction: f64,
}

/// Supertrend. Input is `(high, low, close)`.
#[derive(Clone, Debug)]
pub struct Supertrend {
    atr: Atr,
    factor: f64,
    prev_atr_valid: bool,
    prev_close: f64,
    prev_lower: f64,
    prev_upper: f64,
    prev_value: f64,
}

impl Supertrend {
    pub fn new(factor: f64, atr_len: usize) -> Self {
        Self {
            atr: Atr::new(atr_len),
            factor,
            prev_atr_valid: false,
            prev_close: f64::NAN,
            prev_lower: f64::NAN,
            prev_upper: f64::NAN,
            prev_value: f64::NAN,
        }
    }

    /// Changes the ATR multiplier from the next bar on (Pine allows a `series` factor).
    pub fn set_factor(&mut self, factor: f64) {
        self.factor = factor;
    }
}

impl Indicator for Supertrend {
    type Input = (f64, f64, f64);
    type Output = SupertrendOut;
    fn update(&mut self, (high, low, close): (f64, f64, f64)) -> SupertrendOut {
        let atr = self.atr.update((high, low, close));
        let mid = (high + low) / 2.0;
        let (mut upper, mut lower) = (mid + self.factor * atr, mid - self.factor * atr);
        // The bands only tighten while price stays inside them. With no previous band
        // (warm-up) the raw band is taken as is.
        if !self.prev_lower.is_nan()
            && !(lower > self.prev_lower || self.prev_close < self.prev_lower)
        {
            lower = self.prev_lower;
        }
        if !self.prev_upper.is_nan()
            && !(upper < self.prev_upper || self.prev_close > self.prev_upper)
        {
            upper = self.prev_upper;
        }
        let direction = if !self.prev_atr_valid {
            1.0
        } else if self.prev_value == self.prev_upper {
            if close > upper { -1.0 } else { 1.0 }
        } else if close < lower {
            1.0
        } else {
            -1.0
        };
        let value = if direction == -1.0 { lower } else { upper };

        self.prev_atr_valid = !atr.is_nan();
        self.prev_close = close;
        self.prev_lower = lower;
        self.prev_upper = upper;
        self.prev_value = value;
        if atr.is_nan() {
            SupertrendOut {
                value: f64::NAN,
                direction: f64::NAN,
            }
        } else {
            SupertrendOut { value, direction }
        }
    }
}

/// Parabolic SAR following Pine's documented algorithm. Input is `(high, low, close)`;
/// the first bar is `NaN`.
#[derive(Clone, Debug)]
pub struct Sar {
    start: f64,
    inc: f64,
    max: f64,
    bar: usize,
    result: f64,
    max_min: f64,
    accel: f64,
    below: bool,
    prev: [(f64, f64, f64); 2], // [bar-1, bar-2] as (high, low, close)
}

impl Sar {
    pub fn new(start: f64, inc: f64, max: f64) -> Self {
        Self {
            start,
            inc,
            max,
            bar: 0,
            result: f64::NAN,
            max_min: f64::NAN,
            accel: f64::NAN,
            below: false,
            prev: [(f64::NAN, f64::NAN, f64::NAN); 2],
        }
    }
}

impl Indicator for Sar {
    type Input = (f64, f64, f64);
    type Output = f64;
    fn update(&mut self, (high, low, close): (f64, f64, f64)) -> f64 {
        let (p1, p2) = (self.prev[0], self.prev[1]);
        let bar = self.bar;
        self.bar += 1;
        self.prev = [(high, low, close), p1];
        if bar == 0 {
            return f64::NAN;
        }
        let mut first_trend_bar = false;
        if bar == 1 {
            if close > p1.2 {
                self.below = true;
                self.max_min = high;
                self.result = p1.1;
            } else {
                self.below = false;
                self.max_min = low;
                self.result = p1.0;
            }
            first_trend_bar = true;
            self.accel = self.start;
        }
        self.result += self.accel * (self.max_min - self.result);
        if self.below {
            if self.result > low {
                first_trend_bar = true;
                self.below = false;
                self.result = high.max(self.max_min);
                self.max_min = low;
                self.accel = self.start;
            }
        } else if self.result < high {
            first_trend_bar = true;
            self.below = true;
            self.result = low.min(self.max_min);
            self.max_min = high;
            self.accel = self.start;
        }
        if !first_trend_bar {
            if self.below {
                if high > self.max_min {
                    self.max_min = high;
                    self.accel = (self.accel + self.inc).min(self.max);
                }
            } else if low < self.max_min {
                self.max_min = low;
                self.accel = (self.accel + self.inc).min(self.max);
            }
        }
        if self.below {
            self.result = self.result.min(p1.1);
            if bar > 1 {
                self.result = self.result.min(p2.1);
            }
        } else {
            self.result = self.result.max(p1.0);
            if bar > 1 {
                self.result = self.result.max(p2.0);
            }
        }
        self.result
    }
}

/// Anchored volume-weighted average price. Input is `(src, volume, new_session)`; the
/// accumulation restarts on every bar where `new_session` is `true`.
#[derive(Clone, Debug, Default)]
pub struct Vwap {
    pv: f64,
    vol: f64,
}

impl Vwap {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Indicator for Vwap {
    type Input = (f64, f64, bool);
    type Output = f64;
    fn update(&mut self, (src, volume, new_session): (f64, f64, bool)) -> f64 {
        if new_session {
            *self = Self::default();
        }
        if src.is_nan() || volume.is_nan() {
            return f64::NAN;
        }
        self.pv += src * volume;
        self.vol += volume;
        self.pv / self.vol
    }
}

/// On-balance volume. Input is `(close, volume)`; the first bar is `NaN`.
#[derive(Clone, Debug)]
pub struct Obv {
    change: Change,
    cum: Cum,
}

impl Obv {
    pub fn new() -> Self {
        Self {
            change: Change::new(1),
            cum: Cum::new(),
        }
    }
}

impl Default for Obv {
    fn default() -> Self {
        Self::new()
    }
}

impl Indicator for Obv {
    type Input = (f64, f64);
    type Output = f64;
    fn update(&mut self, (close, volume): (f64, f64)) -> f64 {
        let ch = self.change.update(close);
        let signed = if ch.is_nan() || ch == 0.0 {
            ch.abs() * 0.0
        } else {
            ch.signum() * volume
        };
        self.cum.update(signed)
    }
}

/// Returns `(di_plus, di_minus, adx)`.
pub fn dmi(
    high: &[f64],
    low: &[f64],
    close: &[f64],
    di_len: usize,
    adx_smoothing: usize,
) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let out = crate::run3(Dmi::new(di_len, adx_smoothing), high, low, close);
    (
        out.iter().map(|o| o.plus).collect(),
        out.iter().map(|o| o.minus).collect(),
        out.iter().map(|o| o.adx).collect(),
    )
}
pub fn adx(
    high: &[f64],
    low: &[f64],
    close: &[f64],
    di_len: usize,
    adx_smoothing: usize,
) -> Vec<f64> {
    dmi(high, low, close, di_len, adx_smoothing).2
}
/// Returns `(supertrend, direction)`.
pub fn supertrend(
    high: &[f64],
    low: &[f64],
    close: &[f64],
    factor: f64,
    atr_len: usize,
) -> (Vec<f64>, Vec<f64>) {
    let out = crate::run3(Supertrend::new(factor, atr_len), high, low, close);
    (
        out.iter().map(|o| o.value).collect(),
        out.iter().map(|o| o.direction).collect(),
    )
}
pub fn sar(high: &[f64], low: &[f64], close: &[f64], start: f64, inc: f64, max: f64) -> Vec<f64> {
    crate::run3(Sar::new(start, inc, max), high, low, close)
}
pub fn vwap(src: &[f64], volume: &[f64], new_session: &[bool]) -> Vec<f64> {
    let mut ind = Vwap::new();
    src.iter()
        .zip(volume)
        .zip(new_session)
        .map(|((&s, &v), &n)| ind.update((s, v, n)))
        .collect()
}
pub fn obv(close: &[f64], volume: &[f64]) -> Vec<f64> {
    crate::run2(Obv::new(), close, volume)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assert_series;

    const N: f64 = f64::NAN;

    #[test]
    fn dmi_hand_calc() {
        let (h, l, c) = ([10.0, 12.0, 13.0], [8.0, 9.0, 7.5], [9.0, 11.0, 12.0]);
        // +DM: -, 2, 0 ; -DM: -, 0, 1.5 ; tr: 2, 3, 5.5 ; rma(2) of tr: -, 2.5, 4
        // idx2: +DI = 100*1/4, -DI = 100*0.75/4, adx(1) = 100*6.25/43.75
        let (p, m, a) = dmi(&h, &l, &c, 2, 1);
        assert_series(&p, &[N, N, 25.0]);
        assert_series(&m, &[N, N, 18.75]);
        assert_series(&a, &[N, N, 100.0 / 7.0]);
        assert_series(&adx(&h, &l, &c, 2, 1), &a);
    }

    #[test]
    fn supertrend_hand_calc() {
        // hl2 9, 10.5, 11.5 ; atr(1) = tr = 2, 3, 3 ; factor 1
        // upper: 11, then held at 11 while close <= 11 ; lower: 7, 7.5, 8.5
        let (h, l, c) = ([10.0, 12.0, 13.0], [8.0, 9.0, 10.0], [9.0, 11.0, 12.5]);
        let (st, dir) = supertrend(&h, &l, &c, 1.0, 1);
        assert_series(&st, &[11.0, 11.0, 8.5]);
        assert_series(&dir, &[1.0, 1.0, -1.0]);
    }

    #[test]
    fn sar_hand_calc() {
        let h = [10.0, 11.0, 12.0, 13.0, 12.0];
        let l = [8.0, 9.0, 10.0, 11.0, 7.0];
        let c = [9.0, 10.0, 11.0, 12.0, 8.0];
        // bar1 rising: 8 + .02*(11-8) = 8.06, clamped to low[1] = 8 ; bar2 clamps to low[2] = 8
        // bar3: accel .04 -> 8 + .04*(12-8) = 8.16 ; bar4: low 7 < sar -> flip to max(high, 13) = 13
        assert_series(
            &sar(&h, &l, &c, 0.02, 0.02, 0.2),
            &[N, 8.0, 8.0, 8.16, 13.0],
        );
    }

    #[test]
    fn vwap_and_obv() {
        let (src, vol) = ([10.0, 20.0, 30.0], [1.0, 1.0, 2.0]);
        assert_series(
            &vwap(&src, &vol, &[true, false, false]),
            &[10.0, 15.0, 22.5],
        );
        assert_series(&vwap(&src, &vol, &[true, false, true]), &[10.0, 15.0, 30.0]);
        assert_series(
            &obv(&[1.0, 2.0, 2.0, 1.0], &[5.0, 6.0, 7.0, 8.0]),
            &[N, 6.0, 6.0, -2.0],
        );
    }
}
