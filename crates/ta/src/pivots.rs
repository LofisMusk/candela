//! Pivot point levels (`ta.pivot_point_levels`): support and resistance derived from the
//! open, high, low and close of the previous period.

use crate::Indicator;

/// The levels `[P, R1, S1, R2, S2, R3, S3, R4, S4, R5, S5]`; the ones a type does not define
/// are `NaN`.
pub type PivotLevels = [f64; 11];

/// The formula set of the levels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PivotType {
    /// Five levels on each side from P and the range.
    Traditional,
    /// P plus and minus 0.382, 0.618 and 1 times the range.
    Fibonacci,
    /// P weighted with the open of the next period.
    Woodie,
    /// Four levels on each side in steps of the range.
    Classic,
    /// DeMark: only P, R1 and S1.
    Dm,
    /// Levels around the close.
    Camarilla,
}

impl PivotType {
    /// Parses Pine's `type` argument (`"Traditional"`, `"DM"`, ...).
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "Traditional" => Self::Traditional,
            "Fibonacci" => Self::Fibonacci,
            "Woodie" => Self::Woodie,
            "Classic" => Self::Classic,
            "DM" => Self::Dm,
            "Camarilla" => Self::Camarilla,
            _ => return None,
        })
    }
}

/// Prices of the period the levels are computed from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PivotPeriod {
    /// Open of its first bar.
    pub open: f64,
    /// Highest high.
    pub high: f64,
    /// Lowest low.
    pub low: f64,
    /// Close of its last bar.
    pub close: f64,
    /// Open of the period that follows (only Woodie uses it).
    pub next_open: f64,
}

/// The levels of one period.
pub fn pivot_levels(kind: PivotType, p: &PivotPeriod) -> PivotLevels {
    let (h, l, c) = (p.high, p.low, p.close);
    let range = h - l;
    let mut out = [f64::NAN; 11];
    let mut set = |values: &[f64]| out[..values.len()].copy_from_slice(values);
    let pivot = (h + l + c) / 3.0;
    match kind {
        PivotType::Traditional => set(&[
            pivot,
            2.0 * pivot - l,
            2.0 * pivot - h,
            pivot + range,
            pivot - range,
            2.0 * pivot + (h - 2.0 * l),
            2.0 * pivot - (2.0 * h - l),
            3.0 * pivot + (h - 3.0 * l),
            3.0 * pivot - (3.0 * h - l),
            4.0 * pivot + (h - 4.0 * l),
            4.0 * pivot - (4.0 * h - l),
        ]),
        PivotType::Fibonacci => set(&[
            pivot,
            pivot + 0.382 * range,
            pivot - 0.382 * range,
            pivot + 0.618 * range,
            pivot - 0.618 * range,
            pivot + range,
            pivot - range,
        ]),
        PivotType::Woodie => {
            let pivot = (h + l + 2.0 * p.next_open) / 4.0;
            let r3 = h + 2.0 * (pivot - l);
            let s3 = l - 2.0 * (h - pivot);
            set(&[
                pivot,
                2.0 * pivot - l,
                2.0 * pivot - h,
                pivot + range,
                pivot - range,
                r3,
                s3,
                r3 + range,
                s3 - range,
            ]);
        }
        PivotType::Classic => set(&[
            pivot,
            2.0 * pivot - l,
            2.0 * pivot - h,
            pivot + range,
            pivot - range,
            pivot + 2.0 * range,
            pivot - 2.0 * range,
            pivot + 3.0 * range,
            pivot - 3.0 * range,
        ]),
        PivotType::Dm => {
            let x = if p.open == c {
                h + l + 2.0 * c
            } else if c > p.open {
                2.0 * h + l + c
            } else {
                2.0 * l + h + c
            };
            set(&[x / 4.0, x / 2.0 - l, x / 2.0 - h]);
        }
        PivotType::Camarilla => {
            let step = |d: f64| 1.1 * range / d;
            let r5 = h / l * c;
            set(&[
                pivot,
                c + step(12.0),
                c - step(12.0),
                c + step(6.0),
                c - step(6.0),
                c + step(4.0),
                c - step(4.0),
                c + step(2.0),
                c - step(2.0),
                r5,
                c - (r5 - c),
            ]);
        }
    }
    out
}

/// Input of one bar: `(anchor, open, high, low, close)`. An anchor starts a new period.
pub type PivotInput = (bool, f64, f64, f64, f64);

/// The periods after one bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PivotPeriods {
    /// The last completed period (`None` before the first anchor).
    pub completed: Option<PivotPeriod>,
    /// The current period up to this bar (`next_open` is `NaN`).
    pub developing: PivotPeriod,
}

/// Collects the periods between anchors.
#[derive(Clone, Copy, Debug, Default)]
pub struct PivotPoints {
    completed: Option<PivotPeriod>,
    current: Option<PivotPeriod>,
}

