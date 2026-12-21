//! Vertical axis: price <-> pixel conversion, auto-scale, modes and tick marks.
//!
//! The scale keeps its visible range in *internal* coordinates, which depend on the mode:
//! the price itself (normal), `ln(price)` (logarithmic) or the percent change from a base
//! value (percentage). Linear interpolation happens in internal coordinates, so all modes
//! share the same pixel math.

use crate::ticks::{decimals_for_step, format_fixed, nice_step};

/// How prices map to the vertical axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PriceScaleMode {
    /// Linear prices.
    #[default]
    Normal,
    /// Logarithmic prices (equal distances are equal ratios).
    Logarithmic,
    /// Percent change relative to the first visible bar's close.
    Percentage,
}

/// Default empty margin above the highest visible price, as a fraction of the pane height.
pub const DEFAULT_MARGIN_TOP: f64 = 0.1;
/// Default empty margin below the lowest visible price. Larger than the top margin so the
/// candles mostly clear the volume overlay in the bottom 20% of the pane.
pub const DEFAULT_MARGIN_BOTTOM: f64 = 0.2;

/// Smallest positive price used by the logarithmic mode.
const LOG_MIN_PRICE: f64 = 1e-12;

/// One labelled tick on the price axis.
#[derive(Debug, Clone, PartialEq)]
pub struct PriceTick {
    /// Price (not internal coordinate) of the tick.
    pub price: f64,
    /// Y coordinate in logical pixels, relative to the pane.
    pub y: f64,
    /// Formatted label.
    pub label: String,
}

/// The price (vertical) scale of a pane.
#[derive(Debug, Clone, PartialEq)]
pub struct PriceScale {
    height: f64,
    mode: PriceScaleMode,
    inverted: bool,
    auto_scale: bool,
    margin_top: f64,
    margin_bottom: f64,
    min: f64,
    max: f64,
    base_value: f64,
}

impl PriceScale {
    /// A scale for a pane `height` logical pixels tall, auto-scaling, normal mode.
    pub fn new(height: f64) -> Self {
        Self {
            height: height.max(0.0),
            mode: PriceScaleMode::Normal,
            inverted: false,
            auto_scale: true,
            margin_top: DEFAULT_MARGIN_TOP,
            margin_bottom: DEFAULT_MARGIN_BOTTOM,
            min: 0.0,
            max: 1.0,
            base_value: 1.0,
        }
    }

    /// Pane height in logical pixels.
    pub fn height(&self) -> f64 {
        self.height
    }

    /// Sets the pane height.
    pub fn set_height(&mut self, height: f64) {
        self.height = height.max(0.0);
    }

    /// Current mode.
    pub fn mode(&self) -> PriceScaleMode {
        self.mode
    }

    /// Whether the axis is upside down (higher prices lower on screen).
    pub fn inverted(&self) -> bool {
        self.inverted
    }

    /// Whether the range follows the visible bars.
    pub fn auto_scale(&self) -> bool {
        self.auto_scale
    }

    /// Top and bottom margins as fractions of the height.
    pub fn margins(&self) -> (f64, f64) {
        (self.margin_top, self.margin_bottom)
    }

    /// Visible range in prices `(low, high)` at the margins' inner edges.
    pub fn price_range(&self) -> (f64, f64) {
        (self.from_internal(self.min), self.from_internal(self.max))
    }

    /// Reference price of the percentage mode.
    pub fn base_value(&self) -> f64 {
        self.base_value
    }

    /// Switches the mode, keeping the visible prices when auto-scale is off. A manual range
    /// that reaches zero or below cannot be shown logarithmically: switching to the
    /// logarithmic mode then turns auto-scale back on (the chart refits on its next layout).
    pub fn set_mode(&mut self, mode: PriceScaleMode) {
        let (lo, hi) = self.price_range();
        self.mode = mode;
        if mode == PriceScaleMode::Logarithmic && !(lo > 0.0 && hi > 0.0) {
            self.auto_scale = true;
        }
        self.set_internal_range(self.to_internal(lo), self.to_internal(hi));
    }

    /// Flips the axis upside down or back.
    pub fn set_inverted(&mut self, inverted: bool) {
        self.inverted = inverted;
    }

    /// Turns auto-scale on or off.
    pub fn set_auto_scale(&mut self, auto: bool) {
        self.auto_scale = auto;
    }

