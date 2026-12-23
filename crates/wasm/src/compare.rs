//! Compared symbols for the web app ("compare or add symbol"). The JSON conversions are
//! target-independent and unit-tested natively. The TypeScript contract is in
//! `crates/AGENTS.md` (section "TypeScript contract: compared symbols").

use candela_chart::{Color, CompareScale, CompareStyle, SymInfo};
use serde_json::Value;

use crate::api::script_context;

/// Reads `CompareStyleJson`: `{ title, color, scale?, visible?, precision? }`.
pub fn parse_style(json: &str) -> Result<CompareStyle, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("compared symbol: {e}"))?;
    let text = |k: &str| v.get(k).and_then(Value::as_str);
    let color = text("color").unwrap_or_default();
    Ok(CompareStyle {
        title: text("title").unwrap_or_default().to_owned(),
        color: Color::parse(color)
            .ok_or_else(|| format!("compared symbol: bad color {color:?}"))?,
        scale: match text("scale") {
            None | Some("percent") => CompareScale::Percent,
            Some("price") => CompareScale::Price,
            Some("pane") => CompareScale::Pane,
            Some(other) => return Err(format!("compared symbol: unknown scale {other:?}")),
        },
        visible: v.get("visible").and_then(Value::as_bool).unwrap_or(true),
        precision: v
            .get("precision")
            .and_then(Value::as_u64)
            .map(|n| n.min(12) as usize),
    })
}

/// Reads the symbol's session and time zone (the JSON of `setScriptContext`). `None` when
/// it does not name a time zone: the chart then assumes nothing about it.
pub fn parse_info(json: &str) -> Result<Option<SymInfo>, String> {
    if json.trim().is_empty() {
        return Ok(None);
    }
    let v: Value = serde_json::from_str(json).map_err(|e| format!("script context: {e}"))?;
    let (info, _) = script_context(json)?;
    Ok(v.get("timezone")
        .is_some_and(Value::is_string)
        .then_some(info))
}

#[cfg(target_arch = "wasm32")]
mod bindings {
    use super::*;
    use crate::web::{CandelaChart, bars_from_flat};
    use candela_chart::{Bar, CompareId};
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    impl CandelaChart {
        /// Adds a compared symbol (`CompareStyleJson`; `contextJson` as for
        /// `setScriptContext`, `""` while it is not known). Returns its id.
        #[wasm_bindgen(js_name = addCompared)]
        pub fn add_compared(
            &mut self,
            style_json: &str,
            context_json: &str,
        ) -> Result<u32, JsError> {
            let style = parse_style(style_json).map_err(|e| JsError::new(&e))?;
            let info = parse_info(context_json).map_err(|e| JsError::new(&e))?;
            Ok(self.chart.add_compared(style, info).0)
        }

        /// Removes a compared symbol; `false` for an unknown id.
        #[wasm_bindgen(js_name = removeCompared)]
        pub fn remove_compared(&mut self, id: u32) -> bool {
            self.chart.remove_compared(CompareId(id))
        }

        /// Changes name, colour, scale and visibility.
        #[wasm_bindgen(js_name = setComparedStyle)]
        pub fn set_compared_style(&mut self, id: u32, json: &str) -> Result<bool, JsError> {
            let style = parse_style(json).map_err(|e| JsError::new(&e))?;
            Ok(self.chart.set_compared_style(CompareId(id), style))
        }

        /// Session and time zone, when they become known (JSON as for `setScriptContext`).
        #[wasm_bindgen(js_name = setComparedInfo)]
        pub fn set_compared_info(&mut self, id: u32, json: &str) -> Result<bool, JsError> {
            let info = parse_info(json).map_err(|e| JsError::new(&e))?;
            Ok(info.is_some_and(|i| self.chart.set_compared_info(CompareId(id), i)))
        }

        /// Adds bars of the chart's timeframe (flat, any part of the history; the new ones
        /// win where the times are the same).
        #[wasm_bindgen(js_name = mergeComparedBars)]
        pub fn merge_compared_bars(&mut self, id: u32, data: &[f64]) -> Result<bool, JsError> {
            Ok(self
                .chart
                .merge_compared_bars(CompareId(id), bars_from_flat(data)?))
        }

        /// Forgets the bars (another timeframe): the status line says "Loading…" again.
        #[wasm_bindgen(js_name = clearComparedBars)]
        pub fn clear_compared_bars(&mut self, id: u32) -> bool {
            self.chart.clear_compared_bars(CompareId(id))
        }

        /// A live bar; `false` if it is older than the last one or nothing is loaded.
        #[wasm_bindgen(js_name = updateComparedBar)]
        #[allow(clippy::too_many_arguments)]
        pub fn update_compared_bar(
            &mut self,
            id: u32,
            time: f64,
            open: f64,
            high: f64,
            low: f64,
            close: f64,
            volume: f64,
        ) -> bool {
            let bar = Bar {
                time: time as i64,
                open,
                high,
                low,
                close,
                volume,
            };
            self.chart.update_compared_bar(CompareId(id), bar)
        }

        /// The bars cannot be loaded; the status line shows why.
        #[wasm_bindgen(js_name = setComparedError)]
        pub fn set_compared_error(&mut self, id: u32, message: &str) -> bool {
            self.chart.set_compared_error(CompareId(id), message)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn styles_are_read_with_defaults() {
        let s = parse_style(r##"{"title":"ETH","color":"#FF9800"}"##).unwrap();
        assert_eq!(s.title, "ETH");
        assert_eq!(s.color, Color::hex(0xFF9800));
        assert_eq!((s.scale, s.visible), (CompareScale::Percent, true));
        assert_eq!(s.precision, None);
        let s = parse_style(
            r##"{"title":"E","color":"#FF9800","scale":"pane","visible":false,"precision":2}"##,
        )
        .unwrap();
        assert_eq!((s.scale, s.visible), (CompareScale::Pane, false));
        assert_eq!(s.precision, Some(2));
        for bad in [
            "{",
            r#"{"title":"E"}"#,
            r##"{"title":"E","color":"#FF9800","scale":"log"}"##,
        ] {
            assert!(parse_style(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_context_without_a_time_zone_is_not_known() {
        assert_eq!(parse_info("").unwrap(), None);
        assert_eq!(parse_info(r#"{"ticker":"X"}"#).unwrap(), None);
        let i = parse_info(r#"{"ticker":"X","timezone":"Asia/Tokyo","session":"0900-1500"}"#)
            .unwrap()
            .unwrap();
        assert_eq!((&*i.timezone, &*i.session), ("Asia/Tokyo", "0900-1500"));
        assert!(parse_info("[").is_err());
    }
}
