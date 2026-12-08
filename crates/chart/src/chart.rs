//! The chart model: bars, scales, layout, crosshair and view operations.

use candela_model::{Bar, TimestampMs};

use crate::input::InputState;
use crate::keymap::Action;
use crate::layout::{Layout, MIN_PRICE_AXIS_WIDTH, price_axis_width};
use crate::price_scale::{PriceScale, PriceScaleMode, PriceTick};
use crate::theme::{Theme, ThemeKind};
use crate::ticks::{TimeTick, auto_decimals, format_crosshair_time, format_fixed, time_ticks};
use crate::time_scale::{TimeScale, index_to_time, time_to_index};

/// Minimum vertical distance between price axis labels (logical px).
pub const PRICE_TICK_SPACING: f64 = 36.0;
/// Minimum horizontal distance between time axis labels (logical px).
pub const TIME_TICK_SPACING: f64 = 72.0;
/// Zoom factor of one keyboard zoom step.
const KEY_ZOOM_FACTOR: f64 = 1.25;
const DAY_MS: i64 = 86_400_000;

/// Crosshair state, snapped to the nearest bar horizontally.
#[derive(Debug, Clone, PartialEq)]
pub struct Crosshair {
    /// X of the snapped bar centre (logical px).
    pub x: f64,
    /// Y of the pointer (logical px).
    pub y: f64,
    /// Bar index under the crosshair (may be past the latest bar).
    pub bar_index: i64,
    /// Price at `y`.
    pub price: f64,
    /// Time of the snapped bar (extrapolated in the empty area).
    pub time: Option<TimestampMs>,
    /// Label for the price axis.
    pub price_label: String,
    /// Label for the time axis.
    pub time_label: String,
}

/// The last price marker on the price axis.
#[derive(Debug, Clone, PartialEq)]
pub struct LastPrice {
    /// Close of the latest bar.
    pub price: f64,
    /// Y of the price (logical px).
    pub y: f64,
    /// Whether the latest bar is rising (close >= open); picks the `up`/`down` colour.
    pub up: bool,
    /// Formatted label.
    pub label: String,
}

/// A chart with one main pane (candles plus a volume overlay), a price axis and a time axis.
///
/// All coordinates are logical pixels with the origin at the chart's top-left corner. Every
/// mutation marks the chart dirty; the host renders when [`Chart::is_dirty`] is true and
/// then calls [`Chart::mark_clean`] (the renderer does this for you).
#[derive(Debug, Clone)]
pub struct Chart {
    pub(crate) bars: Vec<Bar>,
    pub(crate) theme: Theme,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) scale_factor: f64,
    pub(crate) layout: Layout,
    pub(crate) time: TimeScale,
    pub(crate) price: PriceScale,
    pub(crate) volume_visible: bool,
    pub(crate) volume_max: f64,
    pub(crate) price_precision: Option<usize>,
    pub(crate) title: String,
    pub(crate) apple_keys: bool,
    /// Pointer position driving the crosshair; `None` hides it.
    pub(crate) pointer: Option<(f64, f64)>,
    pub(crate) crosshair: Option<Crosshair>,
    pub(crate) input: InputState,
    pub(crate) dirty: bool,
}

impl Chart {
    /// An empty chart of `width` x `height` logical pixels. `scale_factor` is the device
    /// pixel ratio (physical pixels per logical pixel).
    pub fn new(width: f64, height: f64, scale_factor: f64) -> Self {
        let layout = Layout::compute(width, height, MIN_PRICE_AXIS_WIDTH);
        let mut chart = Self {
            bars: Vec::new(),
            theme: Theme::dark(),
            width: width.max(0.0),
            height: height.max(0.0),
            scale_factor: sanitize_scale(scale_factor),
            layout,
            time: TimeScale::new(layout.pane.w),
            price: PriceScale::new(layout.pane.h),
            volume_visible: true,
            volume_max: 0.0,
            price_precision: None,
            title: String::new(),
            apple_keys: false,
            pointer: None,
            crosshair: None,
            input: InputState::default(),
            dirty: true,
        };
        chart.relayout();
        chart
    }

