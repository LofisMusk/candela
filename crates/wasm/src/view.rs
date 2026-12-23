//! View bindings for the web app: history windows (go to a date), carrying the view over
//! to another timeframe, timeframe previews from local bars, and the status lines of the
//! volume overlay and the indicators. The parts without a browser are unit-tested
//! natively. The TypeScript contract is in `crates/AGENTS.md` (section "TypeScript
//! contract: view and status lines").

use candela_chart::{Chart, Rect};
use candela_model::{Bar, Instrument, InstrumentKind, Timeframe, preview_timeframe};
use serde_json::{Value, json};

fn rect_json(r: Rect) -> Value {
    json!({ "x": r.x, "y": r.y, "w": r.w, "h": r.h })
}

/// `StatusRow[]`: the volume overlay (if on the chart), every compared symbol and every
/// indicator, with the area of its status line in CSS px.
pub fn status_rows(chart: &Chart) -> Value {
    let rect = rect_json;
    let volume = chart
        .volume_legend()
        .map(|v| json!({ "kind": "volume", "rect": rect(v.rect), "visible": v.visible }));
    let compared = chart.compared_legend().into_iter().map(
        |e| json!({ "kind": "compare", "id": e.id.0, "rect": rect(e.rect), "visible": e.visible }),
    );
    let indicators = chart.legend().into_iter().map(|e| {
        json!({ "kind": "indicator", "id": e.indicator.0, "rect": rect(e.rect),
                "visible": e.visible })
    });
    Value::Array(
        volume
            .into_iter()
            .chain(compared)
            .chain(indicators)
            .collect(),
    )
}

/// Builds `target` bars from local `base` bars of a market with the given IANA timezone and
/// session (`"24x7"`, `"0930-1600"`). `None` if that is not possible.
pub fn preview(
    bars: &[Bar],
    base: &str,
    target: &str,
    timezone: &str,
    session: &str,
) -> Option<Vec<Bar>> {
    let base: Timeframe = base.parse().ok()?;
    let target: Timeframe = target.parse().ok()?;
    let instrument = Instrument {
        symbol: "LOCAL:X".parse().ok()?,
        name: String::new(),
        kind: InstrumentKind::Stock,
        exchange: String::new(),
        currency: String::new(),
        base_currency: None,
        tick_size: 0.01,
        timezone: timezone.parse().ok()?,
        session: session.parse().ok()?,
    };
    preview_timeframe(bars, &instrument, base, target)
}

#[cfg(target_arch = "wasm32")]
mod bindings {
    use super::*;
    use crate::web::{CandelaChart, bars_from_flat, to_js};
    use candela_chart::ViewSpan;
    use wasm_bindgen::prelude::*;

    /// Bars of `target` built from flat `base` bars the page already has, to show at once
    /// while the server answers; `undefined` if they cannot be built from them.
    #[wasm_bindgen(js_name = previewTimeframe)]
    pub fn preview_timeframe_js(
        data: &[f64],
        base: &str,
        target: &str,
        timezone: &str,
        session: &str,
    ) -> Result<Option<Vec<f64>>, JsError> {
        let bars = bars_from_flat(data)?;
        Ok(preview(&bars, base, target, timezone, session).map(|out| {
            out.iter()
                .flat_map(|b| [b.time as f64, b.open, b.high, b.low, b.close, b.volume])
                .collect()
        }))
    }

    #[wasm_bindgen]
    impl CandelaChart {
        /// After `setBars` with a window of history that ends before the present: the chart
        /// asks for newer bars and ignores live updates until `appendBars` reaches them.
        #[wasm_bindgen(js_name = setNewerAvailable)]
        pub fn set_newer_available(&mut self, newer: bool) {
            self.chart.set_newer_available(newer);
        }

        /// Time (UTC ms) of the last bar when newer bars are needed, once per request.
        #[wasm_bindgen(js_name = wantsHistoryAfter)]
        pub fn wants_history_after(&mut self) -> Option<f64> {
            self.chart.take_newer_request().map(|t| t as f64)
        }

        /// Adds newer bars (flat, oldest first) without moving the view. `reachedLatest`
        /// ends the window. Returns how many were added.
        #[wasm_bindgen(js_name = appendBars)]
        pub fn append_bars(&mut self, data: &[f64], reached_latest: bool) -> Result<u32, JsError> {
            Ok(self
                .chart
                .append_bars(bars_from_flat(data)?, reached_latest) as u32)
        }

        /// The request for newer bars failed; the chart asks again when still needed.
        #[wasm_bindgen(js_name = newerRequestFailed)]
        pub fn newer_request_failed(&mut self) {
            self.chart.newer_request_failed();
        }

        /// Whether the user asked for the latest bar while it is not loaded (take
        /// semantics): load the latest bars.
        #[wasm_bindgen(js_name = takeLatestRequest)]
        pub fn take_latest_request(&mut self) -> bool {
            self.chart.take_latest_request()
        }

        /// `{ time, live }`: the last instant of the bar at the right edge and whether the
        /// view follows the latest bar; `undefined` without bars.
        #[wasm_bindgen(js_name = viewEnd)]
        pub fn view_end(&self) -> JsValue {
            match self.chart.view_end() {
                Some(v) => to_js(&json!({ "time": v.time, "live": v.live })),
                None => JsValue::UNDEFINED,
            }
        }

