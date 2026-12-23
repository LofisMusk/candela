//! Chart patterns: labelled zigzags with their price ratios.

use super::geom::{Builder, Pt, format_ratio, intersection};
use super::kinds::DrawingKind as K;
use crate::scene::TextAlign;

/// Distance of a point's label from the point (logical px).
const LABEL_GAP: f64 = 13.0;
/// Where the sides of a triangle pattern stop when they meet far away, as a multiple of the
/// pattern's width.
const MAX_APEX: f64 = 3.0;

/// Length of the move `b`–`c` relative to the move `a`–`b`, in price.
fn leg_ratio(a: f64, b: f64, c: f64) -> f64 {
    (c - b).abs() / (b - a).abs()
}

impl Builder<'_> {
    /// Whether point `i` is placed: while creating, the points that are still missing lie
    /// on the last one.
    fn placed(&self, i: usize) -> bool {
        i == 0 || self.pts[i] != self.pts[i - 1]
    }

    /// A label above a high and below a low.
    fn point_label(&mut self, i: usize, text: &str) {
        if self.d.style.hide_labels || !self.placed(i) {
            return;
        }
        let near = [i.checked_sub(1), Some(i + 1)];
        let near: Vec<f64> = near
            .into_iter()
            .flatten()
            .filter_map(|k| self.pts.get(k))
            .map(|p| p.1)
            .collect();
        let mean = near.iter().sum::<f64>() / near.len().max(1) as f64;
        let (x, y) = self.pts[i];
        let y = if y <= mean {
            y - LABEL_GAP
        } else {
            y + LABEL_GAP
        };
        self.label(text.to_owned(), x, y, self.color, TextAlign::Center);
    }

    fn zigzag(&mut self) {
        self.stroke(self.pts.clone(), false, self.color);
        self.anchor_handles();
    }

    /// A dashed line between two points with a ratio on its middle.
    fn ratio_line(&mut self, a: usize, b: usize, ratio: f64) {
        if !self.placed(b) {
            return;
        }
        let (p, q) = (self.pts[a], self.pts[b]);
        self.helper(p, q);
        if !self.d.style.hide_labels && ratio.is_finite() {
            let bg = self.chart.theme.bg_chart;
            let (x, y) = ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
            self.info_box(vec![format_ratio(ratio)], x, y - 10.0, bg, Some(self.color));
        }
    }

    /// XABCD, ABCD and three drives.
    pub(crate) fn ratio_pattern(&mut self) {
        let v: Vec<f64> = self.d.points.iter().map(|p| p.price).collect();
        let pts = self.pts.clone();
        match self.d.kind {
            K::Xabcd => {
                self.fill(vec![pts[0], pts[1], pts[2]], false);
                self.fill(vec![pts[2], pts[3], pts[4]], false);
                self.zigzag();
                self.ratio_line(0, 2, leg_ratio(v[0], v[1], v[2]));
                self.ratio_line(1, 3, leg_ratio(v[1], v[2], v[3]));
                self.ratio_line(2, 4, leg_ratio(v[2], v[3], v[4]));
                // D against the whole move X–A
                self.ratio_line(0, 4, (v[4] - v[1]).abs() / (v[1] - v[0]).abs());
                for (i, t) in ["X", "A", "B", "C", "D"].iter().enumerate() {
                    self.point_label(i, t);
                }
            }
            K::Abcd => {
                self.fill(vec![pts[0], pts[1], pts[2]], false);
                self.fill(vec![pts[1], pts[2], pts[3]], false);
                self.zigzag();
                self.ratio_line(0, 2, leg_ratio(v[0], v[1], v[2]));
                self.ratio_line(1, 3, leg_ratio(v[1], v[2], v[3]));
                for (i, t) in ["A", "B", "C", "D"].iter().enumerate() {
                    self.point_label(i, t);
                }
            }
            _ => {
                self.fill(vec![pts[1], pts[2], pts[3]], false);
                self.fill(vec![pts[3], pts[4], pts[5]], false);
                self.zigzag();
                self.ratio_line(1, 3, leg_ratio(v[1], v[2], v[3]));
                self.ratio_line(3, 5, leg_ratio(v[3], v[4], v[5]));
                for (i, t) in [(1, "1"), (3, "2"), (5, "3")] {
                    self.point_label(i, t);
                }
            }
        }
    }

    pub(crate) fn head_shoulders(&mut self) {
        let p = self.pts.clone();
        // the neckline goes through both lows next to the head
        let (l, r) = if self.placed(4) && (p[4].0 - p[2].0).abs() > 1e-6 {
            let at = |x: f64| {
                (
                    x,
                    p[2].1 + (p[4].1 - p[2].1) * (x - p[2].0) / (p[4].0 - p[2].0),
                )
            };
            let cross = |a: Pt, b: Pt| {
                intersection(a, b, p[2], p[4])
                    .filter(|c| (a.0.min(b.0)..=a.0.max(b.0)).contains(&c.0))
            };
            self.helper(at(p[0].0), at(p[6].0));
            (
                cross(p[0], p[1]).unwrap_or(p[0]),
                cross(p[5], p[6]).unwrap_or(p[6]),
            )
        } else {
            (p[0], p[6])
        };
        self.fill(vec![l, p[1], p[2]], false);
        self.fill(vec![p[2], p[3], p[4]], false);
        self.fill(vec![p[4], p[5], r], false);
        self.zigzag();
        for (i, t) in [(1, "Left shoulder"), (3, "Head"), (5, "Right shoulder")] {
            self.point_label(i, t);
        }
    }

    /// The sides A–C and B–D, extended to where they meet.
    pub(crate) fn triangle_pattern(&mut self) {
        let (a, b, c, d) = (self.pts[0], self.pts[1], self.pts[2], self.pts[3]);
        if self.placed(3) {
            let (x0, x1) = (a.0.min(d.0), a.0.max(d.0));
            let reach = (x1 - x0) * MAX_APEX;
            let apex = intersection(a, c, b, d).filter(|p| {
                (d.0 >= a.0 && p.0 >= x1 && p.0 <= x0 + reach)
                    || (d.0 < a.0 && p.0 <= x0 && p.0 >= x1 - reach)
            });
            let (p, q) = apex.map_or((c, d), |p| (p, p));
            self.fill(vec![a, p, q, b], false);
            self.helper(a, p);
            self.helper(b, q);
        }
        self.zigzag();
        for (i, t) in ["A", "B", "C", "D"].iter().enumerate() {
            self.point_label(i, t);
        }
    }

    pub(crate) fn elliott(&mut self) {
        self.zigzag();
        let names: &[&str] = if self.d.kind == K::ElliottImpulse {
            &["0", "1", "2", "3", "4", "5"]
        } else {
            &["0", "A", "B", "C"]
        };
        for (i, t) in names.iter().enumerate() {
            self.point_label(i, t);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratios() {
        // 100 → 120 → 107.64: 61.8 % of the first leg came back
        assert!((leg_ratio(100.0, 120.0, 107.64) - 0.618).abs() < 1e-12);
        assert_eq!(leg_ratio(10.0, 5.0, 10.0), 1.0);
        assert!(!leg_ratio(5.0, 5.0, 6.0).is_finite());
    }
}
