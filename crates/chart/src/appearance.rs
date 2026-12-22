//! The user's changes to the look of the chart.

use serde::{Deserialize, Serialize};

use crate::theme::{CandleColors, Color, Theme, ThemeKind, color_opt};

/// A candle colour with less contrast against the background than this cannot stand for
/// the candle in volume columns or the last price line.
const MIN_VISIBLE_CONTRAST: f64 = 1.3;

/// What the user changed about the look of the chart. A colour that is not set follows
/// the theme, a set one stays the same in both themes. JSON: camelCase, colours as
/// `"#RRGGBB"` or `"#RRGGBBAA"`, every field optional.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Appearance {
    /// Background of the chart and its axes.
    #[serde(with = "color_opt", skip_serializing_if = "Option::is_none")]
    pub background: Option<Color>,
    /// Whether grid lines are drawn.
    pub grid: bool,
    /// Grid lines.
    #[serde(with = "color_opt", skip_serializing_if = "Option::is_none")]
    pub grid_color: Option<Color>,
    /// Crosshair lines.
    #[serde(with = "color_opt", skip_serializing_if = "Option::is_none")]
    pub crosshair_color: Option<Color>,
    /// Labels on the price and time axes.
    #[serde(with = "color_opt", skip_serializing_if = "Option::is_none")]
    pub scale_text_color: Option<Color>,
    /// Whether candles have a filled body.
    pub body: bool,
    /// Whether candles have wicks.
    pub wick: bool,
    /// Whether candle bodies have an outline.
    pub border: bool,
    /// Body of rising candles.
    #[serde(with = "color_opt", skip_serializing_if = "Option::is_none")]
    pub body_up: Option<Color>,
    /// Body of falling candles.
    #[serde(with = "color_opt", skip_serializing_if = "Option::is_none")]
    pub body_down: Option<Color>,
    /// Wick of rising candles.
    #[serde(with = "color_opt", skip_serializing_if = "Option::is_none")]
    pub wick_up: Option<Color>,
    /// Wick of falling candles.
    #[serde(with = "color_opt", skip_serializing_if = "Option::is_none")]
    pub wick_down: Option<Color>,
    /// Outline of rising candles.
    #[serde(with = "color_opt", skip_serializing_if = "Option::is_none")]
    pub border_up: Option<Color>,
    /// Outline of falling candles.
    #[serde(with = "color_opt", skip_serializing_if = "Option::is_none")]
    pub border_down: Option<Color>,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            background: None,
            grid: true,
            grid_color: None,
            crosshair_color: None,
            scale_text_color: None,
            body: true,
            wick: true,
            border: true,
            body_up: None,
            body_down: None,
            wick_up: None,
            wick_down: None,
            border_up: None,
            border_down: None,
        }
    }
}

impl Appearance {
    /// The colours of theme `kind` with these changes.
    ///
    /// Text, grid and axis lines have to be readable on a background the user picked, so
    /// they come from the built-in theme that suits it: a white background in the dark
    /// theme gets the light theme's neutral colours.
    pub fn theme(&self, kind: ThemeKind) -> Theme {
        let mut t = Theme::for_kind(kind);
        if let Some(bg) = self.background {
            let bg = bg.with_alpha(1.0);
            let (dark, light) = (Theme::dark(), Theme::light());
            t = if dark.text_primary.contrast(bg) >= light.text_primary.contrast(bg) {
                dark
            } else {
                light
            };
            t.kind = kind;
            t.bg_chart = bg;
        }
        t.grid_visible = self.grid;
        t.grid = self.grid_color.unwrap_or(t.grid);
        t.crosshair = self.crosshair_color.unwrap_or(t.crosshair);
        t.scale_text = self.scale_text_color.unwrap_or(t.scale_text);
        let candle = |theme: Color, body: Option<Color>, wick: Option<Color>, border| {
            let part = |on: bool, c: Option<Color>| on.then(|| c.unwrap_or(theme));
            CandleColors {
                body: part(self.body, body),
                wick: part(self.wick, wick),
                border: part(self.border, border),
            }
        };
        t.candle_up = candle(t.up, self.body_up, self.wick_up, self.border_up);
        t.candle_down = candle(t.down, self.body_down, self.wick_down, self.border_down);
        t.series_up = main_color(&t.candle_up, t.bg_chart).unwrap_or(t.up);
        t.series_down = main_color(&t.candle_down, t.bg_chart).unwrap_or(t.down);
        t
    }
}

