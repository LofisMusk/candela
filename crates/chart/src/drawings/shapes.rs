//! Shapes, curves, brushes and arrow marks.

use std::f64::consts::{PI, TAU};

use super::geom::{Builder, Label, NOTE_LINE_HEIGHT, Pt};
use super::kinds::DrawingKind as K;
use super::model::LineDash;
use super::stroke::{Stroke, elliptic, smooth_curve};
use crate::layout::{Rect, text_width};
use crate::scene::TextAlign;

/// Opacity of a highlighter stroke relative to its colour.
const HIGHLIGHTER_ALPHA: f32 = 0.35;
/// Segments of a curve through three points.
const CURVE_STEPS: usize = 48;

fn mid(a: Pt, b: Pt) -> Pt {
    ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0)
}

/// How far the side through `c` is from the side `a`–`b` of a rotated rectangle: the
/// vector between them, at a right angle to `a`–`b`.
pub(crate) fn side_offset(a: Pt, b: Pt, c: Pt) -> Pt {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    if len2 < 1e-12 {
        return (c.0 - a.0, c.1 - a.1);
    }
    let (nx, ny) = (-dy, dx);
    let k = ((c.0 - a.0) * nx + (c.1 - a.1) * ny) / len2;
    (nx * k, ny * k)
}

/// The quadratic curve from `a` to `b` that passes `via` half way.
fn curve_through(a: Pt, b: Pt, via: Pt) -> Vec<Pt> {
    let m = mid(a, b);
    let c = (2.0 * via.0 - m.0, 2.0 * via.1 - m.1);
    (0..=CURVE_STEPS)
        .map(|i| {
            let t = i as f64 / CURVE_STEPS as f64;
            let u = 1.0 - t;
            (
                u * u * a.0 + 2.0 * u * t * c.0 + t * t * b.0,
                u * u * a.1 + 2.0 * u * t * c.1 + t * t * b.1,
            )
        })
        .collect()
}

