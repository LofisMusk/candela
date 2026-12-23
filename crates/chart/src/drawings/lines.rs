//! Lines, channels, regression trend and pitchforks.

use super::geom::{Builder, Pt, extend_segment};
use super::kinds::DrawingKind as K;
use super::paint::format_duration;
use super::stroke::elliptic;
use crate::chart::Chart;
use crate::price_scale::PriceScaleMode;
use crate::scene::TextAlign;
use crate::ticks::format_fixed;

/// Radius of the angle's arc (logical px).
const ANGLE_RADIUS: f64 = 28.0;

/// A least squares line `price = intercept + slope * i` over values `0..n`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Regression {
    pub slope: f64,
    pub intercept: f64,
    /// Standard deviation of the values around the line.
    pub sigma: f64,
    /// Pearson's correlation of value and position, `NaN` for constant values.
    pub r: f64,
}

/// Fits a line to `values`; `None` for fewer than two finite ones.
pub(crate) fn linear_regression(values: impl Iterator<Item = f64> + Clone) -> Option<Regression> {
    let points = || {
        values
            .clone()
            .enumerate()
            .filter(|(_, v)| v.is_finite())
            .map(|(i, v)| (i as f64, v))
    };
    let n = points().count() as f64;
    if n < 2.0 {
        return None;
    }
    let mean = |f: fn((f64, f64)) -> f64| points().map(f).sum::<f64>() / n;
    let (mx, my) = (mean(|p| p.0), mean(|p| p.1));
    let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
    for (x, y) in points() {
        sxx += (x - mx) * (x - mx);
        sxy += (x - mx) * (y - my);
        syy += (y - my) * (y - my);
    }
    let slope = sxy / sxx;
    let rest: f64 = points()
        .map(|(x, y)| (y - my - slope * (x - mx)).powi(2))
        .sum();
    Some(Regression {
        slope,
        intercept: my - slope * mx,
        sigma: (rest / n).sqrt(),
        r: if syy > 0.0 {
            sxy / (sxx * syy).sqrt()
        } else {
            f64::NAN
        },
    })
}

/// How far the line `a`–`b` has to move to go through `c`: straight up or down, sideways
/// for a vertical line.
pub(crate) fn channel_offset(a: Pt, b: Pt, c: Pt) -> Pt {
    let dx = b.0 - a.0;
    if dx.abs() < 1e-6 {
        (c.0 - a.0, 0.0)
    } else {
        (0.0, c.1 - (a.1 + (b.1 - a.1) * (c.0 - a.0) / dx))
    }
}

/// Where a pitchfork's median starts and which way it runs.
pub(crate) fn pitchfork_median(kind: K, [a, b, c]: [Pt; 3]) -> (Pt, Pt) {
    let mid = |p: Pt, q: Pt| ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
    let m = mid(b, c);
    let from = match kind {
        K::SchiffPitchfork => (a.0, mid(a, b).1),
        K::ModifiedSchiffPitchfork => mid(a, b),
        K::InsidePitchfork => {
            let start = mid(a, b);
            return (m, (c.0 - start.0, c.1 - start.1));
        }
        _ => a,
    };
    (from, (m.0 - from.0, m.1 - from.1))
}

fn add(a: Pt, b: Pt) -> Pt {
    (a.0 + b.0, a.1 + b.1)
}

impl Chart {
    /// The regression between two times: the line over the bars in between, and the index
    /// of its first bar.
    pub(crate) fn regression_between(&self, from: i64, to: i64) -> Option<(Regression, f64)> {
        let (a, b) = (self.index_at(from)?, self.index_at(to)?);
        let lo = a.min(b).ceil().max(0.0) as usize;
        let hi = a.max(b).floor();
        if hi < 0.0 {
            return None;
        }
        let bars = self.bars.get(lo..(hi as usize + 1).min(self.bars.len()))?;
        Some((linear_regression(bars.iter().map(|b| b.close))?, lo as f64))
    }

