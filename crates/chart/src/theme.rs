//! Colours and chart themes.
//!
//! The values mirror `docs/design-tokens.json` (the single source of truth); a unit test
//! parses that file and fails if the two drift apart. Shaders never contain colours: every
//! colour reaches the GPU as instance data taken from a [`Theme`].

/// An sRGB colour with straight (non-premultiplied) alpha, components in `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    /// Red.
    pub r: f32,
    /// Green.
    pub g: f32,
    /// Blue.
    pub b: f32,
    /// Alpha (opacity).
    pub a: f32,
}

impl Color {
    /// Builds an opaque colour from a `0xRRGGBB` literal.
    pub const fn hex(rgb: u32) -> Self {
        Self {
            r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
            g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
            b: (rgb & 0xFF) as f32 / 255.0,
            a: 1.0,
        }
    }

    /// Parses `#RRGGBB` or `#RRGGBBAA`.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.strip_prefix('#')?;
        if !s.is_ascii() || (s.len() != 6 && s.len() != 8) {
            return None;
        }
        let byte = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
        let a = if s.len() == 8 { byte(6)? } else { 255 };
        Some(Self {
            r: f32::from(byte(0)?) / 255.0,
            g: f32::from(byte(2)?) / 255.0,
            b: f32::from(byte(4)?) / 255.0,
            a: f32::from(a) / 255.0,
        })
    }

    /// The same colour with a different alpha.
    pub const fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    /// Relative luminance (WCAG 2), `0.0..=1.0`; alpha is ignored.
    pub fn luminance(self) -> f64 {
        let lin = |v: f32| {
            let v = f64::from(v);
            if v <= 0.040_45 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(self.r) + 0.7152 * lin(self.g) + 0.0722 * lin(self.b)
    }

    /// Contrast ratio between two colours (WCAG 2), `1.0..=21.0`.
    pub fn contrast(self, other: Self) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// The colour as 8-bit RGBA.
    pub fn to_rgba8(self) -> [u8; 4] {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [q(self.r), q(self.g), q(self.b), q(self.a)]
    }
}

/// Which built-in theme to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ThemeKind {
    /// Dark theme (default).
    #[default]
    Dark,
    /// Light theme.
    Light,
}

/// Serde helper: `Option<Color>` as `"#RRGGBBAA"`.
pub(crate) mod color_opt {
    use serde::{Deserialize, Deserializer, Serializer};

    use super::Color;

    pub(crate) fn serialize<S: Serializer>(c: &Option<Color>, s: S) -> Result<S::Ok, S::Error> {
        match c {
            Some(c) => {
                let [r, g, b, a] = c.to_rgba8();
                s.serialize_str(&format!("#{r:02X}{g:02X}{b:02X}{a:02X}"))
            }
            None => s.serialize_none(),
        }
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Color>, D::Error> {
        let s: Option<String> = Option::deserialize(d)?;
        match s {
            None => Ok(None),
            Some(s) => Color::parse(&s)
                .map(Some)
                .ok_or_else(|| serde::de::Error::custom(format!("bad colour {s:?}"))),
        }
    }
}

/// Colours of a candle's parts; `None` = the part is not drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CandleColors {
    /// The body.
    pub body: Option<Color>,
    /// The line from the low to the high.
    pub wick: Option<Color>,
    /// The outline of the body.
    pub border: Option<Color>,
}

impl CandleColors {
    /// Every part in one colour.
    pub const fn plain(c: Color) -> Self {
        Self {
            body: Some(c),
            wick: Some(c),
            border: Some(c),
        }
    }
}

/// Colours used by the chart, resolved for one theme and the user's
/// [`crate::Appearance`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    /// Which theme these colours belong to.
    pub kind: ThemeKind,
    /// `bg.chart`: chart and axis background.
    pub bg_chart: Color,
    /// `border`: axis separators.
    pub border: Color,
    /// `text.primary`: status line, crosshair label background.
    pub text_primary: Color,
    /// `text.secondary`: axis labels.
    pub text_secondary: Color,
    /// `accent`.
    pub accent: Color,
    /// `up`: rising candles and volume.
    pub up: Color,
    /// `down`: falling candles and volume.
    pub down: Color,
    /// `grid`: grid lines.
    pub grid: Color,
    /// `crosshair`: crosshair lines.
    pub crosshair: Color,
    /// Text on coloured labels (last price). This is the light theme's `bg.chart`.
    pub label_text: Color,
    /// Labels on the price and time axes (`text.secondary` unless changed).
    pub scale_text: Color,
    /// Whether grid lines are drawn.
    pub grid_visible: bool,
    /// Rising candles.
    pub candle_up: CandleColors,
    /// Falling candles.
    pub candle_down: CandleColors,
    /// The one colour that stands for rising bars where a candle does not fit: volume,
    /// the last price, bars and columns. Always visible on `bg_chart`.
    pub series_up: Color,
    /// The same for falling bars.
    pub series_down: Color,
}