        /// Puts the bar open at `time` at the right edge, keeping the bar spacing.
        #[wasm_bindgen(js_name = scrollToViewEnd)]
        pub fn scroll_to_view_end(&mut self, time: f64) {
            self.chart.scroll_to_view_end(time as i64);
        }

        /// Puts the bar open at `time` in the middle, keeping the bar spacing.
        #[wasm_bindgen(js_name = centerOnTime)]
        pub fn center_on_time(&mut self, time: f64) {
            self.chart.center_on_time(time as i64);
        }

        /// `ViewSpan`: the part of time on the chart, for charts that follow it; `undefined`
        /// without bars.
        #[wasm_bindgen(js_name = viewSpan)]
        pub fn view_span(&self) -> JsValue {
            match self.chart.view_span() {
                Some(v) => to_js(&json!({
                    "from": v.from, "to": v.to, "bars": v.bars, "space": v.space, "live": v.live,
                })),
                None => JsValue::UNDEFINED,
            }
        }

        /// Goes to the `ViewSpan` of another chart: the same stretch of time with
        /// `same_interval`, else the same time at the right edge.
        #[wasm_bindgen(js_name = followView)]
        pub fn follow_view(
            &mut self,
            from: f64,
            to: f64,
            bars: f64,
            space: f64,
            live: bool,
            same_interval: bool,
        ) {
            let span = ViewSpan {
                from: from as i64,
                to: to as i64,
                bars,
                space,
                live,
            };
            self.chart.follow_view(span, same_interval);
        }

        /// Whether the user moved the view along the time axis (take semantics).
        #[wasm_bindgen(js_name = takeViewMove)]
        pub fn take_view_move(&mut self) -> bool {
            self.chart.take_view_move()
        }

        /// `{ x, y, w, h }`: area of the title in the status line (CSS px); `undefined`
        /// without a title.
        #[wasm_bindgen(js_name = titleRect)]
        pub fn title_rect(&self) -> JsValue {
            match self.chart.title_rect() {
                Some(r) => to_js(&super::rect_json(r)),
                None => JsValue::UNDEFINED,
            }
        }

        /// Whether a press at (x, y) is for the title (ask before `pointerDown`).
        #[wasm_bindgen(js_name = titleAt)]
        pub fn title_at(&self, x: f64, y: f64) -> bool {
            self.chart.title_at(x, y)
        }

        /// Puts the volume overlay on the chart (shown or hidden) or removes it.
        #[wasm_bindgen(js_name = setVolume)]
        pub fn set_volume(&mut self, listed: bool, visible: bool) {
            self.chart.set_volume_listed(listed);
            self.chart.set_volume_visible(visible);
        }

        /// `StatusRow[]`: status lines with their areas (CSS px).
        #[wasm_bindgen(js_name = statusRows)]
        pub fn status_rows(&self) -> JsValue {
            to_js(&super::status_rows(&self.chart))
        }

        /// Price at `y` (CSS px) in the price pane.
        #[wasm_bindgen(js_name = priceAt)]
        pub fn price_at(&self, y: f64) -> f64 {
            self.chart.y_to_price(y)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minutes(n: i64) -> Vec<Bar> {
        (0..n)
            .map(|i| Bar {
                time: i * 60_000,
                open: i as f64,
                high: i as f64 + 2.0,
                low: i as f64 - 2.0,
                close: i as f64 + 1.0,
                volume: 1.0,
            })
            .collect()
    }

    #[test]
    fn previews_a_larger_timeframe() {
        let bars = minutes(17);
        let out = preview(&bars, "1", "5", "UTC", "24x7").unwrap();
        assert_eq!(out.len(), 3, "the first, possibly partial, bar is dropped");
        let b = out[0];
        assert_eq!(
            (b.time, b.open, b.high, b.low, b.close, b.volume),
            (300_000, 5.0, 11.0, 3.0, 10.0, 5.0)
        );
        assert_eq!(out[2].volume, 2.0, "the last bar is still forming");
        assert_eq!(preview(&bars, "5", "1", "UTC", "24x7"), None);
        assert_eq!(preview(&bars, "1", "1", "UTC", "24x7"), None);
        assert_eq!(preview(&bars, "1", "5", "Nowhere/X", "24x7"), None);
    }

    #[test]
    fn rows_list_volume_then_compared_then_indicators() {
        let mut c = Chart::new(800.0, 500.0, 1.0);
        c.set_bars(minutes(50));
        let src = "//@version=6\nindicator(\"A\", overlay = true)\nplot(close)\n";
        c.add_indicator(src, Default::default()).unwrap();
        let rows = status_rows(&c);
        assert_eq!(rows[0]["kind"], "volume");
        assert_eq!(rows[1]["kind"], "indicator");
        assert!(rows[1]["rect"]["y"].as_f64() > rows[0]["rect"]["y"].as_f64());
        let style = crate::compare::parse_style(r##"{"title":"B","color":"#FF9800"}"##);
        let id = c.add_compared(style.unwrap(), None);
        let rows = status_rows(&c);
        assert_eq!(rows[1]["kind"], "compare");
        assert_eq!(rows[1]["id"], id.0);
        assert!(rows[2]["rect"]["y"].as_f64() > rows[1]["rect"]["y"].as_f64());
        c.remove_compared(id);
        c.set_volume_listed(false);
        assert_eq!(status_rows(&c)[0]["kind"], "indicator");
    }
}
