//! Price scale controls for the web app: mode (normal / log / percent), inversion and
//! auto-scale, plus the state the host's `%` / `log` / `auto` buttons follow and a
//! hit-test for context menus. The JSON conversions are target-independent and
//! unit-tested natively; on `wasm32` the `CandelaChart` methods are built on them. The
//! TypeScript contract is in `crates/AGENTS.md` (section "TypeScript contract: price
//! scale").

use candela_chart::{HitArea, PriceScaleMode, PriceScaleState};
use serde_json::{Value, json};

/// The wire name of a mode: `"normal"`, `"log"` or `"percent"`.
pub fn mode_name(mode: PriceScaleMode) -> &'static str {
    match mode {
        PriceScaleMode::Normal => "normal",
        PriceScaleMode::Logarithmic => "log",
        PriceScaleMode::Percentage => "percent",
    }
}

/// Reads a mode name (see [`mode_name`]).
pub fn parse_mode(name: &str) -> Result<PriceScaleMode, String> {
    match name {
        "normal" => Ok(PriceScaleMode::Normal),
        "log" => Ok(PriceScaleMode::Logarithmic),
        "percent" => Ok(PriceScaleMode::Percentage),
        other => Err(format!(
            "unknown price scale mode {other:?} (expected \"normal\", \"log\" or \"percent\")"
        )),
    }
}

/// `PriceScaleState`: `{ mode, inverted, autoScale, paneAutoScale }`.
pub fn state_json(s: &PriceScaleState) -> Value {
    json!({
        "mode": mode_name(s.mode),
        "inverted": s.inverted,
        "autoScale": s.auto_scale,
        "paneAutoScale": s.pane_auto_scale,
    })
}

/// `ChartHit`: `{ area: "pane" | "priceAxis" | "timeAxis" | "separator" | "none", pane? }`.
pub fn hit_json(hit: HitArea) -> Value {
    match hit {
        HitArea::Pane(pane) => json!({ "area": "pane", "pane": pane }),
        HitArea::PriceAxis(pane) => json!({ "area": "priceAxis", "pane": pane }),
        HitArea::Separator(pane) => json!({ "area": "separator", "pane": pane }),
        HitArea::TimeAxis => json!({ "area": "timeAxis" }),
        HitArea::None => json!({ "area": "none" }),
    }
}

#[cfg(target_arch = "wasm32")]
mod bindings {
    use super::*;
    use crate::web::{CandelaChart, js_err, to_js};
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    impl CandelaChart {
        /// Sets the main pane's scale mode: `"normal"`, `"log"` or `"percent"`. A manual
        /// range is kept (log falls back to auto-scale if the range reaches zero).
        #[wasm_bindgen(js_name = setPriceScaleMode)]
        pub fn set_price_scale_mode(&mut self, mode: &str) -> Result<(), JsError> {
            let mode = parse_mode(mode).map_err(js_err)?;
            self.chart.set_price_scale_mode(mode);
            Ok(())
        }

        /// The main pane's scale mode.
        #[wasm_bindgen(js_name = priceScaleMode)]
        pub fn price_scale_mode(&self) -> String {
            mode_name(self.chart.price_scale().mode()).to_owned()
        }

        /// Turns the main pane's auto-scale on or off (off keeps the current range).
        #[wasm_bindgen(js_name = setAutoScale)]
        pub fn set_auto_scale(&mut self, auto: bool) {
            self.chart.set_auto_scale(auto);
        }

        /// Whether the main pane's range follows the visible bars.
        #[wasm_bindgen(js_name = autoScale)]
        pub fn auto_scale(&self) -> bool {
            self.chart.price_scale().auto_scale()
        }

        /// Auto-scale of pane `pane` (0 = main pane); unknown panes are ignored.
        #[wasm_bindgen(js_name = setPaneAutoScale)]
        pub fn set_pane_auto_scale(&mut self, pane: u32, auto: bool) {
            self.chart.set_pane_auto_scale(pane as usize, auto);
        }

        /// Turns the main pane's scale upside down or back.
        #[wasm_bindgen(js_name = setInverted)]
        pub fn set_inverted(&mut self, inverted: bool) {
            self.chart.set_inverted(inverted);
        }

        /// Whether the main pane's scale is upside down.
        pub fn inverted(&self) -> bool {
            self.chart.price_scale().inverted()
        }

        /// `PriceScaleState` now.
        #[wasm_bindgen(js_name = priceScaleState)]
        pub fn price_scale_state(&self) -> JsValue {
            to_js(&state_json(&self.chart.price_scale_state()))
        }

        /// `PriceScaleState` if it changed since the last call (the first call always
        /// returns it), else `undefined`. Poll once per frame.
        #[wasm_bindgen(js_name = takePriceScaleChange)]
        pub fn take_price_scale_change(&mut self) -> JsValue {
            match self.chart.take_price_scale_change() {
                Some(s) => to_js(&state_json(&s)),
                None => JsValue::UNDEFINED,
            }
        }

        /// What is at (x, y) in CSS px: `ChartHit` (e.g. a price-axis context menu).
        #[wasm_bindgen(js_name = hitAt)]
        pub fn hit_at(&self, x: f64, y: f64) -> JsValue {
            to_js(&hit_json(self.chart.layout().hit(x, y)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_round_trip() {
        for m in [
            PriceScaleMode::Normal,
            PriceScaleMode::Logarithmic,
            PriceScaleMode::Percentage,
        ] {
            assert_eq!(parse_mode(mode_name(m)), Ok(m));
        }
        assert!(parse_mode("Log").unwrap_err().contains("\"Log\""));
    }

    #[test]
    fn state_is_camel_case() {
        let s = PriceScaleState {
            mode: PriceScaleMode::Percentage,
            inverted: true,
            auto_scale: false,
            pane_auto_scale: vec![false, true],
        };
        assert_eq!(
            state_json(&s),
            json!({ "mode": "percent", "inverted": true, "autoScale": false,
                    "paneAutoScale": [false, true] })
        );
    }

    #[test]
    fn hits() {
        assert_eq!(
            hit_json(HitArea::PriceAxis(1)),
            json!({ "area": "priceAxis", "pane": 1 })
        );
        assert_eq!(hit_json(HitArea::TimeAxis), json!({ "area": "timeAxis" }));
        assert_eq!(hit_json(HitArea::None), json!({ "area": "none" }));
    }

    #[test]
    fn chart_state_round_trip() {
        let mut c = candela_chart::Chart::new(800.0, 500.0, 1.0);
        let s = c.take_price_scale_change().unwrap();
        assert_eq!(state_json(&s)["mode"], "normal");
        c.set_price_scale_mode(parse_mode("log").unwrap());
        assert_eq!(
            state_json(&c.take_price_scale_change().unwrap())["mode"],
            "log"
        );
        assert!(c.take_price_scale_change().is_none());
        let axis_x = c.layout().price_axis.x + 5.0;
        assert_eq!(hit_json(c.layout().hit(axis_x, 100.0))["area"], "priceAxis");
    }
}