    // ----- data -----------------------------------------------------------------------

    /// Replaces all bars. Bars are sorted by time and duplicates keep the last one. The view
    /// keeps its bar spacing, scrolls to the latest bar and turns auto-scale back on.
    pub fn set_bars(&mut self, mut bars: Vec<Bar>) {
        bars.sort_by_key(|b| b.time);
        bars.reverse();
        bars.dedup_by_key(|b| b.time);
        bars.reverse();
        self.bars = bars;
        self.time.set_bar_count(self.bars.len());
        self.time.scroll_to_latest();
        self.price.set_auto_scale(true);
        self.relayout();
    }

    /// Updates the latest bar (same time) or appends a new one (later time). Older bars are
    /// ignored and `false` is returned.
    pub fn update_last_bar(&mut self, bar: Bar) -> bool {
        match self.bars.last_mut() {
            Some(last) if last.time == bar.time => *last = bar,
            Some(last) if last.time > bar.time => return false,
            Some(_) => {
                self.bars.push(bar);
                self.time.bar_appended();
            }
            None => {
                self.bars.push(bar);
                self.time.set_bar_count(1);
                self.time.scroll_to_latest();
            }
        }
        self.relayout();
        true
    }

    /// All bars, oldest first.
    pub fn bars(&self) -> &[Bar] {
        &self.bars
    }

    // ----- appearance -----------------------------------------------------------------

    /// Switches between the dark and light theme.
    pub fn set_theme(&mut self, kind: ThemeKind) {
        self.theme = Theme::for_kind(kind);
        self.dirty = true;
    }

    /// The active theme.
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// Fixed number of price decimals (from the instrument's tick size); `None` = automatic.
    pub fn set_price_precision(&mut self, decimals: Option<u32>) {
        self.price_precision = decimals.map(|d| d.min(12) as usize);
        self.relayout();
    }

