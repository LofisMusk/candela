//! Pane layout: where the main pane, the indicator panes, the volume overlay and the axes
//! sit.
//!
//! All values are logical pixels (CSS pixels / points); the renderer multiplies by the
//! scale factor.

/// Height of the time axis.
pub const TIME_AXIS_HEIGHT: f64 = 28.0;
/// Narrowest price axis.
pub const MIN_PRICE_AXIS_WIDTH: f64 = 56.0;
/// Horizontal padding inside axis labels.
pub const LABEL_PADDING_X: f64 = 8.0;
/// Font size of axis and crosshair labels.
pub const AXIS_FONT_SIZE: f64 = 12.0;
/// Font size of the status line.
pub const STATUS_FONT_SIZE: f64 = 13.0;
/// Fraction of the main pane (at the bottom) used by the volume overlay.
pub const VOLUME_FRACTION: f64 = 0.2;

/// Width of `text` at `font_size`, in logical pixels (measured with the chart font).
pub use crate::font::text_width;

/// An axis-aligned rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width.
    pub w: f64,
    /// Height.
    pub h: f64,
}

impl Rect {
    /// Builds a rectangle.
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    /// Right edge.
    pub fn right(&self) -> f64 {
        self.x + self.w
    }

    /// Bottom edge.
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }

    /// Whether the point is inside (left/top edges inclusive, right/bottom exclusive).
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

/// Which part of the chart a point is over. Pane `0` is the main (price) pane; indicator
/// panes follow from top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HitArea {
    /// A pane's plotting area.
    Pane(usize),
    /// A pane's price axis on the right.
    PriceAxis(usize),
    /// The separator above pane `i` (`i >= 1`); dragging it resizes panes `i - 1` and `i`.
    Separator(usize),
    /// The time axis at the bottom.
    TimeAxis,
    /// The corner between both axes, or outside the chart.
    None,
}

/// One pane: its plotting area and its price axis.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PaneLayout {
    /// Plotting area.
    pub rect: Rect,
    /// Price axis right of it.
    pub axis: Rect,
}

/// Resolved layout: panes stacked top to bottom, price axes on the right, the time axis at
/// the bottom.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layout {
    /// Whole chart size.
    pub size: Rect,
    /// Main pane (same as `panes[0].rect`).
    pub pane: Rect,
    /// Volume overlay (bottom part of the main pane).
    pub volume: Rect,
    /// Price axis of the main pane (same as `panes[0].axis`).
    pub price_axis: Rect,
    /// Time axis, below all panes.
    pub time_axis: Rect,
    /// All panes; `panes[0]` is the main pane.
    pub panes: Vec<PaneLayout>,
}

/// Default height weight of the main pane.
pub const MAIN_PANE_WEIGHT: f64 = 1.0;
/// Default height weight of a new indicator pane (relative to the main pane).
pub const INDICATOR_PANE_WEIGHT: f64 = 0.3;
/// Smallest pane height a separator drag can produce (logical px).
pub const MIN_PANE_HEIGHT: f64 = 32.0;
/// Half the height of the zone around a separator that grabs it (logical px).
pub const SEPARATOR_HIT: f64 = 4.0;

impl Layout {
    /// Lays out a single-pane chart of `width` x `height` with a price axis
    /// `price_axis_width` wide.
    pub fn compute(width: f64, height: f64, price_axis_width: f64) -> Self {
        Self::compute_panes(width, height, price_axis_width, &[MAIN_PANE_WEIGHT])
    }

    /// Lays out panes stacked by `weights` (relative heights; `weights[0]` is the main pane).
    /// Pane edges are rounded to whole logical pixels.
    pub fn compute_panes(width: f64, height: f64, price_axis_width: f64, weights: &[f64]) -> Self {
        let width = width.max(0.0);
        let height = height.max(0.0);
        let axis_w = price_axis_width.max(MIN_PRICE_AXIS_WIDTH).min(width);
        let axis_h = TIME_AXIS_HEIGHT.min(height);
        let avail = height - axis_h;
        let pane_w = width - axis_w;
        let weight = |w: &f64| if w.is_finite() && *w > 0.0 { *w } else { 0.0 };
        let total: f64 = weights
            .iter()
            .map(weight)
            .sum::<f64>()
            .max(f64::MIN_POSITIVE);
        let count = weights.len().max(1);
        let mut panes = Vec::with_capacity(count);
        let mut acc = 0.0;
        let mut top = 0.0;
        for i in 0..count {
            acc += weights.get(i).map_or(1.0, weight);
            let bottom = if i + 1 == count {
                avail
            } else {
                (avail * acc / total).round().clamp(top, avail)
            };
            panes.push(PaneLayout {
                rect: Rect::new(0.0, top, pane_w, bottom - top),
                axis: Rect::new(pane_w, top, axis_w, bottom - top),
            });
            top = bottom;
        }
        let pane = panes[0].rect;
        let vol_h = pane.h * VOLUME_FRACTION;
        Self {
            size: Rect::new(0.0, 0.0, width, height),
            pane,
            volume: Rect::new(0.0, pane.bottom() - vol_h, pane.w, vol_h),
            price_axis: panes[0].axis,
            time_axis: Rect::new(0.0, avail, pane_w, axis_h),
            panes,
        }
    }

