//! Horizontal axis: bar spacing, right offset and index <-> pixel conversion.
//!
//! Bars are addressed by their *logical index* (`0` = oldest bar, `bar_count - 1` = latest).
//! Fractional indices are allowed (for in-between positions and the empty space right of the
//! latest bar). The view is described by two numbers:
//!
//! - `bar_spacing`: pixels per bar;
//! - `right_offset`: how many bars of empty space are left between the latest bar and the
//!   right edge of the pane (negative when scrolled back into history).
//!
//! Keeping the view anchored to the latest bar means new bars scroll in naturally and a
//! resize keeps the right edge in place.

use candela_model::{Bar, TimestampMs};

/// Default pixels per bar.
pub const DEFAULT_BAR_SPACING: f64 = 6.0;
/// Default empty space (in bars) right of the latest bar.
pub const DEFAULT_RIGHT_OFFSET: f64 = 5.0;
/// Smallest allowed bar spacing (most zoomed out).
pub const MIN_BAR_SPACING: f64 = 0.5;
/// Largest allowed bar spacing (most zoomed in).
pub const MAX_BAR_SPACING: f64 = 50.0;
/// At least this many bars stay on screen when scrolling to either end.
const MIN_VISIBLE_BARS: f64 = 2.0;

/// The time (horizontal) scale of a chart.
#[derive(Debug, Clone, PartialEq)]
pub struct TimeScale {
    width: f64,
    bar_spacing: f64,
    right_offset: f64,
    bar_count: usize,
}

impl TimeScale {
    /// A scale for a pane `width` logical pixels wide, with default spacing and offset.
    pub fn new(width: f64) -> Self {
        Self {
            width: width.max(0.0),
            bar_spacing: DEFAULT_BAR_SPACING,
            right_offset: DEFAULT_RIGHT_OFFSET,
            bar_count: 0,
        }
    }

    /// Pane width in logical pixels.
    pub fn width(&self) -> f64 {
        self.width
    }

    /// Pixels per bar.
    pub fn bar_spacing(&self) -> f64 {
        self.bar_spacing
    }

    /// Empty space right of the latest bar, in bars.
    pub fn right_offset(&self) -> f64 {
        self.right_offset
    }

    /// Number of bars the scale knows about.
    pub fn bar_count(&self) -> usize {
        self.bar_count
    }

    /// Changes the pane width; the right edge stays anchored.
    pub fn set_width(&mut self, width: f64) {
        self.width = width.max(0.0);
        self.clamp();
    }

    /// Replaces the bar count (after loading a new series).
    pub fn set_bar_count(&mut self, count: usize) {
        self.bar_count = count;
        self.clamp();
    }

    /// Registers one new bar appended at the end. If the latest bar was on screen the view
    /// follows the new bar; if the user had scrolled back, the view stays where it is.
    pub fn bar_appended(&mut self) {
        let following = self.follows_latest();
        self.bar_count += 1;
        if !following {
            self.right_offset -= 1.0;
        }
        self.clamp();
    }

    /// Registers `count` newer bars appended while the view shows history: the visible
    /// bars stay where they are.
    pub fn bars_appended_behind(&mut self, count: usize) {
        self.bar_count += count;
        self.right_offset -= count as f64;
        self.clamp();
    }

    /// Whether the latest bar is on screen, so that the view follows new bars.
    pub fn follows_latest(&self) -> bool {
        self.right_offset >= -0.5
    }

    /// Puts the right side of bar `index` at the right edge, keeping the spacing.
    pub fn align_right(&mut self, index: f64) {
        self.right_offset = index - self.last_index();
        self.clamp();
    }

    /// Puts bar `index` in the middle of the pane, keeping the spacing.
    pub fn center_on(&mut self, index: f64) {
        self.right_offset = index - self.last_index() - 0.5 + self.width / 2.0 / self.bar_spacing;
        self.clamp();
    }

    /// Sets the bar spacing (clamped), keeping the right edge anchored.
    pub fn set_bar_spacing(&mut self, spacing: f64) {
        self.bar_spacing = clamp_spacing(spacing);
        self.clamp();
    }

    /// Sets the right offset in bars (clamped).
    pub fn set_right_offset(&mut self, offset: f64) {
        self.right_offset = offset;
        self.clamp();
    }

    fn last_index(&self) -> f64 {
        self.bar_count as f64 - 1.0
    }

