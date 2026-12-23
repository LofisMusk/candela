//! Long and short positions: a planned trade with entry, target and stop. They only draw
//! and calculate; nothing here places an order.

use super::geom::{Builder, INFO_FONT, Seg};
use super::kinds::DrawingKind;
use super::model::{Drawing, DrawingPoint, LineDash, PositionSettings, RiskUnit};
use crate::chart::Chart;
use crate::layout::Rect;
use crate::ticks::format_fixed;
use crate::trading::snap_to_tick;

/// Opacity of the target and stop areas.
const AREA_ALPHA: f32 = 0.2;
/// Width of a new position as a share of the pane.
const NEW_WIDTH: f64 = 0.2;
/// Distance from entry to stop of a new position as a share of the pane's height (the
/// target is twice as far).
const NEW_STOP: f64 = 0.08;

/// The numbers of a planned trade. Distances, percentages and amounts are positive; the
/// quantity is in units of the instrument and amounts are in its quote currency, without
/// commission.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PositionStats {
    /// Distance from entry to target.
    pub target_change: f64,
    /// Distance from entry to stop.
    pub stop_change: f64,
    /// `target_change` in percent of the entry (`NaN` for an entry at 0).
    pub target_percent: f64,
    /// `stop_change` in percent of the entry (`NaN` for an entry at 0).
    pub stop_percent: f64,
    /// `target_change` in ticks.
    pub target_ticks: i64,
    /// `stop_change` in ticks.
    pub stop_ticks: i64,
    /// Reward divided by risk (`NaN` when the stop is at the entry).
    pub ratio: f64,
    /// Units to trade so that the stop loses exactly the risk (0 when there is no stop).
    pub quantity: f64,
    /// Won at the target.
    pub profit: f64,
    /// Lost at the stop: the risk.
    pub loss: f64,
}

/// Works out a planned trade from its prices, the tick size and the account.
pub fn position_stats(
    entry: f64,
    target: f64,
    stop: f64,
    tick: f64,
    settings: &PositionSettings,
) -> PositionStats {
    let (target_change, stop_change) = ((target - entry).abs(), (entry - stop).abs());
    let percent = |v: f64| {
        if entry == 0.0 {
            f64::NAN
        } else {
            v / entry.abs() * 100.0
        }
    };
    let ticks = |v: f64| {
        if tick > 0.0 {
            (v / tick).round() as i64
        } else {
            0
        }
    };
    let risk = match settings.risk_unit {
        RiskUnit::Percent => settings.account_size * settings.risk / 100.0,
        RiskUnit::Amount => settings.risk,
    };
    let quantity = if stop_change > 0.0 {
        risk / stop_change
    } else {
        0.0
    };
    PositionStats {
        target_change,
        stop_change,
        target_percent: percent(target_change),
        stop_percent: percent(stop_change),
        target_ticks: ticks(target_change),
        stop_ticks: ticks(stop_change),
        ratio: if stop_change > 0.0 {
            target_change / stop_change
        } else {
            f64::NAN
        },
        quantity,
        profit: quantity * target_change,
        loss: quantity * stop_change,
    }
}

/// A quantity with up to six significant decimals, without trailing zeros.
fn format_quantity(q: f64) -> String {
    let decimals = if q >= 1000.0 {
        2
    } else if q >= 1.0 {
        4
    } else {
        6
    };
    let s = format_fixed(q, decimals);
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    }
}

/// Keeps target and stop on their sides of the entry, at least one tick away.
pub(crate) fn clamp_position(d: &mut Drawing, tick: f64) {
    let up = d.kind == DrawingKind::LongPosition;
    let [entry, target, stop] = d.points.as_mut_slice() else {
        return;
    };
    let tick = if tick > 0.0 { tick } else { f64::EPSILON };
    let above = |p: f64| p.max(snap_to_tick(entry.price + tick, tick));
    let below = |p: f64| p.min(snap_to_tick(entry.price - tick, tick));
    if up {
        target.price = above(target.price);
        stop.price = below(stop.price);
    } else {
        target.price = below(target.price);
        stop.price = above(stop.price);
    }
}

impl Chart {
    /// The numbers of a long or short position drawing (`None` for other kinds).
    pub fn drawing_position_stats(&self, d: &Drawing) -> Option<PositionStats> {
        let [entry, target, stop] = d.points.as_slice() else {
            return None;
        };
        d.kind.is_position().then(|| {
            position_stats(
                entry.price,
                target.price,
                stop.price,
                self.tick_size(),
                &d.position.unwrap_or_default(),
            )
        })
    }

    /// A position with its entry at `at` and a risk/reward ratio of 2, sized to the view.
    pub(crate) fn new_position(
        &self,
        id: &str,
        kind: DrawingKind,
        at: DrawingPoint,
    ) -> Option<Drawing> {
        let r = self.drawing_rect();
        let tick = self.tick_size();
        let entry = snap_to_tick(at.price, tick);
        let y = self.d_y(entry);
        let mut risk = (self.d_price(y + NEW_STOP * r.h) - entry).abs();
        if !risk.is_finite() {
            return None;
        }
        if entry > 0.0 {
            // neither side may reach zero
            risk = risk.min(entry * 0.4);
        }
        let risk = snap_to_tick(risk, tick).max(tick);
        let dir = if kind == DrawingKind::LongPosition {
            1.0
        } else {
            -1.0
        };
        let bars = (r.w * NEW_WIDTH / self.time.bar_spacing()).round().max(1.0);
        let time = self.time_at_fraction(self.index_at(at.time)? + bars)?;
        let point = |time, price| DrawingPoint {
            time,
            price: snap_to_tick(price, tick),
        };
        let points = vec![
            point(at.time, entry),
            point(time, entry + dir * 2.0 * risk),
            point(time, entry - dir * risk),
        ];
        Some(self.drawings.new_drawing(id, kind, points))
    }
}

