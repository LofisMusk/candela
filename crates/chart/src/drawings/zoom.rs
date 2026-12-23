//! Zoom to a dragged box, and the way back.

use candela_model::TimestampMs;

use super::geom::{Geom, Seg};
use super::kinds::ToolKind;
use super::model::{DrawingPoint, LineDash};
use super::{DrawingState, Op};
use crate::chart::Chart;
use crate::layout::Rect;

/// Boxes with a side shorter than this (logical px) are ignored: a click, not a drag.
const MIN_BOX: f64 = 4.0;
/// How many views "zoom out" remembers.
const MAX_VIEWS: usize = 20;

/// A view to go back to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct View {
    spacing: f64,
    /// Right offset when the latest bar was in view, else the time at the right edge.
    right: Result<f64, TimestampMs>,
    /// The price range, `None` with auto-scale.
    prices: Option<(f64, f64)>,
}

impl DrawingState {
    /// Forgets the views to go back to (the user or the host chose another view).
    pub(crate) fn clear_zoom(&mut self) {
        self.views.clear();
    }
}

impl Chart {
    fn view(&self) -> Option<View> {
        let time = &self.time;
        let edge = time.x_to_index(time.width());
        Some(View {
            spacing: time.bar_spacing(),
            right: if time.follows_latest() {
                Ok(time.right_offset())
            } else {
                Err(self.time_at_fraction(edge)?)
            },
            prices: (!self.price.auto_scale()).then(|| self.price.price_range()),
        })
    }

    /// Zooms to the box between two points in time and price (turns auto-scale off).
    /// Returns `false` for a box that is too small.
    pub fn zoom_to_box(&mut self, a: DrawingPoint, b: DrawingPoint) -> bool {
        let (Some(ia), Some(ib)) = (self.index_at(a.time), self.index_at(b.time)) else {
            return false;
        };
        let (i0, i1) = (ia.min(ib), ia.max(ib));
        let height = (self.d_y(a.price) - self.d_y(b.price)).abs();
        let width = (i1 - i0) * self.time.bar_spacing();
        // NaN counts as too small
        if !(height >= MIN_BOX && width >= MIN_BOX) {
            return false;
        }
        let Some(view) = self.view() else {
            return false;
        };
        self.view_moved();
        let last = self.time.bar_count() as f64 - 1.0;
        let (lo, hi) = (a.price.min(b.price), a.price.max(b.price));
        // twice: new prices can change the width of the axis, and with it the pane
        for _ in 0..2 {
            self.time.set_bar_spacing(self.time.width() / (i1 - i0));
            // in the middle when the spacing hit its limit
            let shown = self.time.width() / self.time.bar_spacing();
            self.time
                .set_right_offset((i0 + i1 + shown) / 2.0 - last - 0.5);
            // the percent scale's base follows the view, so prices come after it
            self.relayout();
            let (from, to) = (self.price.to_internal(lo), self.price.to_internal(hi));
            let (top, bottom) = self.price.margins();
            self.price.set_auto_scale(false);
            self.price.fit_prices(
                self.price.from_internal(from + bottom * (to - from)),
                self.price.from_internal(to - top * (to - from)),
            );
            self.relayout();
        }
        let views = &mut self.drawings.views;
        if views.len() == MAX_VIEWS {
            views.remove(0);
        }
        views.push(view);
        true
    }

    /// Whether [`Chart::zoom_back`] has somewhere to go.
    pub fn can_zoom_back(&self) -> bool {
        !self.drawings.views.is_empty()
    }

    /// Goes back to the view before the last [`Chart::zoom_to_box`]. Returns `false` when
    /// there is none (also after the view was reset, fitted or got new bars).
    pub fn zoom_back(&mut self) -> bool {
        let Some(v) = self.drawings.views.pop() else {
            return false;
        };
        self.view_moved();
        self.time.set_bar_spacing(v.spacing);
        match v.right {
            Ok(offset) => self.time.set_right_offset(offset),
            Err(t) => {
                if let Some(i) = self.index_at(t) {
                    self.time
                        .set_right_offset(i - self.time.bar_count() as f64 + 0.5);
                }
            }
        }
        self.price.set_auto_scale(v.prices.is_none());
        self.relayout();
        if let Some((lo, hi)) = v.prices {
            for _ in 0..2 {
                self.price.fit_prices(lo, hi);
                self.relayout();
            }
        }
        true
    }

    /// The box being dragged.
    pub(crate) fn zoom_box_geom(&self) -> Option<Geom> {
        let Op::Create {
            tool: ToolKind::Zoom,
            points,
            cursor: Some(b),
            ..
        } = &self.drawings.op
        else {
            return None;
        };
        let a = points.first()?;
        let (xa, ya) = (self.d_x(a.time)?, self.d_y(a.price));
        let (xb, yb) = (self.d_x(b.time)?, self.d_y(b.price));
        let r = Rect::new(xa.min(xb), ya.min(yb), (xb - xa).abs(), (yb - ya).abs());
        let color = self.theme.accent;
        let line = |a, b| Seg {
            a,
            b,
            color,
            width: 1.0,
            dash: LineDash::Solid,
        };
        Some(Geom {
            fills: vec![(r, color.with_alpha(0.15))],
            segs: vec![
                line((r.x, r.y), (r.right(), r.y)),
                line((r.right(), r.y), (r.right(), r.bottom())),
                line((r.right(), r.bottom()), (r.x, r.bottom())),
                line((r.x, r.bottom()), (r.x, r.y)),
            ],
            ..Geom::default()
        })
    }
}