/// The colour a candle is seen in: the first part that stands out from the background.
fn main_color(c: &CandleColors, bg: Color) -> Option<Color> {
    [c.body, c.border, c.wick]
        .into_iter()
        .flatten()
        .find(|c| c.a >= 0.3 && c.contrast(bg) >= MIN_VISIBLE_CONTRAST)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_the_theme() {
        for kind in [ThemeKind::Dark, ThemeKind::Light] {
            assert_eq!(Appearance::default().theme(kind), Theme::for_kind(kind));
        }
    }

    #[test]
    fn picked_colours_stay_and_the_rest_follows_the_theme() {
        let a = Appearance {
            body_up: Some(Color::hex(0x112233)),
            grid_color: Some(Color::hex(0x445566)),
            wick: false,
            ..Appearance::default()
        };
        for kind in [ThemeKind::Dark, ThemeKind::Light] {
            let (t, base) = (a.theme(kind), Theme::for_kind(kind));
            assert_eq!(t.candle_up.body, a.body_up);
            assert_eq!(t.candle_up.border, Some(base.up));
            assert_eq!(t.candle_up.wick, None);
            assert_eq!(t.candle_down.body, Some(base.down));
            assert_eq!(t.grid, Color::hex(0x445566));
            assert_eq!(t.bg_chart, base.bg_chart);
            assert_eq!((t.up, t.down), (base.up, base.down));
        }
    }

    #[test]
    fn a_picked_background_gets_readable_text() {
        let a = Appearance {
            background: Some(Color::hex(0xFFF8E7)),
            ..Appearance::default()
        };
        let t = a.theme(ThemeKind::Dark);
        assert_eq!(t.kind, ThemeKind::Dark);
        assert_eq!(t.bg_chart, Color::hex(0xFFF8E7));
        assert_eq!(t.text_primary, Theme::light().text_primary);
        assert_eq!(t.grid, Theme::light().grid);
    }

    #[test]
    fn volume_and_last_price_use_a_visible_part() {
        // Black bodies with a white outline on the dark background.
        let a = Appearance {
            body_down: Some(Color::hex(0x000000)),
            border_down: Some(Color::hex(0xFFFFFF)),
            ..Appearance::default()
        };
        let t = a.theme(ThemeKind::Dark);
        assert_eq!(t.series_down, Color::hex(0xFFFFFF));
        assert_eq!(t.series_up, Theme::dark().up);
        // White labels get dark text.
        assert_eq!(t.text_on(t.series_down), Theme::light().text_primary);
        assert_eq!(t.text_on(t.series_up), t.label_text);
        // Nothing left to see: the theme's colour.
        let none = Appearance {
            body: false,
            wick: false,
            border: false,
            ..a
        };
        assert_eq!(none.theme(ThemeKind::Dark).series_down, Theme::dark().down);
    }

    #[test]
    fn json_form() {
        let a: Appearance =
            serde_json::from_str(r##"{"border":false,"bodyUp":"#112233"}"##).unwrap();
        assert!(a.body && a.grid && !a.border);
        assert_eq!(a.body_up, Some(Color::hex(0x112233)));
        let back: Appearance = serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
        assert_eq!(back, a);
        assert!(serde_json::from_str::<Appearance>(r#"{"bodyUp":"red"}"#).is_err());
    }
}