    /// Sets the margins (fractions of the height, each clamped to `0..=0.45`).
    pub fn set_margins(&mut self, top: f64, bottom: f64) {
        self.margin_top = top.clamp(0.0, 0.45);
        self.margin_bottom = bottom.clamp(0.0, 0.45);
    }

    /// Sets the reference price for the percentage mode (ignored unless positive).
    pub fn set_base_value(&mut self, base: f64) {
        if base.is_finite() && base > 0.0 {
            self.base_value = base;
        }
    }

    /// Price -> internal coordinate.
    pub fn to_internal(&self, price: f64) -> f64 {
        match self.mode {
            PriceScaleMode::Normal => price,
            PriceScaleMode::Logarithmic => price.max(LOG_MIN_PRICE).ln(),
            PriceScaleMode::Percentage => (price / self.base_value - 1.0) * 100.0,
        }
    }

    /// Internal coordinate -> price.
    pub fn from_internal(&self, v: f64) -> f64 {
        match self.mode {
            PriceScaleMode::Normal => v,
            PriceScaleMode::Logarithmic => v.exp(),
            PriceScaleMode::Percentage => (v / 100.0 + 1.0) * self.base_value,
        }
    }

    /// Fits the range to `low..=high` (prices). Called by the chart while auto-scale is on.
    pub fn fit_prices(&mut self, low: f64, high: f64) {
        if !(low.is_finite() && high.is_finite()) {
            return;
        }
        let (lo, hi) = (
            self.to_internal(low.min(high)),
            self.to_internal(low.max(high)),
        );
        self.set_internal_range(lo, hi);
    }

    fn set_internal_range(&mut self, lo: f64, hi: f64) {
        if !(lo.is_finite() && hi.is_finite()) {
            return;
        }
        let (mut lo, mut hi) = (lo.min(hi), lo.max(hi));
        if hi - lo < 1e-12 * lo.abs().max(1.0) {
            let pad = if lo == 0.0 { 1.0 } else { lo.abs() * 0.01 };
            lo -= pad;
            hi += pad;
        }
        self.min = lo;
        self.max = hi;
    }

    fn usable(&self) -> (f64, f64) {
        let top = self.height * self.margin_top;
        let bottom = self.height * (1.0 - self.margin_bottom);
        if bottom - top < 1.0 {
            (0.0, self.height.max(1.0))
        } else {
            (top, bottom)
        }
    }

    /// Internal coordinate -> y (logical px, relative to the pane).
    pub fn internal_to_y(&self, v: f64) -> f64 {
        let (top, bottom) = self.usable();
        let y = bottom - (v - self.min) / (self.max - self.min) * (bottom - top);
        if self.inverted { self.height - y } else { y }
    }

    /// Y -> internal coordinate.
    pub fn y_to_internal(&self, y: f64) -> f64 {
        let (top, bottom) = self.usable();
        let y = if self.inverted { self.height - y } else { y };
        self.min + (bottom - y) / (bottom - top) * (self.max - self.min)
    }

    /// Price -> y (logical px, relative to the pane).
    pub fn price_to_y(&self, price: f64) -> f64 {
        self.internal_to_y(self.to_internal(price))
    }

    /// Y -> price.
    pub fn y_to_price(&self, y: f64) -> f64 {
        self.from_internal(self.y_to_internal(y))
    }