impl Theme {
    /// The dark theme.
    pub const fn dark() -> Self {
        Self {
            kind: ThemeKind::Dark,
            bg_chart: Color::hex(0x0F0F0F),
            border: Color::hex(0x2A2E39),
            text_primary: Color::hex(0xD1D4DC),
            text_secondary: Color::hex(0x787B86),
            accent: Color::hex(0x2962FF),
            up: Color::hex(0x089981),
            down: Color::hex(0xF23645),
            grid: Color::hex(0x1E222D),
            crosshair: Color::hex(0x9598A1),
            label_text: Color::hex(0xFFFFFF),
            scale_text: Color::hex(0x787B86),
            grid_visible: true,
            candle_up: CandleColors::plain(Color::hex(0x089981)),
            candle_down: CandleColors::plain(Color::hex(0xF23645)),
            series_up: Color::hex(0x089981),
            series_down: Color::hex(0xF23645),
        }
    }

    /// The light theme.
    pub const fn light() -> Self {
        Self {
            kind: ThemeKind::Light,
            bg_chart: Color::hex(0xFFFFFF),
            border: Color::hex(0xE0E3EB),
            text_primary: Color::hex(0x131722),
            text_secondary: Color::hex(0x6A6D78),
            accent: Color::hex(0x2962FF),
            up: Color::hex(0x089981),
            down: Color::hex(0xF23645),
            grid: Color::hex(0xF0F3FA),
            crosshair: Color::hex(0x9598A1),
            label_text: Color::hex(0xFFFFFF),
            scale_text: Color::hex(0x6A6D78),
            grid_visible: true,
            candle_up: CandleColors::plain(Color::hex(0x089981)),
            candle_down: CandleColors::plain(Color::hex(0xF23645)),
            series_up: Color::hex(0x089981),
            series_down: Color::hex(0xF23645),
        }
    }

    /// The text colour for a label filled with `fill`: [`Theme::label_text`], or dark on
    /// fills it cannot be read on.
    pub fn text_on(&self, fill: Color) -> Color {
        const MIN_CONTRAST: f64 = 2.0;
        if self.label_text.contrast(fill) >= MIN_CONTRAST {
            self.label_text
        } else {
            Self::light().text_primary
        }
    }

    /// The theme for `kind`.
    pub const fn for_kind(kind: ThemeKind) -> Self {
        match kind {
            ThemeKind::Dark => Self::dark(),
            ThemeKind::Light => Self::light(),
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::dark()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hex() {
        assert_eq!(Color::parse("#0F0F0F"), Some(Color::hex(0x0F0F0F)));
        assert_eq!(
            Color::parse("#FFFFFF80").map(|c| c.to_rgba8()),
            Some([255, 255, 255, 128])
        );
        assert_eq!(Color::parse("0F0F0F"), None);
        assert_eq!(Color::parse("#12345"), None);
        assert_eq!(Color::parse("#GG0000"), None);
    }

    #[test]
    fn themes_match_design_tokens() {
        let json: serde_json::Value =
            serde_json::from_str(include_str!("../../../docs/design-tokens.json")).unwrap();
        let colors = &json["color"];
        for theme in [Theme::dark(), Theme::light()] {
            let mode = match theme.kind {
                ThemeKind::Dark => "dark",
                ThemeKind::Light => "light",
            };
            let token = |name: &str| Color::parse(colors[name][mode].as_str().unwrap()).unwrap();
            assert_eq!(theme.bg_chart, token("bg.chart"), "{mode} bg.chart");
            assert_eq!(theme.border, token("border"), "{mode} border");
            assert_eq!(
                theme.text_primary,
                token("text.primary"),
                "{mode} text.primary"
            );
            assert_eq!(
                theme.text_secondary,
                token("text.secondary"),
                "{mode} text.secondary"
            );
            assert_eq!(theme.accent, token("accent"), "{mode} accent");
            assert_eq!(theme.up, token("up"), "{mode} up");
            assert_eq!(theme.down, token("down"), "{mode} down");
            assert_eq!(theme.grid, token("grid"), "{mode} grid");
            assert_eq!(theme.crosshair, token("crosshair"), "{mode} crosshair");
            let light_bg = Color::parse(colors["bg.chart"]["light"].as_str().unwrap()).unwrap();
            assert_eq!(theme.label_text, light_bg);
        }
    }
}
