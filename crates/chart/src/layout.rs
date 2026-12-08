//! Pane layout: where the main pane, the volume overlay and the axes sit.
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
/// Advance width of one character as a fraction of the font size. The chart uses a
/// monospace font (tabular figures), so text width is `chars * size * CHAR_ADVANCE_EM`.
pub const CHAR_ADVANCE_EM: f64 = 0.602;
/// Fraction of the main pane (at the bottom) used by the volume overlay.
pub const VOLUME_FRACTION: f64 = 0.2;

/// Width of `text` at `font_size`, in logical pixels.
pub fn text_width(text: &str, font_size: f64) -> f64 {
    text.chars().count() as f64 * font_size * CHAR_ADVANCE_EM
}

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

/// Which part of the chart a point is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HitArea {
    /// The main pane (candles and volume overlay).
    Pane,
    /// The price axis on the right.
    PriceAxis,
    /// The time axis at the bottom.
    TimeAxis,
    /// The corner between both axes, or outside the chart.
    None,
}

/// Resolved layout of a single-pane chart.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Layout {
    /// Whole chart size.
    pub size: Rect,
    /// Main pane.
    pub pane: Rect,
    /// Volume overlay (bottom part of the main pane).
    pub volume: Rect,
    /// Price axis, right of the pane.
    pub price_axis: Rect,
    /// Time axis, below the pane.
    pub time_axis: Rect,
}

impl Layout {
    /// Lays out a chart of `width` x `height` with a price axis `price_axis_width` wide.
    pub fn compute(width: f64, height: f64, price_axis_width: f64) -> Self {
        let width = width.max(0.0);
        let height = height.max(0.0);
        let axis_w = price_axis_width.max(MIN_PRICE_AXIS_WIDTH).min(width);
        let axis_h = TIME_AXIS_HEIGHT.min(height);
        let pane = Rect::new(0.0, 0.0, width - axis_w, height - axis_h);
        let vol_h = pane.h * VOLUME_FRACTION;
        Self {
            size: Rect::new(0.0, 0.0, width, height),
            pane,
            volume: Rect::new(0.0, pane.bottom() - vol_h, pane.w, vol_h),
            price_axis: Rect::new(pane.right(), 0.0, axis_w, pane.h),
            time_axis: Rect::new(0.0, pane.bottom(), pane.w, axis_h),
        }
    }

    /// Which area the point is over.
    pub fn hit(&self, x: f64, y: f64) -> HitArea {
        if self.pane.contains(x, y) {
            HitArea::Pane
        } else if self.price_axis.contains(x, y) {
            HitArea::PriceAxis
        } else if self.time_axis.contains(x, y) {
            HitArea::TimeAxis
        } else {
            HitArea::None
        }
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
        assert_eq!(l.hit(10.0, 10.0), HitArea::Pane);
        assert_eq!(l.hit(750.0, 10.0), HitArea::PriceAxis);
        assert_eq!(l.hit(10.0, 590.0), HitArea::TimeAxis);
        assert_eq!(l.hit(790.0, 590.0), HitArea::None);
        assert_eq!(l.hit(-1.0, 10.0), HitArea::None);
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
