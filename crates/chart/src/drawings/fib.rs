//! Fibonacci and Gann tools: everything with levels at ratios of a move.

use super::geom::{Builder, FIB_LABEL_FONT, Label, Pt, fib_price, format_ratio};
use super::kinds::DrawingKind as K;
use super::lines::channel_offset;
use super::model::FibLevel;
use super::stroke::elliptic;
use crate::scene::TextAlign;
use crate::theme::Color;

/// `1/8` ... `1/1` ... `8/1`: price units per time unit of a Gann fan's ray.
fn gann_name(v: f64) -> String {
    if v > 0.0 && v < 1.0 {
        format!("1/{}", format_ratio(1.0 / v))
    } else {
        format!("{}/1", format_ratio(v))
    }
}

impl Builder<'_> {
    /// Levels that are switched on, with their colours.
    fn shown_levels(&self) -> Vec<(f64, Color)> {
        self.d
            .levels()
            .into_iter()
            .filter(|l: &FibLevel| l.visible)
            .map(|l| (l.value, l.color.unwrap_or(self.color)))
            .collect()
    }

    fn level_label(&mut self, text: String, x: f64, y: f64, color: Color, align: TextAlign) {
        if !self.d.style.hide_labels {
            self.g.labels.push(Label {
                text,
                x,
                y,
                size: FIB_LABEL_FONT,
                color,
                align,
            });
        }
    }

    /// Retracement and trend-based extension: horizontal lines at prices.
    pub(crate) fn fib_levels(&mut self) {
        let p = &self.d.points;
        let (from, to) = if self.d.kind == K::FibExtension {
            self.helper(self.pts[0], self.pts[1]);
            (self.pts[1], self.pts[2])
        } else {
            (self.pts[0], self.pts[1])
        };
        // The line between the anchors, thin and dashed.
        self.helper(from, to);
        let (mut x0, mut x1) = (from.0.min(to.0), from.0.max(to.0));
        if self.d.style.extend_left {
            x0 = x0.min(self.r.x);
        }
        if self.d.style.extend_right {
            x1 = x1.max(self.r.right());
        }
        for (v, color) in self.shown_levels() {
            let price = if self.d.kind == K::FibExtension {
                p[2].price + (p[1].price - p[0].price) * v
            } else {
                fib_price(&p[0], &p[1], v)
            };
            let y = self.chart.d_y(price);
            self.seg_in((x0, y), (x1, y), color);
            let text = format!("{} ({})", format_ratio(v), self.chart.format_price(price));
            let ly = y - FIB_LABEL_FONT * 0.75;
            self.level_label(text, x0 + 4.0, ly, color, TextAlign::Left);
        }
        self.anchor_handles();
    }

    pub(crate) fn fib_channel(&mut self) {
        let (a, b) = (self.pts[0], self.pts[1]);
        let off = channel_offset(a, b, self.pts[2]);
        let (p, q) = self.extended(a, b);
        for (v, color) in self.shown_levels() {
            let at = |p: Pt| (p.0 + off.0 * v, p.1 + off.1 * v);
            self.seg_in(at(p), at(q), color);
            let left = if p.0 <= q.0 { at(p) } else { at(q) };
            let x = left.0.max(self.r.x);
            self.level_label(format_ratio(v), x - 4.0, left.1, color, TextAlign::Right);
        }
        let end = |p: Pt| (p.0 + off.0, p.1 + off.1);
        self.helper(a, end(a));
        self.g.handles = vec![a, b, end(a), end(b)];
    }

    /// Multiples are counted in bars, like everything on the time axis.
    pub(crate) fn fib_time_zones(&mut self) {
        let (a, b) = (self.pts[0], self.pts[1]);
        self.helper(a, b);
        for (v, color) in self.shown_levels() {
            let x = a.0 + (b.0 - a.0) * v;
            if (self.r.x..=self.r.right()).contains(&x) {
                self.seg_in((x, self.r.y), (x, self.r.bottom()), color);
                let y = self.r.bottom() - FIB_LABEL_FONT;
                self.level_label(format_ratio(v), x + 4.0, y, color, TextAlign::Left);
            }
        }
        self.anchor_handles();
    }

    /// Fib fan: through the retracement levels at the second point's time. Gann fan: the
    /// slope of the line between the points times each level.
    pub(crate) fn fan(&mut self) {
        let (a, b) = (self.pts[0], self.pts[1]);
        let gann = self.d.kind == K::GannFan;
        let len = (b.0 - a.0).hypot(b.1 - a.1);
        for (v, color) in self.shown_levels() {
            let rise = (b.1 - a.1) * if gann { v } else { 1.0 - v };
            let dir = (b.0 - a.0, rise);
            let Some(end) = self.far(a, dir) else {
                continue;
            };
            self.seg_in(a, end, color);
            // all labels at the same distance from the first point
            let k = len / dir.0.hypot(dir.1);
            let text = if gann { gann_name(v) } else { format_ratio(v) };
            let (x, y) = (a.0 + dir.0 * k, a.1 + dir.1 * k);
            self.level_label(text, x + 6.0, y - 7.0, color, TextAlign::Left);
        }
        self.anchor_handles();
    }

    /// Circles on screen: the radius of level 1 is the distance between the points.
    pub(crate) fn fib_circles(&mut self) {
        let (a, b) = (self.pts[0], self.pts[1]);
        self.helper(a, b);
        let len = (b.0 - a.0).hypot(b.1 - a.1);
        for (v, color) in self.shown_levels() {
            let r = len * v.abs();
            if r < 0.5 {
                continue;
            }
            let tau = std::f64::consts::TAU;
            let mut ring = elliptic(a, (r, 0.0), (0.0, r), 0.0, tau);
            ring.pop();
            self.stroke(ring, true, color);
            let y = a.1 + r - FIB_LABEL_FONT * 0.75;
            self.level_label(format_ratio(v), a.0, y, color, TextAlign::Center);
        }
        self.anchor_handles();
    }

    pub(crate) fn gann_box(&mut self) {
        let (a, b) = (self.pts[0], self.pts[1]);
        let (left, bottom) = (a.0.min(b.0), a.1.max(b.1));
        for (v, color) in self.shown_levels() {
            let x = a.0 + (b.0 - a.0) * v;
            let y = a.1 + (b.1 - a.1) * v;
            self.seg_in((a.0, y), (b.0, y), color);
            self.seg_in((x, a.1), (x, b.1), color);
            let text = format_ratio(v);
            self.level_label(text.clone(), left - 5.0, y, color, TextAlign::Right);
            self.level_label(text, x, bottom + 9.0, color, TextAlign::Center);
        }
        self.g.handles = vec![a, b, (a.0, b.1), (b.0, a.1)];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gann_names() {
        let names: Vec<String> = K::GannFan
            .default_levels()
            .iter()
            .map(|l| gann_name(l.value))
            .collect();
        assert_eq!(
            names,
            [
                "1/8", "1/4", "1/3", "1/2", "1/1", "2/1", "3/1", "4/1", "8/1"
            ]
        );
    }
}