impl PivotPoints {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Indicator for PivotPoints {
    type Input = PivotInput;
    type Output = PivotPeriods;
    fn update(&mut self, (anchor, open, high, low, close): PivotInput) -> PivotPeriods {
        if anchor && let Some(mut done) = self.current.take() {
            done.next_open = open;
            self.completed = Some(done);
        }
        let current = match self.current {
            // `f64::max` skips a NaN bar.
            Some(p) => PivotPeriod {
                high: p.high.max(high),
                low: p.low.min(low),
                close: if close.is_nan() { p.close } else { close },
                ..p
            },
            None => PivotPeriod {
                open,
                high,
                low,
                close,
                next_open: f64::NAN,
            },
        };
        self.current = Some(current);
        PivotPeriods {
            completed: self.completed,
            developing: current,
        }
    }
}

/// `ta.pivot_point_levels` over a history: the levels of the last completed period, or of the
/// current one so far with `developing` (Woodie levels never develop and are `NaN` then).
pub fn pivot_point_levels(
    kind: PivotType,
    bars: &[PivotInput],
    developing: bool,
) -> Vec<PivotLevels> {
    let mut state = PivotPoints::new();
    bars.iter()
        .map(|&bar| {
            let p = state.update(bar);
            let period = if developing {
                Some(p.developing)
            } else {
                p.completed
            };
            period.map_or([f64::NAN; 11], |p| pivot_levels(kind, &p))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assert_series;

    const N: f64 = f64::NAN;

    fn period() -> PivotPeriod {
        // P = (120 + 90 + 105) / 3 = 105, range 30
        PivotPeriod {
            open: 100.0,
            high: 120.0,
            low: 90.0,
            close: 105.0,
            next_open: 110.0,
        }
    }

    #[test]
    fn levels_of_every_type() {
        let p = period();
        assert_series(
            &pivot_levels(PivotType::Traditional, &p),
            &[
                105.0, 120.0, 90.0, 135.0, 75.0, 150.0, 60.0, 165.0, 45.0, 180.0, 30.0,
            ],
        );
        assert_series(
            &pivot_levels(PivotType::Fibonacci, &p),
            &[105.0, 116.46, 93.54, 123.54, 86.46, 135.0, 75.0, N, N, N, N],
        );
        // P = (120 + 90 + 220) / 4 = 107.5
        assert_series(
            &pivot_levels(PivotType::Woodie, &p),
            &[
                107.5, 125.0, 95.0, 137.5, 77.5, 155.0, 65.0, 185.0, 35.0, N, N,
            ],
        );
        assert_series(
            &pivot_levels(PivotType::Classic, &p),
            &[
                105.0, 120.0, 90.0, 135.0, 75.0, 165.0, 45.0, 195.0, 15.0, N, N,
            ],
        );
        // close > open: x = 240 + 90 + 105 = 435
        let dm = |o: f64| pivot_levels(PivotType::Dm, &PivotPeriod { open: o, ..p });
        assert_series(&dm(100.0)[..4], &[108.75, 127.5, 97.5, N]);
        // close < open: x = 180 + 120 + 105 = 405 ; equal: 120 + 90 + 210 = 420
        assert_series(&dm(106.0)[..3], &[101.25, 112.5, 82.5]);
        assert_series(&dm(105.0)[..3], &[105.0, 120.0, 90.0]);
        // steps 1.1 * 30 / 12 = 2.75, 5.5, 8.25, 16.5 ; R5 = 120 / 90 * 105 = 140
        assert_series(
            &pivot_levels(PivotType::Camarilla, &p),
            &[
                105.0, 107.75, 102.25, 110.5, 99.5, 113.25, 96.75, 121.5, 88.5, 140.0, 70.0,
            ],
        );
    }

    #[test]
    fn periods_between_anchors() {
        let bars = [
            (false, 10.0, 12.0, 9.0, 11.0),
            (false, 11.0, 15.0, 11.0, 12.0),
            (true, 12.0, 13.0, 9.0, 9.0),
            (false, 9.0, 14.0, 8.0, 14.0),
            (true, 20.0, 20.0, 20.0, 20.0),
        ];
        let p = |v: Vec<PivotLevels>| v.iter().map(|l| l[0]).collect::<Vec<_>>();
        // period 1: 15, 9, 12 -> 12 ; period 2: 14, 8, 14 -> 12
        assert_series(
            &p(pivot_point_levels(PivotType::Traditional, &bars, false)),
            &[N, N, 12.0, 12.0, 12.0],
        );
        assert_series(
            &p(pivot_point_levels(PivotType::Traditional, &bars, true)),
            &[32.0 / 3.0, 12.0, 31.0 / 3.0, 12.0, 20.0],
        );
        // Woodie takes the open of the new period: (15 + 9 + 24) / 4
        assert_series(
            &p(pivot_point_levels(PivotType::Woodie, &bars, false)),
            &[N, N, 12.0, 12.0, 15.5],
        );
        assert_eq!(PivotType::parse("DM"), Some(PivotType::Dm));
        assert_eq!(PivotType::parse("dm"), None);
    }
}