    /// Which area the point is over.
    pub fn hit(&self, x: f64, y: f64) -> HitArea {
        if x >= 0.0 && x < self.size.w {
            for (i, p) in self.panes.iter().enumerate().skip(1) {
                if (y - p.rect.y).abs() <= SEPARATOR_HIT {
                    return HitArea::Separator(i);
                }
            }
        }
        for (i, p) in self.panes.iter().enumerate() {
            if p.rect.contains(x, y) {
                return HitArea::Pane(i);
            }
            if p.axis.contains(x, y) {
                return HitArea::PriceAxis(i);
            }
        }
        if self.time_axis.contains(x, y) {
            HitArea::TimeAxis
        } else {
            HitArea::None
        }
    }

    /// Index of the pane whose rows contain `y` (plotting area or axis), if any.
    pub fn pane_at_y(&self, y: f64) -> Option<usize> {
        self.panes
            .iter()
            .position(|p| y >= p.rect.y && y < p.rect.bottom())
    }
}

/// Price axis width that fits the longest of `labels`.
pub fn price_axis_width<'a>(labels: impl IntoIterator<Item = &'a str>) -> f64 {
    labels
        .into_iter()
        .map(|l| text_width(l, AXIS_FONT_SIZE) + 2.0 * LABEL_PADDING_X)
        .fold(MIN_PRICE_AXIS_WIDTH, f64::max)
        .ceil()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_splits_areas() {
        let l = Layout::compute(800.0, 600.0, 64.0);
        assert_eq!(l.pane, Rect::new(0.0, 0.0, 736.0, 572.0));
        assert_eq!(l.price_axis, Rect::new(736.0, 0.0, 64.0, 572.0));
        assert_eq!(l.time_axis, Rect::new(0.0, 572.0, 736.0, 28.0));
        assert!((l.volume.h - 114.4).abs() < 1e-9);
        assert_eq!(l.volume.bottom(), l.pane.bottom());
    }

    #[test]
    fn hit_testing() {
        let l = Layout::compute(800.0, 600.0, 64.0);
        assert_eq!(l.hit(10.0, 10.0), HitArea::Pane(0));
        assert_eq!(l.hit(750.0, 10.0), HitArea::PriceAxis(0));
        assert_eq!(l.hit(10.0, 590.0), HitArea::TimeAxis);
        assert_eq!(l.hit(790.0, 590.0), HitArea::None);
        assert_eq!(l.hit(-1.0, 10.0), HitArea::None);
    }

    #[test]
    fn panes_stack_by_weight_and_separators_hit() {
        let l = Layout::compute_panes(800.0, 628.0, 64.0, &[1.0, 0.25, 0.25]);
        assert_eq!(l.panes.len(), 3);
        // 600 px available: 400 / 100 / 100
        assert_eq!(l.panes[0].rect, Rect::new(0.0, 0.0, 736.0, 400.0));
        assert_eq!(l.panes[1].rect, Rect::new(0.0, 400.0, 736.0, 100.0));
        assert_eq!(l.panes[2].rect, Rect::new(0.0, 500.0, 736.0, 100.0));
        assert_eq!(l.panes[2].axis, Rect::new(736.0, 500.0, 64.0, 100.0));
        assert_eq!(l.pane, l.panes[0].rect);
        assert_eq!(l.time_axis.y, 600.0);
        assert_eq!(l.hit(100.0, 402.0), HitArea::Separator(1));
        assert_eq!(l.hit(750.0, 497.0), HitArea::Separator(2));
        assert_eq!(l.hit(100.0, 450.0), HitArea::Pane(1));
        assert_eq!(l.hit(750.0, 550.0), HitArea::PriceAxis(2));
        assert_eq!(l.pane_at_y(450.0), Some(1));
        assert_eq!(l.pane_at_y(610.0), None);
        // degenerate weights do not panic and still cover the height
        let l = Layout::compute_panes(100.0, 50.0, 64.0, &[0.0, f64::NAN]);
        assert_eq!(l.panes[1].rect.bottom(), l.time_axis.y);
    }

    #[test]
    fn tiny_and_axis_width() {
        let l = Layout::compute(20.0, 10.0, 64.0);
        assert_eq!(l.pane.w, 0.0);
        assert_eq!(l.pane.h, 0.0);
        assert_eq!(price_axis_width(["1.00"]), MIN_PRICE_AXIS_WIDTH);
        // 10 chars * 12 px * 0.602 + 16 = 88.24 -> 89
        assert_eq!(price_axis_width(["1.00", "1234567.89"]), 89.0);
    }
}