    /// X coordinate (logical px, relative to the pane) of the centre of logical index `index`.
    pub fn index_to_x(&self, index: f64) -> f64 {
        self.width - (self.last_index() + self.right_offset - index + 0.5) * self.bar_spacing
    }

    /// Logical (fractional) index at x. Bar `i` covers `i - 0.5 .. i + 0.5`.
    pub fn x_to_index(&self, x: f64) -> f64 {
        self.last_index() + self.right_offset + 0.5 - (self.width - x) / self.bar_spacing
    }

    /// The bar index nearest to x (may be negative or past the latest bar).
    pub fn x_to_bar(&self, x: f64) -> i64 {
        self.x_to_index(x).round() as i64
    }

    /// Inclusive range of existing bar indices that are at least partly visible.
    pub fn visible_range(&self) -> Option<(usize, usize)> {
        if self.bar_count == 0 || self.width <= 0.0 {
            return None;
        }
        let from = self.x_to_index(0.0).round().max(0.0);
        let to = self.x_to_index(self.width).round().min(self.last_index());
        (from <= to).then_some((from as usize, to as usize))
    }

    /// Multiplies the bar spacing by `factor`, keeping the point under `anchor_x` fixed.
    pub fn zoom(&mut self, anchor_x: f64, factor: f64) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let anchor_index = self.x_to_index(anchor_x);
        self.bar_spacing = clamp_spacing(self.bar_spacing * factor);
        self.right_offset =
            anchor_index - self.last_index() - 0.5 + (self.width - anchor_x) / self.bar_spacing;
        self.clamp();
    }

    /// Moves the content `dx` pixels to the right (dragging right reveals older bars).
    pub fn pan(&mut self, dx: f64) {
        if dx.is_finite() {
            self.right_offset -= dx / self.bar_spacing;
            self.clamp();
        }
    }

    /// Spacing and offset such that every bar fits into the pane.
    pub fn fit(&mut self) {
        if self.bar_count == 0 || self.width <= 0.0 {
            self.reset();
            return;
        }
        self.bar_spacing =
            clamp_spacing(self.width / (self.bar_count as f64 + DEFAULT_RIGHT_OFFSET));
        self.right_offset = DEFAULT_RIGHT_OFFSET;
        self.clamp();
    }

    /// Spacing and offset such that the latest `count` bars fill the pane (range buttons
    /// like "1Y"); `count` is capped at the number of bars.
    pub fn fit_last(&mut self, count: usize) {
        let count = count.min(self.bar_count);
        if count == 0 || self.width <= 0.0 {
            self.reset();
            return;
        }
        self.bar_spacing = clamp_spacing(self.width / (count as f64 + DEFAULT_RIGHT_OFFSET));
        self.right_offset = DEFAULT_RIGHT_OFFSET;
        self.clamp();
    }

    /// Default spacing and offset.
    pub fn reset(&mut self) {
        self.bar_spacing = DEFAULT_BAR_SPACING;
        self.right_offset = DEFAULT_RIGHT_OFFSET;
        self.clamp();
    }

    /// Brings the latest bar back to its default position, keeping the spacing.
    pub fn scroll_to_latest(&mut self) {
        self.right_offset = DEFAULT_RIGHT_OFFSET;
        self.clamp();
    }

    fn clamp(&mut self) {
        if self.bar_count == 0 || self.width <= 0.0 {
            return;
        }
        // The latest bar must stay MIN_VISIBLE_BARS away from the left edge, and the oldest
        // bar MIN_VISIBLE_BARS away from the right edge.
        let hi = self.width / self.bar_spacing - MIN_VISIBLE_BARS - 0.5;
        let lo = MIN_VISIBLE_BARS - 0.5 - self.last_index();
        self.right_offset = if lo > hi {
            hi
        } else {
            self.right_offset.clamp(lo, hi)
        };
    }
}

fn clamp_spacing(spacing: f64) -> f64 {
    if spacing.is_finite() {
        spacing.clamp(MIN_BAR_SPACING, MAX_BAR_SPACING)
    } else {
        DEFAULT_BAR_SPACING
    }
}

/// Typical distance between bars (the last interval), used to extrapolate times into the
/// empty area right of the latest bar.
fn bar_interval(bars: &[Bar]) -> Option<i64> {
    match bars {
        [.., a, b] if b.time > a.time => Some(b.time - a.time),
        _ => None,
    }
}