    /// Stretches (`factor > 1`) or compresses the range around its centre and turns
    /// auto-scale off. Used when dragging the price axis.
    pub fn scale_range(&mut self, factor: f64) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let centre = (self.min + self.max) / 2.0;
        let half = (self.max - self.min) / 2.0 * factor;
        self.auto_scale = false;
        self.set_internal_range(centre - half, centre + half);
    }

    /// Moves the content `dy` pixels down and turns auto-scale off (a zero move changes
    /// nothing, so horizontal-only pans keep auto-scale).
    pub fn pan(&mut self, dy: f64) {
        if dy == 0.0 || !dy.is_finite() {
            return;
        }
        self.auto_scale = false;
        let (top, bottom) = self.usable();
        let mut delta = dy / (bottom - top) * (self.max - self.min);
        if self.inverted {
            delta = -delta;
        }
        self.min += delta;
        self.max += delta;
    }

    /// Labelled ticks covering the whole pane height, at least `min_spacing` px apart.
    pub fn ticks(&self, min_spacing: f64) -> Vec<PriceTick> {
        if self.height <= 0.0 || min_spacing <= 0.0 {
            return Vec::new();
        }
        let a = self.y_to_internal(0.0);
        let b = self.y_to_internal(self.height);
        let (lo, hi) = (a.min(b), a.max(b));
        let px_per_unit = self.height / (hi - lo);
        match self.mode {
            PriceScaleMode::Logarithmic => self.log_ticks(lo, hi, min_spacing),
            mode => {
                let step = nice_step(min_spacing / px_per_unit);
                if !step.is_finite() || step <= 0.0 {
                    return Vec::new();
                }
                let decimals = decimals_for_step(step);
                let mut out = Vec::new();
                let mut k = (lo / step).ceil();
                while k * step <= hi && out.len() < 200 {
                    let v = k * step;
                    let mut label = format_fixed(v, decimals);
                    if mode == PriceScaleMode::Percentage {
                        label.push('%');
                    }
                    out.push(PriceTick {
                        price: self.from_internal(v),
                        y: self.internal_to_y(v),
                        label,
                    });
                    k += 1.0;
                }
                out
            }
        }
    }

    fn log_ticks(&self, lo: f64, hi: f64, min_spacing: f64) -> Vec<PriceTick> {
        let count = (self.height / min_spacing).floor().max(1.0);
        let step = (hi - lo) / count;
        let mut out: Vec<PriceTick> = Vec::new();
        let mut k = (lo / step).ceil();
        while k * step <= hi && out.len() < 200 {
            let price = round_significant((k * step).exp(), 2);
            let y = self.price_to_y(price);
            let far_enough = out
                .last()
                .is_none_or(|t| (t.y - y).abs() >= min_spacing * 0.5 && t.price != price);
            if far_enough && (0.0..=self.height).contains(&y) {
                let decimals = decimals_for_step(price / 10.0);
                out.push(PriceTick {
                    price,
                    y,
                    label: format_fixed(price, decimals),
                });
            }
            k += 1.0;
        }
        out
    }
}