    /// Text shown at the start of the status line (e.g. `BTCUSDT · 1h · BINANCE`).
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
        self.dirty = true;
    }

    /// The status line title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Shows or hides the volume overlay.
    pub fn set_volume_visible(&mut self, visible: bool) {
        self.volume_visible = visible;
        self.dirty = true;
    }

    /// Whether the volume overlay is shown.
    pub fn volume_visible(&self) -> bool {
        self.volume_visible
    }

    /// Use ⌘ (true) or Ctrl (false) as the `Mod` key in shortcuts.
    pub fn set_apple_keymap(&mut self, apple: bool) {
        self.apple_keys = apple;
    }

    // ----- size and dirty state ---------------------------------------------------------

    /// Resizes the chart (logical px) and updates the device pixel ratio.
    pub fn resize(&mut self, width: f64, height: f64, scale_factor: f64) {
        self.width = width.max(0.0);
        self.height = height.max(0.0);
        self.scale_factor = sanitize_scale(scale_factor);
        let axis_w = self.layout.price_axis.w;
        self.apply_layout(axis_w);
        self.relayout();
    }

    /// Chart size in logical pixels.
    pub fn size(&self) -> (f64, f64) {
        (self.width, self.height)
    }

    /// Device pixel ratio.
    pub fn scale_factor(&self) -> f64 {
        self.scale_factor
    }

    /// Whether something changed since the last [`Chart::mark_clean`].
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Marks the current state as rendered.
    pub fn mark_clean(&mut self) {
        self.dirty = false;
    }

    /// Forces a redraw on the next frame.
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    // ----- model accessors --------------------------------------------------------------

    /// Current layout.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The time scale.
    pub fn time_scale(&self) -> &TimeScale {
        &self.time
    }

    /// The price scale of the main pane.
    pub fn price_scale(&self) -> &PriceScale {
        &self.price
    }

    /// Largest volume among the visible bars.
    pub fn visible_volume_max(&self) -> f64 {
        self.volume_max
    }

    /// The crosshair, when visible.
    pub fn crosshair(&self) -> Option<&Crosshair> {
        self.crosshair.as_ref()
    }

    /// Bar shown in the status line: the one under the crosshair, else the latest.
    pub fn status_bar(&self) -> Option<&Bar> {
        self.crosshair
            .as_ref()
            .and_then(|c| usize::try_from(c.bar_index).ok())
            .and_then(|i| self.bars.get(i))
            .or(self.bars.last())
    }

    /// The last price marker.
    pub fn last_price(&self) -> Option<LastPrice> {
        let bar = self.bars.last()?;
        Some(LastPrice {
            price: bar.close,
            y: self.price.price_to_y(bar.close),
            up: bar.close >= bar.open,
            label: self.format_axis_price(bar.close),
        })
    }

    /// Labelled price ticks for the current view.
    pub fn price_ticks(&self) -> Vec<PriceTick> {
        let mut ticks = self.price.ticks(PRICE_TICK_SPACING);
        if let Some(p) = self.price_precision
            && self.price.mode() != PriceScaleMode::Percentage
        {
            for t in &mut ticks {
                // never show more decimals than the instrument has
                let d = t.label.split('.').nth(1).map_or(0, str::len);
                if d > p {
                    t.label = format_fixed(t.price, p);
                }
            }
        }
        ticks
    }

    /// Labelled time ticks for the current view.
    pub fn time_ticks(&self) -> Vec<TimeTick> {
        time_ticks(&self.bars, &self.time, TIME_TICK_SPACING)
    }

    /// Whether bars are shorter than a day (selects the crosshair time format).
    pub fn is_intraday(&self) -> bool {
        match self.bars.as_slice() {
            [.., a, b] => b.time - a.time < DAY_MS || b.time % DAY_MS != 0,
            [b] => b.time % DAY_MS != 0,
            [] => false,
        }
    }

    // ----- conversions ------------------------------------------------------------------

    /// X (logical px) of time `t`, interpolated between bars and extrapolated outside them.
    pub fn time_to_x(&self, t: TimestampMs) -> Option<f64> {
        time_to_index(&self.bars, t).map(|i| self.time.index_to_x(i))
    }

    /// Time of the bar nearest to x (extrapolated outside the series).
    pub fn x_to_time(&self, x: f64) -> Option<TimestampMs> {
        index_to_time(&self.bars, self.time.x_to_bar(x))
    }

    /// Y (logical px) of a price in the main pane.
    pub fn price_to_y(&self, price: f64) -> f64 {
        self.price.price_to_y(price)
    }

    /// Price at y in the main pane.
    pub fn y_to_price(&self, y: f64) -> f64 {
        self.price.y_to_price(y)
    }

    /// Formats a price for axis labels (percent in percentage mode).
    pub fn format_axis_price(&self, price: f64) -> String {
        if self.price.mode() == PriceScaleMode::Percentage {
            let mut s = format_fixed(self.price.to_internal(price), 2);
            s.push('%');
            s
        } else {
            self.format_price(price)
        }
    }

    /// Formats a price with the instrument precision (or an automatic one).
    pub fn format_price(&self, price: f64) -> String {
        let reference = self.bars.last().map_or(price, |b| b.close);
        let decimals = self
            .price_precision
            .unwrap_or_else(|| auto_decimals(reference));
        format_fixed(price, decimals)
    }

    // ----- view operations --------------------------------------------------------------

    /// Zooms the time scale by `factor` around `anchor_x`.
    pub fn zoom(&mut self, anchor_x: f64, factor: f64) {
        self.time.zoom(anchor_x, factor);
        self.relayout();
    }

    /// Pans by `dx`, `dy` pixels (vertical only when auto-scale is off).
    pub fn pan(&mut self, dx: f64, dy: f64) {
        self.time.pan(dx);
        self.price.pan(dy);
        self.relayout();
    }

    /// Fits all bars into the pane.
    pub fn fit(&mut self) {
        self.time.fit();
        self.price.set_auto_scale(true);
        self.relayout();
    }

    /// Default spacing, latest bar in view, auto-scale on (`Alt+R`).
    pub fn reset_view(&mut self) {
        self.time.reset();
        self.price.set_auto_scale(true);
        self.relayout();
    }

    /// Scrolls the latest bar back into its default position.
    pub fn scroll_to_latest(&mut self) {
        self.time.scroll_to_latest();
        self.relayout();
    }

    /// Sets the price scale mode.
    pub fn set_price_scale_mode(&mut self, mode: PriceScaleMode) {
        self.price.set_mode(mode);
        self.relayout();
    }

    /// Inverts the price scale or turns inversion off.
    pub fn set_inverted(&mut self, inverted: bool) {
        self.price.set_inverted(inverted);
        self.relayout();
    }

    /// Turns price auto-scale on or off.
    pub fn set_auto_scale(&mut self, auto: bool) {
        self.price.set_auto_scale(auto);
        self.relayout();
    }

    /// Scales the price range by `factor` around its centre (turns auto-scale off).
    pub fn scale_price(&mut self, factor: f64) {
        self.price.scale_range(factor);
        self.relayout();
    }

    /// Runs a keyboard action.
    pub fn apply(&mut self, action: Action) {
        let pane_w = self.layout.pane.w;
        let step = (pane_w * 0.05).max(self.time.bar_spacing());
        match action {
            Action::ScrollLeft => self.pan(step, 0.0),
            Action::ScrollRight => self.pan(-step, 0.0),
            Action::ZoomIn => self.zoom(pane_w, KEY_ZOOM_FACTOR),
            Action::ZoomOut => self.zoom(pane_w, 1.0 / KEY_ZOOM_FACTOR),
            Action::ResetView => self.reset_view(),
            Action::ScrollToLatest => self.scroll_to_latest(),
            Action::ToggleInvert => self.set_inverted(!self.price.inverted()),
            Action::ToggleLog => self.toggle_mode(PriceScaleMode::Logarithmic),
            Action::TogglePercent => self.toggle_mode(PriceScaleMode::Percentage),
            Action::Cancel => self.hide_crosshair(),
        }
    }

    fn toggle_mode(&mut self, mode: PriceScaleMode) {
        let next = if self.price.mode() == mode {
            PriceScaleMode::Normal
        } else {
            mode
        };
        self.set_price_scale_mode(next);
    }

    /// Shows the crosshair for a pointer at (x, y); hidden outside the pane.
    pub fn set_crosshair(&mut self, x: f64, y: f64) {
        self.pointer = Some((x, y));
        self.update_crosshair();
        self.dirty = true;
    }

    /// Hides the crosshair.
    pub fn hide_crosshair(&mut self) {
        self.pointer = None;
        self.input.touch_crosshair = false;
        self.update_crosshair();
        self.dirty = true;
    }

    // ----- internals --------------------------------------------------------------------

    fn apply_layout(&mut self, price_axis_w: f64) {
        self.layout = Layout::compute(self.width, self.height, price_axis_w);
        self.time.set_width(self.layout.pane.w);
        self.price.set_height(self.layout.pane.h);
    }

    /// Recomputes everything derived from the view: auto-scale, axis width, crosshair.
    pub(crate) fn relayout(&mut self) {
        for _ in 0..2 {
            self.autoscale();
            let w = self.required_axis_width();
            if (w - self.layout.price_axis.w).abs() < 0.5 {
                break;
            }
            self.apply_layout(w);
        }
        self.update_crosshair();
        self.dirty = true;
    }

    fn autoscale(&mut self) {
        let Some((from, to)) = self.time.visible_range() else {
            self.volume_max = 0.0;
            return;
        };
        let visible = &self.bars[from..=to];
        self.price.set_base_value(visible[0].close);
        let (mut lo, mut hi, mut vol) = (f64::INFINITY, f64::NEG_INFINITY, 0.0f64);
        for b in visible {
            if b.low.is_finite() {
                lo = lo.min(b.low);
            }
            if b.high.is_finite() {
                hi = hi.max(b.high);
            }
            if b.volume.is_finite() {
                vol = vol.max(b.volume);
            }
        }
        self.volume_max = vol;
        if self.price.auto_scale() && lo.is_finite() && hi.is_finite() {
            self.price.fit_prices(lo, hi);
        }
    }

    fn required_axis_width(&self) -> f64 {
        let mut labels: Vec<String> = self.price_ticks().into_iter().map(|t| t.label).collect();
        if let Some(lp) = self.last_price() {
            labels.push(lp.label);
        }
        if let Some((_, y)) = self.pointer {
            labels.push(self.format_axis_price(self.price.y_to_price(y)));
        }
        price_axis_width(labels.iter().map(String::as_str))
    }

    pub(crate) fn update_crosshair(&mut self) {
        self.crosshair = self.pointer.and_then(|(x, y)| {
            if !self.layout.pane.contains(x, y) {
                return None;
            }
            let bar_index = self.time.x_to_bar(x);
            let price = self.price.y_to_price(y);
            let time = index_to_time(&self.bars, bar_index);
            Some(Crosshair {
                x: self.time.index_to_x(bar_index as f64),
                y,
                bar_index,
                price,
                time,
                price_label: self.format_axis_price(price),
                time_label: time
                    .map(|t| format_crosshair_time(t, self.is_intraday()))
                    .unwrap_or_default(),
            })
        });
    }
}