/// Time of the bar at `index`; indices past either end are extrapolated with the last bar
/// interval. `None` when there are no bars (or a single bar and `index` is not `0`).
pub fn index_to_time(bars: &[Bar], index: i64) -> Option<TimestampMs> {
    let last = bars.len().checked_sub(1)? as i64;
    if (0..=last).contains(&index) {
        return Some(bars[index as usize].time);
    }
    let interval = bar_interval(bars)?;
    if index > last {
        Some(bars[last as usize].time + (index - last) * interval)
    } else {
        Some(bars[0].time + index * interval)
    }
}

/// Fractional logical index of time `t`: exact for a bar's open time, interpolated between
/// bars and extrapolated outside the series. `bars` must be sorted by time.
pub fn time_to_index(bars: &[Bar], t: TimestampMs) -> Option<f64> {
    let first = bars.first()?;
    let last = bars.len() - 1;
    match bars.binary_search_by_key(&t, |b| b.time) {
        Ok(i) => Some(i as f64),
        Err(0) => {
            let interval = bar_interval(bars)?;
            Some((t - first.time) as f64 / interval as f64)
        }
        Err(i) if i > last => {
            let interval = bar_interval(bars)?;
            Some(last as f64 + (t - bars[last].time) as f64 / interval as f64)
        }
        Err(i) => {
            let (a, b) = (&bars[i - 1], &bars[i]);
            Some((i - 1) as f64 + (t - a.time) as f64 / (b.time - a.time) as f64)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scale(width: f64, bars: usize) -> TimeScale {
        let mut s = TimeScale::new(width);
        s.set_bar_count(bars);
        s
    }

    fn bars(times: &[i64]) -> Vec<Bar> {
        times
            .iter()
            .map(|&time| Bar {
                time,
                open: 1.0,
                high: 1.0,
                low: 1.0,
                close: 1.0,
                volume: 0.0,
            })
            .collect()
    }

    #[test]
    fn latest_bar_sits_right_offset_from_edge() {
        let s = scale(600.0, 100);
        // last bar centre = width - (right_offset + 0.5) * spacing
        assert_eq!(s.index_to_x(99.0), 600.0 - 5.5 * 6.0);
        assert_eq!(s.index_to_x(98.0), 600.0 - 6.5 * 6.0);
    }

    #[test]
    fn index_x_roundtrip_and_snapping() {
        let s = scale(800.0, 1000);
        for i in [0.0, 17.0, 512.5, 999.0, 1003.25] {
            assert!((s.x_to_index(s.index_to_x(i)) - i).abs() < 1e-9);
        }
        let x = s.index_to_x(990.0);
        assert_eq!(s.x_to_bar(x + 2.9), 990);
        assert_eq!(s.x_to_bar(x - 2.9), 990);
        assert_eq!(s.x_to_bar(x + 3.1), 991);
    }

    #[test]
    fn visible_range() {
        let s = scale(600.0, 1000);
        // 600 px / 6 px = 100 bar slots, 5 of them empty on the right.
        let (from, to) = s.visible_range().unwrap();
        assert_eq!(to, 999);
        assert_eq!(from, 999 - 94);
        assert!(scale(600.0, 0).visible_range().is_none());
    }

    #[test]
    fn zoom_keeps_anchor_fixed() {
        let mut s = scale(800.0, 1000);
        let anchor = 333.0;
        let before = s.x_to_index(anchor);
        s.zoom(anchor, 2.0);
        assert_eq!(s.bar_spacing(), 12.0);
        assert!((s.x_to_index(anchor) - before).abs() < 1e-9);
        s.zoom(anchor, 0.25);
        assert_eq!(s.bar_spacing(), 3.0);
        assert!((s.x_to_index(anchor) - before).abs() < 1e-9);
    }

    #[test]
    fn zoom_is_clamped() {
        let mut s = scale(800.0, 1000);
        s.zoom(400.0, 1000.0);
        assert_eq!(s.bar_spacing(), MAX_BAR_SPACING);
        s.zoom(400.0, 1e-6);
        assert_eq!(s.bar_spacing(), MIN_BAR_SPACING);
        s.zoom(400.0, f64::NAN);
        assert_eq!(s.bar_spacing(), MIN_BAR_SPACING);
    }

    #[test]
    fn pan_moves_content() {
        let mut s = scale(600.0, 1000);
        let x = s.index_to_x(950.0);
        s.pan(60.0);
        assert!((s.index_to_x(950.0) - (x + 60.0)).abs() < 1e-9);
        assert!((s.right_offset() - (DEFAULT_RIGHT_OFFSET - 10.0)).abs() < 1e-9);
    }

    #[test]
    fn pan_is_clamped_at_both_ends() {
        let mut s = scale(600.0, 1000);
        s.pan(-1e9); // drag far left: into the future
        let last_x = s.index_to_x(999.0);
        assert!((last_x - MIN_VISIBLE_BARS * 6.0).abs() < 1e-9);
        s.pan(1e9); // drag far right: into history
        let first_x = s.index_to_x(0.0);
        assert!((first_x - (600.0 - MIN_VISIBLE_BARS * 6.0)).abs() < 1e-9);
    }

    #[test]
    fn fit_shows_all_bars() {
        let mut s = scale(1050.0, 200);
        s.zoom(10.0, 5.0);
        s.fit();
        assert_eq!(s.bar_spacing(), 1050.0 / 205.0);
        let (from, to) = s.visible_range().unwrap();
        assert_eq!((from, to), (0, 199));
    }

    #[test]
    fn reset_and_scroll_to_latest() {
        let mut s = scale(600.0, 1000);
        s.zoom(100.0, 3.0);
        s.pan(500.0);
        s.scroll_to_latest();
        assert_eq!(s.right_offset(), DEFAULT_RIGHT_OFFSET);
        assert_eq!(s.bar_spacing(), 18.0);
        s.reset();
        assert_eq!(s.bar_spacing(), DEFAULT_BAR_SPACING);
    }

    #[test]
    fn append_follows_latest_or_keeps_history_view() {
        let mut s = scale(600.0, 1000);
        s.bar_appended();
        assert_eq!(s.right_offset(), DEFAULT_RIGHT_OFFSET);
        assert_eq!(s.visible_range().unwrap().1, 1000);

        s.pan(3000.0); // scrolled back 500 bars
        let x = s.index_to_x(400.0);
        s.bar_appended();
        assert!((s.index_to_x(400.0) - x).abs() < 1e-9);
    }

    #[test]
    fn newer_pages_keep_the_visible_bars() {
        let mut s = scale(600.0, 1000);
        s.align_right(999.0);
        let x = s.index_to_x(950.0);
        s.bars_appended_behind(400);
        assert!((s.index_to_x(950.0) - x).abs() < 1e-9);
        assert!(!s.follows_latest());
    }

    #[test]
    fn align_and_center() {
        let mut s = scale(600.0, 1000);
        s.align_right(500.0);
        assert!((s.index_to_x(500.0) - 597.0).abs() < 1e-9);
        s.center_on(400.0);
        assert!((s.index_to_x(400.0) - 300.0).abs() < 1e-9);
        assert_eq!(s.bar_spacing(), DEFAULT_BAR_SPACING);
    }

    #[test]
    fn resize_keeps_right_edge() {
        let mut s = scale(600.0, 1000);
        let gap = 600.0 - s.index_to_x(999.0);
        s.set_width(900.0);
        assert!((900.0 - s.index_to_x(999.0) - gap).abs() < 1e-9);
    }

    #[test]
    fn time_index_mapping() {
        let b = bars(&[1000, 2000, 3000, 5000]);
        assert_eq!(index_to_time(&b, 0), Some(1000));
        assert_eq!(index_to_time(&b, 3), Some(5000));
        assert_eq!(index_to_time(&b, 5), Some(9000));
        assert_eq!(index_to_time(&b, -1), Some(-1000));
        assert_eq!(time_to_index(&b, 2000), Some(1.0));
        assert_eq!(time_to_index(&b, 4000), Some(2.5));
        assert_eq!(time_to_index(&b, 9000), Some(5.0));
        assert_eq!(time_to_index(&b, 0), Some(-0.5));
        assert_eq!(index_to_time(&[], 0), None);
        assert_eq!(time_to_index(&[], 0), None);
        let one = bars(&[1000]);
        assert_eq!(index_to_time(&one, 0), Some(1000));
        assert_eq!(index_to_time(&one, 1), None);
    }
}