/// Rounds `v` to `digits` significant digits.
fn round_significant(v: f64, digits: i32) -> f64 {
    if v == 0.0 || !v.is_finite() {
        return v;
    }
    let mag = 10f64.powi(digits - 1 - v.abs().log10().floor() as i32);
    (v * mag).round() / mag
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9 * a.abs().max(b.abs()).max(1.0)
    }

    fn scale() -> PriceScale {
        let mut s = PriceScale::new(500.0);
        s.set_margins(0.1, 0.1);
        s.fit_prices(100.0, 200.0);
        s
    }

    #[test]
    fn autoscale_respects_margins() {
        let s = scale();
        assert!(close(s.price_to_y(200.0), 50.0));
        assert!(close(s.price_to_y(100.0), 450.0));
        assert!(close(s.price_to_y(150.0), 250.0));
        assert!(close(s.y_to_price(250.0), 150.0));
        assert!(close(s.y_to_price(0.0), 212.5));
    }

    #[test]
    fn default_margins_leave_room_for_volume() {
        let mut s = PriceScale::new(1000.0);
        s.fit_prices(10.0, 20.0);
        assert!(close(s.price_to_y(20.0), 100.0));
        assert!(close(s.price_to_y(10.0), 800.0));
    }

    #[test]
    fn flat_range_is_padded() {
        let mut s = PriceScale::new(100.0);
        s.fit_prices(50.0, 50.0);
        let (lo, hi) = s.price_range();
        assert!(lo < 50.0 && hi > 50.0);
        assert!(close(
            s.price_to_y(50.0),
            s.price_to_y(lo) / 2.0 + s.price_to_y(hi) / 2.0
        ));
        s.fit_prices(0.0, 0.0);
        assert_eq!(s.price_range(), (-1.0, 1.0));
    }

    #[test]
    fn invert_flips_axis() {
        let mut s = scale();
        s.set_inverted(true);
        assert!(close(s.price_to_y(200.0), 450.0));
        assert!(close(s.price_to_y(100.0), 50.0));
        assert!(close(s.y_to_price(450.0), 200.0));
    }

    #[test]
    fn logarithmic_mode() {
        let mut s = PriceScale::new(500.0);
        s.set_margins(0.1, 0.1);
        s.set_mode(PriceScaleMode::Logarithmic);
        s.fit_prices(10.0, 1000.0);
        // 100 is the geometric middle of 10 and 1000.
        assert!(close(s.price_to_y(100.0), 250.0));
        assert!(close(s.y_to_price(250.0), 100.0));
        assert!(s.price_to_y(0.0).is_finite());
    }

    #[test]
    fn percentage_mode() {
        let mut s = PriceScale::new(500.0);
        s.set_margins(0.1, 0.1);
        s.set_mode(PriceScaleMode::Percentage);
        s.set_base_value(100.0);
        s.fit_prices(90.0, 110.0);
        assert!(close(s.to_internal(110.0), 10.0));
        assert!(close(s.price_to_y(100.0), 250.0));
        let ticks = s.ticks(40.0);
        assert!(ticks.iter().any(|t| t.label == "0%"));
        assert!(ticks.iter().all(|t| t.label.ends_with('%')));
    }

    #[test]
    fn mode_switch_keeps_manual_range() {
        let mut s = scale();
        s.set_auto_scale(false);
        s.set_mode(PriceScaleMode::Logarithmic);
        let (lo, hi) = s.price_range();
        assert!(close(lo, 100.0) && close(hi, 200.0));
        s.set_mode(PriceScaleMode::Normal);
        assert!(close(s.price_to_y(100.0), 450.0));
    }

    #[test]
    fn pan_turns_auto_scale_off() {
        let mut s = scale();
        s.pan(0.0); // no vertical move: auto-scale stays
        assert!(s.auto_scale());
        s.pan(100.0);
        assert!(!s.auto_scale());
        assert!(close(s.price_to_y(150.0), 350.0));
    }

    #[test]
    fn log_switch_with_non_positive_range_falls_back_to_auto() {
        let mut s = scale();
        s.pan(-1000.0); // content far up: the range is now -150..-50
        assert!(s.price_range().1 < 0.0);
        s.set_mode(PriceScaleMode::Logarithmic);
        assert!(s.auto_scale());
        s.fit_prices(100.0, 200.0);
        assert!(close(s.price_to_y(200.0), 50.0));
    }

    #[test]
    fn mode_round_trips_keep_manual_range() {
        let mut s = scale();
        s.set_base_value(120.0);
        s.scale_range(1.5);
        let range = s.price_range();
        for mode in [
            PriceScaleMode::Percentage,
            PriceScaleMode::Logarithmic,
            PriceScaleMode::Normal,
        ] {
            s.set_mode(mode);
            assert!(!s.auto_scale());
            let (lo, hi) = s.price_range();
            assert!(close(lo, range.0) && close(hi, range.1), "{mode:?}");
        }
    }

    #[test]
    fn scale_and_pan() {
        let mut s = scale();
        s.scale_range(2.0);
        assert!(!s.auto_scale());
        let (lo, hi) = s.price_range();
        assert!(close(lo, 50.0) && close(hi, 250.0));
        s.pan(100.0); // content moves down by 100 px
        assert!(close(s.price_to_y(150.0), 350.0));
        s.set_inverted(true);
        let y = s.price_to_y(150.0);
        s.pan(10.0);
        assert!(close(s.price_to_y(150.0), y + 10.0));
    }

    #[test]
    fn normal_ticks_are_nice() {
        let s = scale();
        let ticks = s.ticks(50.0);
        // visible 87.5..212.5 over 500 px: 50 px = 12.5 -> step 20
        let labels: Vec<_> = ticks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["100", "120", "140", "160", "180", "200"]);
        for t in &ticks {
            assert!(close(t.y, s.price_to_y(t.price)));
        }
    }

    #[test]
    fn small_price_ticks_have_decimals() {
        let mut s = PriceScale::new(400.0);
        s.fit_prices(0.0012, 0.0018);
        let ticks = s.ticks(40.0);
        assert!(ticks.len() >= 4);
        assert!(ticks.iter().all(|t| t.label.starts_with("0.00")));
    }

    #[test]
    fn log_ticks_are_ordered_and_in_view() {
        let mut s = PriceScale::new(600.0);
        s.set_mode(PriceScaleMode::Logarithmic);
        s.fit_prices(1.0, 10_000.0);
        let ticks = s.ticks(40.0);
        assert!(ticks.len() >= 5);
        for w in ticks.windows(2) {
            assert!(w[0].price < w[1].price);
            assert!(w[0].y > w[1].y);
        }
    }
}