    /// `+1.25 (+0.53%)`; the percent is left out when the start is 0.
    pub(crate) fn format_change(&self, from: f64, to: f64) -> String {
        let change = to - from;
        let sign = if change > 0.0 { "+" } else { "" };
        let mut s = format!("{sign}{}", self.format_price(change));
        if from != 0.0 {
            let pct = change / from.abs() * 100.0;
            s.push_str(&format!(" ({sign}{}%)", format_fixed(pct, 2)));
        }
        s
    }

    /// `12 bars, 3h 20m`.
    pub(crate) fn format_span(&self, from: i64, to: i64) -> String {
        let bars = match (self.index_at(from), self.index_at(to)) {
            (Some(a), Some(b)) => (b - a).round() as i64,
            _ => 0,
        };
        let s = if bars.abs() == 1 { "" } else { "s" };
        format!("{bars} bar{s}, {}", format_duration(to - from))
    }
}

impl Builder<'_> {
    pub(crate) fn straight_line(&mut self) {
        let st = &self.d.style;
        let (p, q) = (self.pts[0], self.pts[1]);
        let (a, b) = extend_segment(p, q, st.extend_left, st.extend_right, &self.r);
        self.seg(a, b);
        if self.d.kind == K::ArrowLine {
            self.arrow_head(p, q);
        }
        self.anchor_handles();
    }

    /// Angle of the line on screen in degrees, up is positive.
    fn angle(&self) -> f64 {
        let (a, b) = (self.pts[0], self.pts[1]);
        (a.1 - b.1).atan2(b.0 - a.0).to_degrees()
    }

    pub(crate) fn info_line(&mut self) {
        self.straight_line();
        if self.d.style.hide_labels {
            return;
        }
        let (p, q) = (&self.d.points[0], &self.d.points[1]);
        let lines = vec![
            self.chart.format_change(p.price, q.price),
            self.chart.format_span(p.time, q.time),
            format!("{}°", format_fixed(self.angle(), 1)),
        ];
        let (a, b) = (self.pts[0], self.pts[1]);
        // past the end point, on the side the line goes to
        let h = 3.0 * super::geom::INFO_FONT * 1.4 + 4.0;
        let y = if b.1 <= a.1 {
            b.1 - h - 10.0
        } else {
            b.1 + 10.0
        };
        let bg = self.chart.theme.bg_chart;
        self.info_box(lines, b.0, y, bg, Some(self.color));
    }

    pub(crate) fn trend_angle(&mut self) {
        self.straight_line();
        let a = self.pts[0];
        let angle = self.angle();
        self.helper(a, (a.0 + ANGLE_RADIUS * 1.6, a.1));
        let r = ANGLE_RADIUS;
        let arc = elliptic(a, (r, 0.0), (0.0, -r), 0.0, angle.to_radians());
        self.g.strokes.push(super::stroke::Stroke {
            pts: arc,
            closed: false,
            color: self.color,
            width: 1.0,
            dash: super::model::LineDash::Solid,
        });
        if !self.d.style.hide_labels {
            let text = format!("{}°", format_fixed(angle, 1));
            let y = a.1 + if angle >= 0.0 { 10.0 } else { -10.0 };
            self.label(text, a.0 + r * 1.8, y, self.color, TextAlign::Left);
        }
    }

    pub(crate) fn axis_line(&mut self) {
        let r = self.r;
        let (x, y) = self.pts[0];
        let kind = self.d.kind;
        if kind == K::HorizontalRay {
            self.seg((x, y), (r.right().max(x), y));
            self.anchor_handles();
            return;
        }
        let (mut hx, mut hy) = (x, y);
        if kind != K::VerticalLine {
            self.seg((r.x, y), (r.right(), y));
            if kind == K::HorizontalLine && !(r.x..=r.right()).contains(&x) {
                hx = r.x + r.w / 2.0;
            }
        }
        if kind != K::HorizontalLine {
            self.seg((x, r.y), (x, r.bottom()));
            if kind == K::VerticalLine && !(r.y..=r.bottom()).contains(&y) {
                hy = r.y + r.h / 2.0;
            }
        }
        self.g.handles = vec![(hx, hy)];
    }

    pub(crate) fn parallel_channel(&mut self) {
        let (a, b) = (self.pts[0], self.pts[1]);
        let off = channel_offset(a, b, self.pts[2]);
        let (p, q) = self.extended(a, b);
        let half = (off.0 / 2.0, off.1 / 2.0);
        self.fill(vec![p, q, add(q, off), add(p, off)], false);
        self.seg(p, q);
        self.seg(add(p, off), add(q, off));
        self.helper(add(p, half), add(q, half));
        self.g.handles = vec![a, b, add(a, off), add(b, off)];
    }

    pub(crate) fn flat_channel(&mut self) {
        let (a, b, y) = (self.pts[0], self.pts[1], self.pts[2].1);
        let (p, q) = self.extended(a, b);
        self.fill(vec![p, q, (q.0, y), (p.0, y)], false);
        self.seg(p, q);
        self.seg((p.0, y), (q.0, y));
        self.g.handles = vec![a, b, (a.0, y), (b.0, y)];
    }

    /// The line and its deviations are straight in prices, so they bend on a log scale.
    pub(crate) fn regression(&mut self) {
        let (a, b) = (self.pts[0], self.pts[1]);
        let (from, to) = (self.d.points[0].time, self.d.points[1].time);
        let Some((reg, first)) = self.chart.regression_between(from, to) else {
            self.helper(a, b);
            self.anchor_handles();
            return;
        };
        let pane = self.r;
        let time = &self.chart.time;
        let index = |x: f64| time.x_to_index(x - pane.x) - first;
        let (mut x0, mut x1) = (a.0.min(b.0), a.0.max(b.0));
        let line = |x: f64| reg.intercept + reg.slope * index(x);
        self.g.handles = [a.0, b.0]
            .iter()
            .map(|&x| (x, self.chart.d_y(line(x))))
            .collect();
        if self.d.style.extend_left {
            x0 = x0.min(pane.x);
        }
        if self.d.style.extend_right {
            x1 = x1.max(pane.right());
        }
        let steps = if self.chart.price.mode() == PriceScaleMode::Logarithmic {
            48
        } else {
            1
        };
        let at = |k: f64| -> Vec<Pt> {
            (0..=steps)
                .map(|i| {
                    let x = x0 + (x1 - x0) * f64::from(i) / f64::from(steps);
                    (x, self.chart.d_y(line(x) + k * reg.sigma))
                })
                .collect()
        };
        let levels = self.d.levels();
        let shown: Vec<_> = levels.iter().filter(|l| l.visible).collect();
        let mid = at(0.0);
        let bands: Vec<_> = shown
            .iter()
            .map(|l| (at(l.value), l.color.unwrap_or(self.color)))
            .collect();
        let outer = |up: bool| {
            shown
                .iter()
                .map(|l| if up { l.value } else { -l.value })
                .fold(0.0, f64::max)
        };
        let (mut area, mut low) = (at(outer(true)), at(-outer(false)));
        low.reverse();
        area.append(&mut low);
        self.fill(area, false);
        self.stroke(mid, false, self.color);
        for (pts, color) in bands {
            self.stroke(pts, false, color);
        }
        if !self.d.style.hide_labels && reg.r.is_finite() {
            let bottom = shown.iter().map(|l| l.value).fold(0.0, f64::min);
            let y = self.chart.d_y(line(x0) + bottom * reg.sigma) + 10.0;
            let text = format!("R {}", format_fixed(reg.r, 3));
            self.label(text, x0 + 4.0, y, self.color, TextAlign::Left);
        }
    }

    pub(crate) fn pitchfork(&mut self) {
        let [a, b, c] = [self.pts[0], self.pts[1], self.pts[2]];
        let (from, dir) = pitchfork_median(self.d.kind, [a, b, c]);
        let m = ((b.0 + c.0) / 2.0, (b.1 + c.1) / 2.0);
        let half = (b.0 - m.0, b.1 - m.1);
        self.anchor_handles();
        self.seg(b, c);
        if self.d.kind != K::Pitchfork {
            self.helper(a, b);
        }
        let Some(end) = self.far(m, dir) else {
            return;
        };
        let run = (end.0 - m.0, end.1 - m.1);
        self.seg(from, end);
        let levels = self.d.levels();
        let shown = || levels.iter().filter(|l| l.visible && l.value != 0.0);
        let widest = shown().map(|l| l.value.abs()).fold(0.0, f64::max);
        if widest > 0.0 {
            let (p, q) = (
                (m.0 + half.0 * widest, m.1 + half.1 * widest),
                (m.0 - half.0 * widest, m.1 - half.1 * widest),
            );
            self.fill(vec![p, add(p, run), add(q, run), q], false);
        }
        for l in shown() {
            let color = l.color.unwrap_or(self.color);
            for side in [l.value, -l.value] {
                let p = (m.0 + half.0 * side, m.1 + half.1 * side);
                self.seg_in(p, add(p, run), color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regression_values() {
        // y = 2 + 3x exactly
        let r = linear_regression([2.0, 5.0, 8.0, 11.0].into_iter()).unwrap();
        assert_eq!((r.slope, r.intercept, r.sigma, r.r), (3.0, 2.0, 0.0, 1.0));
        // By hand: mean x 1.5, mean y 2.5, Sxy 4, Sxx 5, Syy 5: slope 0.8, r 0.8,
        let r = linear_regression([1.0, 3.0, 2.0, 4.0].into_iter()).unwrap();
        assert!((r.slope - 0.8).abs() < 1e-12);
        assert!((r.intercept - 1.3).abs() < 1e-12);
        assert!((r.r - 0.8).abs() < 1e-12);
        // residuals -0.3, 0.9, -0.9, 0.3: their squares sum to 1.8, sigma = sqrt(1.8 / 4)
        assert!((r.sigma - 0.45f64.sqrt()).abs() < 1e-12);
        // gaps do not shift the positions
        let r = linear_regression([0.0, f64::NAN, 4.0, 6.0].into_iter()).unwrap();
        assert!((r.slope - 2.0).abs() < 1e-12);
        assert!(linear_regression([1.0].into_iter()).is_none());
        let flat = linear_regression([5.0, 5.0, 5.0].into_iter()).unwrap();
        assert!(flat.slope == 0.0 && flat.r.is_nan());
    }

    #[test]
    fn pitchfork_medians() {
        let p = [(0.0, 100.0), (40.0, 20.0), (60.0, 80.0)];
        // the middle of B–C is (50, 50)
        assert_eq!(
            pitchfork_median(K::Pitchfork, p),
            ((0.0, 100.0), (50.0, -50.0))
        );
        assert_eq!(
            pitchfork_median(K::SchiffPitchfork, p),
            ((0.0, 60.0), (50.0, -10.0))
        );
        assert_eq!(
            pitchfork_median(K::ModifiedSchiffPitchfork, p),
            ((20.0, 60.0), (30.0, -10.0))
        );
        assert_eq!(
            pitchfork_median(K::InsidePitchfork, p),
            ((50.0, 50.0), (40.0, 20.0))
        );
    }

    #[test]
    fn channel_offsets() {
        let off = channel_offset((0.0, 0.0), (10.0, 10.0), (4.0, 14.0));
        assert_eq!(off, (0.0, 10.0));
        assert_eq!(
            channel_offset((5.0, 0.0), (5.0, 9.0), (8.0, 3.0)),
            (3.0, 0.0)
        );
    }
}