/// Smallest upright box around the points.
pub(crate) fn bounds(pts: &[Pt]) -> Rect {
    let (mut x0, mut y0) = (f64::INFINITY, f64::INFINITY);
    let (mut x1, mut y1) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for p in pts {
        x0 = x0.min(p.0);
        y0 = y0.min(p.1);
        x1 = x1.max(p.0);
        y1 = y1.max(p.1);
    }
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

/// The corners in handle order; the opposite of corner `i` is `3 - i`.
pub(crate) fn corners(r: &Rect) -> [Pt; 4] {
    [
        (r.x, r.y),
        (r.right(), r.y),
        (r.x, r.bottom()),
        (r.right(), r.bottom()),
    ]
}

impl Builder<'_> {
    pub(crate) fn rectangle(&mut self) {
        let ((xa, ya), (xb, yb)) = (self.pts[0], self.pts[1]);
        let (mut x0, mut x1) = (xa.min(xb), xa.max(xb));
        if self.d.style.extend_left {
            x0 = x0.min(self.r.x);
        }
        if self.d.style.extend_right {
            x1 = x1.max(self.r.right());
        }
        let (y0, y1) = (ya.min(yb), ya.max(yb));
        let rect = Rect::new(x0, y0, x1 - x0, y1 - y0);
        if let Some(fill) = self.fill_color() {
            self.g.fills.push((rect, fill));
            self.g.body.push(rect);
        }
        self.seg((x0, y0), (x1, y0));
        self.seg((x1, y0), (x1, y1));
        self.seg((x1, y1), (x0, y1));
        self.seg((x0, y1), (x0, y0));
        // corners, then the middle of each side: left/right of the first and second
        // point (time only), top/bottom (price only)
        let (mx, my) = ((xa + xb) / 2.0, (ya + yb) / 2.0);
        self.g.handles = vec![
            self.pts[0],
            self.pts[1],
            (xa, yb),
            (xb, ya),
            (xa, my),
            (xb, my),
            (mx, ya),
            (mx, yb),
        ];
    }

    /// A filled outline.
    fn closed_shape(&mut self, pts: Vec<Pt>) {
        self.fill(pts.clone(), true);
        self.stroke(pts, true, self.color);
    }

    pub(crate) fn rotated_rectangle(&mut self) {
        let (a, b) = (self.pts[0], self.pts[1]);
        let off = side_offset(a, b, self.pts[2]);
        let (c, d) = ((b.0 + off.0, b.1 + off.1), (a.0 + off.0, a.1 + off.1));
        self.closed_shape(vec![a, b, c, d]);
        self.g.handles = vec![a, b, c, d];
    }

    /// An ellipse between two corners, or a circle around the first point (round on
    /// screen).
    pub(crate) fn ellipse(&mut self) {
        let (a, b) = (self.pts[0], self.pts[1]);
        let (centre, rx, ry) = if self.d.kind == K::Circle {
            let r = (b.0 - a.0).hypot(b.1 - a.1);
            self.anchor_handles();
            (a, r, r)
        } else {
            self.g.handles = vec![a, b, (a.0, b.1), (b.0, a.1)];
            let (rx, ry) = ((b.0 - a.0).abs() / 2.0, (b.1 - a.1).abs() / 2.0);
            (mid(a, b), rx, ry)
        };
        let mut ring = elliptic(centre, (rx, 0.0), (0.0, ry), 0.0, TAU);
        ring.pop();
        self.closed_shape(ring);
    }

    pub(crate) fn triangle(&mut self) {
        self.closed_shape(self.pts.clone());
        self.anchor_handles();
    }

    pub(crate) fn path(&mut self) {
        let closed = self.d.kind == K::Polyline && self.d.style.closed && self.pts.len() > 2;
        if closed {
            self.closed_shape(self.pts.clone());
        } else {
            self.stroke(self.pts.clone(), false, self.color);
        }
        if self.d.kind == K::Path {
            // the direction of the last segment that has one
            let tip = self.pts[self.pts.len() - 1];
            let from = self.pts.iter().rev().copied().find(|&p| p != tip);
            if let Some(from) = from {
                self.arrow_head(from, tip);
            }
        }
        self.anchor_handles();
    }

    pub(crate) fn curve(&mut self) {
        let (a, b, via) = (self.pts[0], self.pts[1], self.pts[2]);
        if self.d.kind == K::Arc {
            let m = mid(a, b);
            let u = ((a.0 - b.0) / 2.0, (a.1 - b.1) / 2.0);
            let v = (via.0 - m.0, via.1 - m.1);
            let arc = elliptic(m, u, v, 0.0, PI);
            self.fill(arc.clone(), true);
            self.stroke(arc, false, self.color);
        } else {
            self.stroke(curve_through(a, b, via), false, self.color);
        }
        self.anchor_handles();
    }

    pub(crate) fn freehand(&mut self) {
        let color = if self.d.kind == K::Highlighter {
            self.color.with_alpha(self.color.a * HIGHLIGHTER_ALPHA)
        } else {
            self.color
        };
        self.stroke(smooth_curve(&self.pts), false, color);
        self.g.handles = corners(&bounds(&self.pts)).to_vec();
    }

    /// A filled arrow with its tip at the point and optional text behind it.
    pub(crate) fn arrow_mark(&mut self) {
        let (x, y) = self.pts[0];
        let dir = if self.d.kind == K::ArrowUp { 1.0 } else { -1.0 };
        let shape = [
            (0.0, 0.0),
            (8.0, 9.0),
            (3.0, 9.0),
            (3.0, 20.0),
            (-3.0, 20.0),
            (-3.0, 9.0),
            (-8.0, 9.0),
        ];
        let pts: Vec<Pt> = shape.iter().map(|p| (x + p.0, y + p.1 * dir)).collect();
        self.g.body.push(bounds(&pts));
        self.g.polys.push((pts.clone(), self.color));
        // smooths the edges
        self.g.strokes.push(Stroke {
            pts,
            closed: true,
            color: self.color,
            width: 1.0,
            dash: LineDash::Solid,
        });
        self.anchor_handles();
        if self.d.style.text.is_empty() {
            return;
        }
        let size = self.d.style.font_size;
        let lh = size * NOTE_LINE_HEIGHT;
        let lines: Vec<&str> = self.d.style.text.split('\n').collect();
        let h = lh * lines.len() as f64;
        let top = if dir > 0.0 { y + 24.0 } else { y - 24.0 - h };
        let mut w: f64 = 0.0;
        for (i, line) in lines.iter().enumerate() {
            w = w.max(text_width(line, size));
            self.g.labels.push(Label {
                text: (*line).to_owned(),
                x,
                y: top + lh * (i as f64 + 0.5),
                size,
                color: self.color,
                align: TextAlign::Center,
            });
        }
        self.g.body.push(Rect::new(x - w / 2.0, top, w, h));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_offsets_are_perpendicular() {
        assert_eq!(side_offset((0.0, 0.0), (10.0, 0.0), (3.0, 4.0)), (0.0, 4.0));
        let off = side_offset((0.0, 0.0), (10.0, 10.0), (10.0, 0.0));
        assert_eq!(off, (5.0, -5.0));
        assert_eq!(side_offset((1.0, 1.0), (1.0, 1.0), (4.0, 5.0)), (3.0, 4.0));
    }

    #[test]
    fn curves_pass_their_points() {
        let c = curve_through((0.0, 0.0), (10.0, 0.0), (5.0, 8.0));
        assert_eq!(c[0], (0.0, 0.0));
        assert_eq!(c[CURVE_STEPS / 2], (5.0, 8.0));
        assert_eq!(c[CURVE_STEPS], (10.0, 0.0));
    }
}
