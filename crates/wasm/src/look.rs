//! Chart type and appearance bindings for the web app. The JSON conversions are unit-tested
//! natively. The TypeScript contract is in `crates/AGENTS.md` (section "TypeScript
//! contract: chart type and appearance").

use candela_chart::{Appearance, ChartType, Color, ThemeKind};
use serde_json::{Value, json};

/// Reads a `ChartTypeJson`; settings outside their limits are moved inside.
pub fn parse_chart_type(json: &str) -> Result<ChartType, String> {
    serde_json::from_str::<ChartType>(json)
        .map(ChartType::sanitized)
        .map_err(|e| format!("invalid chart type: {e}"))
}

/// Reads an `AppearanceJson`; missing fields are the defaults.
pub fn parse_appearance(json: &str) -> Result<Appearance, String> {
    serde_json::from_str(json).map_err(|e| format!("invalid appearance: {e}"))
}

/// `AppearanceColors`: what every colour of `appearance` comes out as in a theme, also
/// those of parts that are switched off.
pub fn appearance_colors(appearance: &Appearance, kind: ThemeKind) -> Value {
    let shown = Appearance {
        body: true,
        wick: true,
        border: true,
        ..*appearance
    };
    let t = shown.theme(kind);
    let hex = |c: Color| {
        let [r, g, b, _] = c.to_rgba8();
        format!("#{r:02X}{g:02X}{b:02X}")
    };
    let part = |c: Option<Color>, theme: Color| hex(c.unwrap_or(theme));
    json!({
        "background": hex(t.bg_chart),
        "gridColor": hex(t.grid),
        "crosshairColor": hex(t.crosshair),
        "scaleTextColor": hex(t.scale_text),
        "bodyUp": part(t.candle_up.body, t.up),
        "bodyDown": part(t.candle_down.body, t.down),
        "wickUp": part(t.candle_up.wick, t.up),
        "wickDown": part(t.candle_down.wick, t.down),
        "borderUp": part(t.candle_up.border, t.up),
        "borderDown": part(t.candle_down.border, t.down),
    })
}

#[cfg(target_arch = "wasm32")]
mod bindings {
    use super::*;
    use crate::web::{CandelaChart, to_js};
    use wasm_bindgen::prelude::*;

    /// `AppearanceColors` of an `AppearanceJson` in the `"dark"` or `"light"` theme, for
    /// colour swatches.
    #[wasm_bindgen(js_name = appearanceColors)]
    pub fn appearance_colors_js(json: &str, theme: &str) -> Result<JsValue, JsError> {
        let kind = if theme == "light" {
            ThemeKind::Light
        } else {
            ThemeKind::Dark
        };
        let a = parse_appearance(json).map_err(|e| JsError::new(&e))?;
        Ok(to_js(&appearance_colors(&a, kind)))
    }

    #[wasm_bindgen]
    impl CandelaChart {
        /// Sets the chart type (`ChartTypeJson`), keeping the time at the right edge.
        #[wasm_bindgen(js_name = setChartType)]
        pub fn set_chart_type(&mut self, json: &str) -> Result<(), JsError> {
            let t = parse_chart_type(json).map_err(|e| JsError::new(&e))?;
            self.chart.set_chart_type(t);
            Ok(())
        }

        /// Why the chart type cannot be shown (also in the status line), else `undefined`.
        #[wasm_bindgen(js_name = chartTypeError)]
        pub fn chart_type_error(&self) -> Option<String> {
            self.chart.chart_type_error().map(str::to_owned)
        }

        /// Sets the user's changes to the look of the chart (`AppearanceJson`).
        #[wasm_bindgen(js_name = setAppearance)]
        pub fn set_appearance(&mut self, json: &str) -> Result<(), JsError> {
            let a = parse_appearance(json).map_err(|e| JsError::new(&e))?;
            self.chart.set_appearance(a);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_chart::BoxSize;

    #[test]
    fn chart_types_are_read_and_limited() {
        assert_eq!(
            parse_chart_type(r#"{"type":"kagi","reversal":{"kind":"atr","length":9999}}"#),
            Ok(ChartType::Kagi {
                reversal: BoxSize::Atr { length: 500 }
            })
        );
        assert_eq!(
            parse_chart_type(r#"{"type":"heikinAshi"}"#),
            Ok(ChartType::HeikinAshi)
        );
        assert!(
            parse_chart_type(r#"{"type":"x"}"#)
                .unwrap_err()
                .contains("chart type")
        );
        assert!(parse_chart_type("").is_err());
    }

    #[test]
    fn colours_for_swatches() {
        let a = parse_appearance(r##"{"wick":false,"bodyUp":"#112233"}"##).unwrap();
        let dark = appearance_colors(&a, ThemeKind::Dark);
        assert_eq!(dark["bodyUp"], "#112233");
        assert_eq!(dark["wickUp"], "#089981");
        assert_eq!(dark["background"], "#0F0F0F");
        assert_eq!(
            appearance_colors(&a, ThemeKind::Light)["background"],
            "#FFFFFF"
        );
        assert!(parse_appearance(r#"{"bodyUp":"blue"}"#).is_err());
    }
}