fn sanitize_scale(s: f64) -> f64 {
    if s.is_finite() && s > 0.0 { s } else { 1.0 }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::time_scale::DEFAULT_RIGHT_OFFSET;

    pub(crate) const HOUR: i64 = 3_600_000;
    pub(crate) const T0: i64 = 1_765_152_000_000; // 2025-12-08T00:00Z

    /// `n` hourly bars oscillating around 100.
    pub(crate) fn sample_bars(n: usize) -> Vec<Bar> {
        (0..n)
            .map(|i| {
                let base = 100.0 + (i as f64 * 0.3).sin() * 10.0;
                Bar {
                    time: T0 + i as i64 * HOUR,
                    open: base,
                    high: base + 2.0,
                    low: base - 2.0,
                    close: base + if i % 2 == 0 { 1.0 } else { -1.0 },
                    volume: 1000.0 + i as f64,
                }
            })
            .collect()
    }

    pub(crate) fn chart(n: usize) -> Chart {
        let mut c = Chart::new(800.0, 600.0, 1.0);
        c.set_bars(sample_bars(n));
        c
    }

    /// A hidden canvas (`display: none`, a collapsed panel) reports 0 x 0; nothing may panic.
    #[test]
    fn degenerate_sizes_do_not_panic() {
        for (w, h) in [
            (0.0, 0.0),
            (0.0, 600.0),
            (800.0, 0.0),
            (1.0, 1.0),
            (30.0, 20.0),
        ] {
            let mut c = Chart::new(w, h, 2.0);
            c.set_bars(sample_bars(50));
            c.reset_view();
            let _ = c.scene();
            c.pointer_move(crate::input::PointerEvent {
                id: 1,
                kind: crate::input::PointerKind::Mouse,
                button: crate::input::PointerButton::Primary,
                x: 5.0,
                y: 5.0,
                time_ms: 0.0,
            });
            c.wheel(5.0, 5.0, 0.0, -120.0, Default::default());
            let _ = c.scene();
            c.resize(800.0, 600.0, 2.0);
            let _ = c.scene();
            c.resize(0.0, 0.0, 2.0);
            let _ = c.scene();
        }
    }

    #[test]
    fn set_bars_sorts_and_dedups() {
        let mut bars = sample_bars(5);
        bars.swap(0, 4);
        let mut dup = bars[2];
        dup.close = 1.0;
        bars.push(dup);
        let mut c = Chart::new(800.0, 600.0, 1.0);
        c.set_bars(bars);
        assert_eq!(c.bars().len(), 5);
        assert!(c.bars().windows(2).all(|w| w[0].time < w[1].time));
        assert_eq!(
            c.bars().iter().find(|b| b.time == dup.time).unwrap().close,
            1.0
        );
    }

    #[test]
    fn autoscale_fits_visible_bars() {
        let c = chart(500);
        let (from, to) = c.time_scale().visible_range().unwrap();
        let vis = &c.bars()[from..=to];
        let hi = vis.iter().map(|b| b.high).fold(f64::MIN, f64::max);
        let lo = vis.iter().map(|b| b.low).fold(f64::MAX, f64::min);
        let h = c.layout().pane.h;
        assert!((c.price_to_y(hi) - h * 0.1).abs() < 1e-6);
        assert!((c.price_to_y(lo) - h * 0.8).abs() < 1e-6);
        assert!(c.visible_volume_max() >= 1000.0);
    }

    #[test]
    fn update_last_bar_replaces_appends_and_ignores_old() {
        let mut c = chart(10);
        let mut last = *c.bars().last().unwrap();
        last.close = 123.0;
        assert!(c.update_last_bar(last));
        assert_eq!(c.bars().len(), 10);
        assert_eq!(c.last_price().unwrap().price, 123.0);
        last.time += HOUR;
        assert!(c.update_last_bar(last));
        assert_eq!(c.bars().len(), 11);
        assert_eq!(c.time_scale().bar_count(), 11);
        last.time -= 5 * HOUR;
        assert!(!c.update_last_bar(last));

        let mut empty = Chart::new(800.0, 600.0, 1.0);
        assert!(empty.update_last_bar(last));
        assert_eq!(empty.time_scale().bar_count(), 1);
    }

    #[test]
    fn conversions_roundtrip() {
        let c = chart(300);
        let t = c.bars()[250].time;
        let x = c.time_to_x(t).unwrap();
        assert_eq!(c.x_to_time(x), Some(t));
        assert_eq!(c.x_to_time(x + 2.0), Some(t));
        let y = c.price_to_y(101.5);
        assert!((c.y_to_price(y) - 101.5).abs() < 1e-9);
        // future area extrapolates
        let future = c.bars()[299].time + 3 * HOUR;
        let fx = c.time_to_x(future).unwrap();
        assert_eq!(c.x_to_time(fx), Some(future));
    }

    #[test]
    fn crosshair_snaps_to_bar_and_has_labels() {
        let mut c = chart(300);
        let bar_x = c.time_to_x(c.bars()[280].time).unwrap();
        c.set_crosshair(bar_x + 2.0, 200.0);
        let ch = c.crosshair().unwrap().clone();
        assert_eq!(ch.bar_index, 280);
        assert_eq!(ch.x, bar_x);
        assert_eq!(ch.y, 200.0);
        assert!((ch.price - c.y_to_price(200.0)).abs() < 1e-9);
        assert_eq!(ch.time, Some(c.bars()[280].time));
        assert_eq!(ch.price_label, c.format_price(ch.price));
        assert!(ch.time_label.ends_with(":00"), "{}", ch.time_label);
        assert_eq!(c.status_bar().unwrap().time, c.bars()[280].time);
        // outside the pane: hidden
        c.set_crosshair(c.layout().price_axis.x + 5.0, 200.0);
        assert!(c.crosshair().is_none());
        assert_eq!(c.status_bar().unwrap().time, c.bars()[299].time);
    }

    #[test]
    fn crosshair_follows_view_changes() {
        let mut c = chart(300);
        c.set_crosshair(400.0, 300.0);
        let before = c.crosshair().unwrap().bar_index;
        c.pan(60.0, 0.0);
        assert_eq!(c.crosshair().unwrap().bar_index, before - 10);
    }

    #[test]
    fn last_price_label_uses_candle_direction() {
        let c = chart(11); // last index 10: close = open + 1
        let lp = c.last_price().unwrap();
        assert!(lp.up);
        assert_eq!(lp.label, c.format_price(lp.price));
        assert!((lp.y - c.price_to_y(lp.price)).abs() < 1e-9);
        let c = chart(12);
        assert!(!c.last_price().unwrap().up);
    }

    #[test]
    fn price_precision_and_percent_labels() {
        let mut c = chart(50);
        c.set_price_precision(Some(1));
        assert_eq!(c.format_price(101.26), "101.3");
        assert!(
            c.price_ticks()
                .iter()
                .all(|t| t.label.split('.').nth(1).is_none_or(|d| d.len() <= 1))
        );
        c.set_price_scale_mode(PriceScaleMode::Percentage);
        let base = c.price_scale().base_value();
        assert_eq!(c.format_axis_price(base * 1.05), "5.00%");
    }

    #[test]
    fn keyboard_actions() {
        let mut c = chart(500);
        c.apply(Action::ZoomIn);
        assert!(c.time_scale().bar_spacing() > 6.0);
        c.apply(Action::ScrollLeft);
        assert!(c.time_scale().right_offset() < DEFAULT_RIGHT_OFFSET);
        c.apply(Action::ToggleLog);
        assert_eq!(c.price_scale().mode(), PriceScaleMode::Logarithmic);
        c.apply(Action::TogglePercent);
        assert_eq!(c.price_scale().mode(), PriceScaleMode::Percentage);
        c.apply(Action::TogglePercent);
        assert_eq!(c.price_scale().mode(), PriceScaleMode::Normal);
        c.apply(Action::ToggleInvert);
        assert!(c.price_scale().inverted());
        c.scale_price(2.0);
        assert!(!c.price_scale().auto_scale());
        c.apply(Action::ResetView);
        assert!(c.price_scale().auto_scale());
        assert_eq!(c.time_scale().bar_spacing(), 6.0);
        assert_eq!(c.time_scale().right_offset(), DEFAULT_RIGHT_OFFSET);
    }

    #[test]
    fn dirty_tracking() {
        let mut c = chart(10);
        assert!(c.is_dirty());
        c.mark_clean();
        assert!(!c.is_dirty());
        c.set_theme(ThemeKind::Light);
        assert!(c.is_dirty());
        assert_eq!(c.theme().kind, ThemeKind::Light);
    }

    #[test]
    fn axis_width_grows_for_long_prices() {
        let mut c = Chart::new(800.0, 600.0, 1.0);
        let narrow = c.layout().price_axis.w;
        let mut bars = sample_bars(100);
        for b in &mut bars {
            b.open *= 10_000.0;
            b.high *= 10_000.0;
            b.low *= 10_000.0;
            b.close *= 10_000.0;
        }
        c.set_bars(bars);
        assert!(c.layout().price_axis.w > narrow);
        assert_eq!(c.layout().pane.w + c.layout().price_axis.w, 800.0);
        assert_eq!(c.time_scale().width(), c.layout().pane.w);
    }

    #[test]
    fn resize_updates_layout_and_scales() {
        let mut c = chart(100);
        c.resize(1000.0, 400.0, 2.0);
        assert_eq!(c.scale_factor(), 2.0);
        assert_eq!(c.layout().size.w, 1000.0);
        assert_eq!(c.time_scale().width(), c.layout().pane.w);
        assert_eq!(c.price_scale().height(), c.layout().pane.h);
    }
}
