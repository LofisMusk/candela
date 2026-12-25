//! What dragging a drawing or one of its handles changes.

use super::geom::Pt;
use super::kinds::DrawingKind as K;
use super::lines::channel_offset;
use super::model::{Drawing, DrawingPoint};
use super::position::clamp_position;
use super::shapes::{bounds, corners, side_offset};
use crate::chart::Chart;
use crate::trading::snap_to_tick;

impl Chart {
    fn anchor_xy(&self, d: &Drawing) -> Option<Vec<Pt>> {
        d.points
            .iter()
            .map(|p| Some((self.d_x(p.time)?, self.d_y(p.price))))
            .collect()
    }

    /// The point `Shift` constrains handle `h` against, if it does.
    pub(crate) fn handle_anchor(d: &Drawing, h: usize) -> Option<DrawingPoint> {
        if !d.kind.angle_constrained() {
            return None;
        }
        let i = if d.kind.is_open_ended() {
            if h == 0 { 1 } else { h - 1 }
        } else if h < 2 {
            1 - h
        } else {
            return None;
        };
        d.points.get(i).copied()
    }

    /// `orig` with handle `h` dragged to (x, y); `p` is the snapped point there.
    pub(crate) fn drag_handle(
        &self,
        orig: &Drawing,
        h: usize,
        p: DrawingPoint,
        (x, y): Pt,
    ) -> Option<Drawing> {
        let mut d = orig.clone();
        match d.kind {
            // the middle of a rectangle's side moves one point's time or price
            K::Rectangle if (4..8).contains(&h) => match h {
                4 => d.points[0].time = p.time,
                5 => d.points[1].time = p.time,
                6 => d.points[0].price = p.price,
                _ => d.points[1].price = p.price,
            },
            // corners that take the time of one point and the price of the other
            K::Rectangle | K::Ellipse | K::GannBox => {
                let (time, price) = *[(0, 0), (1, 1), (0, 1), (1, 0)].get(h)?;
                d.points[time].time = p.time;
                d.points[price].price = p.price;
            }
            K::ParallelChannel | K::FibChannel | K::RotatedRectangle => {
                if h >= 2 {
                    d.points[2] = p;
                } else {
                    let old = self.anchor_xy(orig)?;
                    d.points[h] = p;
                    let new = self.anchor_xy(&d)?;
                    // the width stays
                    if let Some(c) = keep_width(d.kind, &old, &new) {
                        d.points[2] = self.d_point_free(c.0, c.1)?;
                    }
                }
            }
            K::FlatChannel if h >= 2 => d.points[2].price = p.price,
            K::RegressionTrend => d.points.get_mut(h)?.time = p.time,
            K::LongPosition | K::ShortPosition => {
                let tick = self.tick_size();
                let price = snap_to_tick(p.price, tick);
                match h {
                    0 => {
                        d.points[0] = DrawingPoint {
                            time: p.time,
                            price,
                        };
                    }
                    1 => {
                        d.points[1].time = p.time;
                        d.points[2].time = p.time;
                    }
                    _ => d.points.get_mut(h - 1)?.price = price,
                }
                clamp_position(&mut d, tick);
            }
            K::Brush | K::Highlighter => {
                let pts = self.anchor_xy(orig)?;
                let c = corners(&bounds(&pts));
                let (from, fixed) = (*c.get(h)?, *c.get(3 - h.min(3))?);
                let scale = |to: f64, from: f64, fixed: f64| {
                    if (from - fixed).abs() < 1.0 {
                        1.0
                    } else {
                        (to - fixed) / (from - fixed)
                    }
                };
                let (sx, sy) = (scale(x, from.0, fixed.0), scale(y, from.1, fixed.1));
                for (point, q) in d.points.iter_mut().zip(&pts) {
                    *point = self.d_point_free(
                        fixed.0 + (q.0 - fixed.0) * sx,
                        fixed.1 + (q.1 - fixed.1) * sy,
                    )?;
                }
            }
            _ => *d.points.get_mut(h)? = p,
        }
        Some(d)
    }

    /// `orig` moved by (dx, dy) logical px: whole bars, except for freehand strokes.
    pub(crate) fn move_drawing(&self, orig: &Drawing, dx: f64, dy: f64) -> Drawing {
        let mut d = orig.clone();
        let mut bars = dx / self.time.bar_spacing();
        if !d.kind.is_freehand() {
            bars = bars.round();
        }
        for p in &mut d.points {
            if bars != 0.0
                && let Some(t) = self
                    .index_at(p.time)
                    .and_then(|i| self.time_at_fraction(i + bars))
            {
                p.time = t;
            }
            if dy != 0.0 && !d.kind.is_position() {
                let price = self.d_price(self.d_y(p.price) + dy);
                if price.is_finite() {
                    p.price = price;
                }
            }
        }
        if d.kind.is_position() && dy != 0.0 {
            // one distance for all three, so that risk and reward stay
            let tick = self.tick_size();
            let entry = orig.points[0].price;
            let by = snap_to_tick(self.d_price(self.d_y(entry) + dy), tick) - entry;
            if by.is_finite() {
                for p in &mut d.points {
                    p.price = snap_to_tick(p.price + by, tick);
                }
            }
        }
        d
    }
}

/// Where the third point of a channel or rotated rectangle goes when one of the first two
/// moved from `old` to `new`; `None` leaves it.
fn keep_width(kind: K, old: &[Pt], new: &[Pt]) -> Option<Pt> {
    let (a, b) = (new[0], new[1]);
    if kind == K::RotatedRectangle {
        let off = side_offset(old[0], old[1], old[2]);
        let sign = (old[1].0 - old[0].0) * off.1 - (old[1].1 - old[0].1) * off.0;
        let width = off.0.hypot(off.1) * if sign < 0.0 { -1.0 } else { 1.0 };
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = dx.hypot(dy);
        return (len > 1e-6).then(|| {
            (
                (a.0 + b.0) / 2.0 - dy / len * width,
                (a.1 + b.1) / 2.0 + dx / len * width,
            )
        });
    }
    let off = channel_offset(old[0], old[1], old[2]);
    let dx = b.0 - a.0;
    if off.0 != 0.0 || dx.abs() < 1e-6 {
        return None;
    }
    let x = old[2].0;
    Some((x, a.1 + (b.1 - a.1) * (x - a.0) / dx + off.1))
}