impl Builder<'_> {
    pub(crate) fn position(&mut self) {
        let theme = &self.chart.theme;
        let (up, down) = (theme.up, theme.down);
        let (entry, target, stop) = (self.pts[0], self.pts[1], self.pts[2]);
        let (x0, x1) = (entry.0.min(target.0), entry.0.max(target.0));
        let area = |y: f64| Rect::new(x0, y.min(entry.1), x1 - x0, (y - entry.1).abs());
        for (y, color) in [(target.1, up), (stop.1, down)] {
            self.g.fills.push((area(y), color.with_alpha(AREA_ALPHA)));
            self.g.body.push(area(y));
        }
        for (y, color) in [(target.1, up), (stop.1, down), (entry.1, self.color)] {
            self.g.segs.push(Seg {
                a: (x0, y),
                b: (x1, y),
                color,
                width: 1.0,
                dash: LineDash::Solid,
            });
        }
        self.g.handles = vec![
            (entry.0, entry.1),
            (target.0, entry.1),
            (entry.0, target.1),
            (entry.0, stop.1),
        ];
        let Some(s) = self.chart.drawing_position_stats(self.d) else {
            return;
        };
        if self.d.style.hide_labels {
            return;
        }
        let price = |v: f64| self.chart.format_price(v);
        let side = |name: &str, at: f64, change: f64, pct: f64, ticks: i64, sum: String| {
            let pct = if pct.is_finite() {
                format!(" ({}%)", format_fixed(pct, 2))
            } else {
                String::new()
            };
            vec![
                format!("{name} {}  {}{pct}", price(at), price(change)),
                format!("{} ticks  {sum}", format_fixed(ticks as f64, 0)),
            ]
        };
        let won = side(
            "Target",
            self.d.points[1].price,
            s.target_change,
            s.target_percent,
            s.target_ticks,
            format!("+{}", format_fixed(s.profit, 2)),
        );
        let lost = side(
            "Stop",
            self.d.points[2].price,
            s.stop_change,
            s.stop_percent,
            s.stop_ticks,
            format!("-{}", format_fixed(s.loss, 2)),
        );
        let ratio = if s.ratio.is_finite() {
            format_fixed(s.ratio, 2)
        } else {
            "-".to_owned()
        };
        let plan = vec![
            format!("Risk/reward {ratio}"),
            format!("Qty {}", format_quantity(s.quantity)),
        ];
        let x = (x0 + x1) / 2.0;
        let h = 2.0 * INFO_FONT * 1.4 + 4.0;
        // outside the box: beyond the target and beyond the stop
        let outside = |y: f64| if y <= entry.1 { y - h - 4.0 } else { y + 4.0 };
        self.info_box(won, x, outside(target.1), up, None);
        self.info_box(lost, x, outside(stop.1), down, None);
        let (bg, border) = (self.chart.theme.bg_chart, self.color);
        self.info_box(plan, x, entry.1 - h / 2.0, bg, Some(border));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(account_size: f64, risk: f64, risk_unit: RiskUnit) -> PositionSettings {
        PositionSettings {
            account_size,
            risk,
            risk_unit,
        }
    }

    #[test]
    fn long_numbers() {
        // 1 % of 10 000 is 100 at risk; the stop is 5 away: 20 units
        let s = position_stats(
            100.0,
            115.0,
            95.0,
            0.5,
            &settings(10_000.0, 1.0, RiskUnit::Percent),
        );
        assert_eq!(
            s,
            PositionStats {
                target_change: 15.0,
                stop_change: 5.0,
                target_percent: 15.0,
                stop_percent: 5.0,
                target_ticks: 30,
                stop_ticks: 10,
                ratio: 3.0,
                quantity: 20.0,
                profit: 300.0,
                loss: 100.0,
            }
        );
    }

    #[test]
    fn short_numbers_with_a_fixed_amount() {
        // 50 at risk, stop 0.25 above: 200 units; target 0.5 below
        let s = position_stats(
            8.0,
            7.5,
            8.25,
            0.01,
            &settings(1_000.0, 50.0, RiskUnit::Amount),
        );
        assert_eq!((s.quantity, s.profit, s.loss), (200.0, 100.0, 50.0));
        assert_eq!((s.target_ticks, s.stop_ticks), (50, 25));
        assert_eq!((s.target_percent, s.stop_percent), (6.25, 3.125));
        assert_eq!(s.ratio, 2.0);
    }

    #[test]
    fn degenerate_numbers() {
        let s = position_stats(0.0, 1.0, 0.0, 0.0, &PositionSettings::default());
        assert!(s.ratio.is_nan() && s.target_percent.is_nan());
        assert_eq!((s.quantity, s.loss, s.target_ticks), (0.0, 0.0, 0));
    }

    #[test]
    fn quantities() {
        assert_eq!(format_quantity(20.0), "20");
        assert_eq!(format_quantity(0.0123456789), "0.012346");
        assert_eq!(format_quantity(12.34567), "12.3457");
        assert_eq!(format_quantity(12345.678), "12\u{2009}345.68");
        assert_eq!(format_quantity(100.0), "100");
    }

    #[test]
    fn sides_are_kept() {
        let p = |price| DrawingPoint { time: 0, price };
        let mut d = Drawing::new(
            "",
            DrawingKind::ShortPosition,
            vec![p(100.0), p(105.0), p(90.0)],
        );
        clamp_position(&mut d, 0.1);
        let prices: Vec<f64> = d.points.iter().map(|p| p.price).collect();
        assert_eq!(prices, [100.0, 99.9, 100.1]);
    }
}
