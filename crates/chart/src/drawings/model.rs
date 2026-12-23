//! Drawing data and its JSON wire format.
//!
//! One drawing serialises to
//!
//! ```json
//! { "version": 1, "id": "d1", "kind": "trend_line",
//!   "points": [{ "time": 1765152000000, "price": 101.5 }, { "time": 1765173600000, "price": 104.0 }],
//!   "style": { "width": 1, "lineStyle": "solid", "extendLeft": false, "extendRight": false },
//!   "locked": false, "visible": true }
//! ```
//!
//! Points are `(time, price)`: UTC milliseconds and a price, never pixels. Optional style
//! fields that are absent mean "theme default" (colours) or "kind default" (fib levels), so
//! a drawing follows the theme until the user picks a colour. `version` is the format
//! version ([`DRAWING_FORMAT_VERSION`]); a missing `version` means version 1, a newer one
//! is rejected (so the host keeps it untouched instead of losing fields). Unknown fields of
//! a drawing and its style are kept and written back.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::kinds::DrawingKind;
use crate::theme::{Color, color_opt};

/// Current version of the drawing JSON format.
pub const DRAWING_FORMAT_VERSION: u32 = 1;

/// Fibonacci retracement levels shown when a drawing has none of its own.
pub const DEFAULT_FIB_LEVELS: [f64; 7] = [0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0];

/// Most levels of one drawing.
pub const MAX_LEVELS: usize = 40;

/// Default font size of text notes (logical px).
pub const DEFAULT_FONT_SIZE: f64 = 14.0;

/// Default text of a new text note.
pub const DEFAULT_NOTE_TEXT: &str = "Text";

/// Magnet mode: snapping new and dragged points to the open, high, low or close of the bar
/// under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MagnetMode {
    /// No snapping.
    #[default]
    Off,
    /// Snap only when the pointer is within [`crate::drawings::MAGNET_WEAK_DISTANCE`] of
    /// a value.
    Weak,
    /// Always snap to the nearest value.
    Strong,
}

impl MagnetMode {
    /// `"off"`, `"weak"` or `"strong"`.
    pub fn as_str(self) -> &'static str {
        match self {
            MagnetMode::Off => "off",
            MagnetMode::Weak => "weak",
            MagnetMode::Strong => "strong",
        }
    }

    /// Parses `"off"`, `"weak"` or `"strong"`.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "off" => Some(MagnetMode::Off),
            "weak" => Some(MagnetMode::Weak),
            "strong" => Some(MagnetMode::Strong),
            _ => None,
        }
    }
}

/// A drawing anchor: UTC milliseconds and a price.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DrawingPoint {
    /// Time in UTC milliseconds (a bar's open time, or an extrapolated time in the future).
    pub time: i64,
    /// Price.
    pub price: f64,
}

/// Line pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineDash {
    /// Continuous line.
    #[default]
    Solid,
    /// Dashes.
    Dashed,
    /// Dots.
    Dotted,
}

/// One level of a drawing: a Fibonacci or Gann ratio, a multiple of a pitchfork's width or
/// of a regression's standard deviation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FibLevel {
    /// Ratio (`0.618`). For retracements `0` sits at the second point, `1` at the first.
    pub value: f64,
    /// Colour; absent = the drawing's colour.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "color_opt")]
    pub color: Option<Color>,
    /// Whether the level is drawn.
    #[serde(default = "yes")]
    pub visible: bool,
}

impl FibLevel {
    /// A visible level in the drawing's colour.
    pub fn new(value: f64) -> Self {
        Self {
            value,
            color: None,
            visible: true,
        }
    }
}

fn yes() -> bool {
    true
}

fn default_width() -> f64 {
    1.0
}

fn default_font_size() -> f64 {
    DEFAULT_FONT_SIZE
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// How a drawing looks. Every field has a default, so `{}` is a valid style.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DrawingStyle {
    /// Line (and text) colour, `"#RRGGBBAA"`; absent = the theme's accent colour.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "color_opt")]
    pub color: Option<Color>,
    /// Line width in logical px (1 to 4 in the UI).
    #[serde(default = "default_width")]
    pub width: f64,
    /// Line pattern.
    #[serde(default)]
    pub line_style: LineDash,
    /// Extend past the first point.
    #[serde(default)]
    pub extend_left: bool,
    /// Extend past the second point.
    #[serde(default)]
    pub extend_right: bool,
    /// Fill; absent = the line colour, translucent. Alpha 0 = no fill.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "color_opt")]
    pub fill_color: Option<Color>,
    /// Text (lines separated by `\n`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Font size of the text in logical px.
    #[serde(default = "default_font_size")]
    pub font_size: f64,
    /// Levels; absent = [`DrawingKind::default_levels`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub levels: Option<Vec<FibLevel>>,
    /// Hide the labels (levels, ratios, statistics).
    #[serde(default, skip_serializing_if = "is_false")]
    pub hide_labels: bool,
    /// Join a polyline's last point to its first and fill it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub closed: bool,
    /// Fields written by a newer version, kept as they are.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Default for DrawingStyle {
    fn default() -> Self {
        Self {
            color: None,
            width: default_width(),
            line_style: LineDash::Solid,
            extend_left: false,
            extend_right: false,
            fill_color: None,
            text: String::new(),
            font_size: DEFAULT_FONT_SIZE,
            levels: None,
            hide_labels: false,
            closed: false,
            extra: Map::new(),
        }
    }
}

/// How the risk of a planned trade is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RiskUnit {
    /// Percent of the account size.
    #[default]
    Percent,
    /// An amount of money.
    Amount,
}

/// Account size and risk of a long or short position drawing. It only sizes the numbers
/// shown; it never places an order.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PositionSettings {
    /// Account size in the symbol's currency.
    pub account_size: f64,
    /// What is lost when the stop is hit, in [`PositionSettings::risk_unit`]s.
    pub risk: f64,
    /// Unit of `risk`.
    pub risk_unit: RiskUnit,
}

impl Default for PositionSettings {
    fn default() -> Self {
        Self {
            account_size: 10_000.0,
            risk: 1.0,
            risk_unit: RiskUnit::Percent,
        }
    }
}

/// A user drawing on the price pane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Drawing {
    /// Stable id (chosen by the host, or generated by the chart).
    #[serde(default)]
    pub id: String,
    /// What it is.
    pub kind: DrawingKind,
    /// Anchors; as many as [`DrawingKind::point_range`] says.
    pub points: Vec<DrawingPoint>,
    /// Appearance.
    #[serde(default)]
    pub style: DrawingStyle,
    /// Locked drawings can be selected but not moved, edited or deleted with the keyboard.
    #[serde(default)]
    pub locked: bool,
    /// Hidden drawings are neither drawn nor hit.
    #[serde(default = "yes")]
    pub visible: bool,
    /// Account and risk of a position drawing; absent = the defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<PositionSettings>,
    /// Fields written by a newer version, kept as they are.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Drawing {
    /// A new visible, unlocked drawing with the default style of `kind`.
    pub fn new(id: impl Into<String>, kind: DrawingKind, points: Vec<DrawingPoint>) -> Self {
        Self {
            id: id.into(),
            kind,
            points,
            style: kind.default_style(),
            locked: false,
            visible: true,
            position: None,
            extra: Map::new(),
        }
    }

    /// The levels to draw: its own, or the kind's defaults.
    pub fn levels(&self) -> Vec<FibLevel> {
        self.style
            .levels
            .clone()
            .unwrap_or_else(|| self.kind.default_levels())
    }

    /// Checks the point count and values.
    pub fn validate(&self) -> Result<(), DrawingFormatError> {
        let (min, max) = self.kind.point_range();
        if !(min..=max).contains(&self.points.len()) {
            let n = if min == max {
                min.to_string()
            } else {
                format!("{min} to {max}")
            };
            return Err(DrawingFormatError::Invalid(format!(
                "{} needs {n} point(s), got {}",
                self.kind.as_str(),
                self.points.len()
            )));
        }
        if self.points.iter().any(|p| !p.price.is_finite()) {
            return Err(DrawingFormatError::Invalid("price is not finite".into()));
        }
        let s = &self.style;
        if !(s.width.is_finite() && s.font_size.is_finite()) {
            return Err(DrawingFormatError::Invalid(
                "style size is not finite".into(),
            ));
        }
        if let Some(l) = &s.levels
            && (l.len() > MAX_LEVELS || l.iter().any(|l| !l.value.is_finite()))
        {
            return Err(DrawingFormatError::Invalid(format!(
                "at most {MAX_LEVELS} levels with finite values"
            )));
        }
        if let Some(p) = &self.position
            && !(p.account_size.is_finite() && p.risk.is_finite())
        {
            return Err(DrawingFormatError::Invalid(
                "account size or risk is not finite".into(),
            ));
        }
        Ok(())
    }

    /// Clamps values into sane ranges (width 0.5..=10, highlighters up to 40, font size
    /// 6..=72, account size and risk at least 0, risk at most the account).
    pub(crate) fn sanitize(&mut self) {
        let max = if self.kind == DrawingKind::Highlighter {
            40.0
        } else {
            10.0
        };
        self.style.width = self.style.width.clamp(0.5, max);
        self.style.font_size = self.style.font_size.clamp(6.0, 72.0);
        if let Some(p) = &mut self.position {
            p.account_size = p.account_size.clamp(0.0, 1e15);
            let max = match p.risk_unit {
                RiskUnit::Percent => 100.0,
                RiskUnit::Amount => p.account_size,
            };
            p.risk = p.risk.clamp(0.0, max);
        }
    }

    /// The drawing as JSON, with `version`.
    pub fn to_json_value(&self) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or(Value::Null);
        if let Value::Object(m) = &mut v {
            m.insert("version".into(), Value::from(DRAWING_FORMAT_VERSION));
        }
        v
    }

    /// Reads a drawing from JSON (any supported `version`). The id may be empty; the
    /// chart assigns one when the drawing is added.
    pub fn from_json_value(mut v: Value) -> Result<Self, DrawingFormatError> {
        let version = match v.get("version") {
            None | Some(Value::Null) => 1,
            Some(x) => x
                .as_u64()
                .and_then(|x| u32::try_from(x).ok())
                .ok_or_else(|| DrawingFormatError::Invalid("bad version".into()))?,
        };
        if version == 0 || version > DRAWING_FORMAT_VERSION {
            return Err(DrawingFormatError::UnsupportedVersion(version));
        }
        if let Value::Object(m) = &mut v {
            m.remove("version");
        }
        // Migrations from older versions go here (none yet: version 1 is the first).
        let mut d: Drawing =
            serde_json::from_value(v).map_err(|e| DrawingFormatError::Invalid(e.to_string()))?;
        d.validate()?;
        d.sanitize();
        Ok(d)
    }

    /// Reads a drawing from a JSON string.
    pub fn from_json(s: &str) -> Result<Self, DrawingFormatError> {
        let v: Value =
            serde_json::from_str(s).map_err(|e| DrawingFormatError::Invalid(e.to_string()))?;
        Self::from_json_value(v)
    }

    /// The drawing as a JSON string.
    pub fn to_json(&self) -> String {
        self.to_json_value().to_string()
    }
}

/// Why a drawing could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DrawingFormatError {
    /// Written by a newer version of Candela.
    #[error("unsupported drawing format version {0}")]
    UnsupportedVersion(u32),
    /// Malformed JSON or values.
    #[error("invalid drawing: {0}")]
    Invalid(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(time: i64, price: f64) -> DrawingPoint {
        DrawingPoint { time, price }
    }

    #[test]
    fn json_round_trip_keeps_everything() {
        let mut d = Drawing::new(
            "a1",
            DrawingKind::FibRetracement,
            vec![pt(1_000, 10.5), pt(2_000, 20.25)],
        );
        d.style.color = Color::parse("#FF000080");
        d.style.width = 2.0;
        d.style.line_style = LineDash::Dotted;
        d.style.extend_right = true;
        d.style.levels = Some(vec![
            FibLevel::new(0.0),
            FibLevel {
                value: 0.618,
                color: Color::parse("#00FF00FF"),
                visible: false,
            },
        ]);
        d.locked = true;
        let json = d.to_json();
        let v: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["version"], 1);
        assert_eq!(v["kind"], "fib_retracement");
        assert_eq!(v["style"]["color"], "#FF000080");
        assert_eq!(v["style"]["lineStyle"], "dotted");
        assert_eq!(v["points"][1]["time"], 2_000);
        assert_eq!(Drawing::from_json(&json).unwrap(), d);
    }

    #[test]
    fn defaults_are_omitted_and_restored() {
        let d = Drawing::new("x", DrawingKind::Rectangle, vec![pt(1, 1.0), pt(2, 2.0)]);
        let v = d.to_json_value();
        assert!(
            v["style"].get("color").is_none(),
            "theme colour stays implicit"
        );
        assert!(v["style"].get("levels").is_none());
        let minimal = r#"{"kind":"horizontal_line","points":[{"time":5,"price":3.5}]}"#;
        let h = Drawing::from_json(minimal).unwrap();
        assert_eq!(h.id, "");
        assert!(h.visible && !h.locked);
        assert_eq!(h.style, DrawingStyle::default());
        let fib = Drawing::new("f", DrawingKind::FibRetracement, vec![pt(1, 1.0); 2]);
        let shown: Vec<f64> = fib
            .levels()
            .iter()
            .filter(|l| l.visible)
            .map(|l| l.value)
            .collect();
        assert_eq!(shown, DEFAULT_FIB_LEVELS);
    }

    #[test]
    fn version_field_compatibility() {
        let body = r#""kind":"ray","points":[{"time":1,"price":1},{"time":2,"price":2}]"#;
        // missing version: the first format
        assert!(Drawing::from_json(&format!("{{{body}}}")).is_ok());
        assert!(Drawing::from_json(&format!("{{\"version\":1,{body}}}")).is_ok());
        assert_eq!(
            Drawing::from_json(&format!("{{\"version\":2,{body}}}")),
            Err(DrawingFormatError::UnsupportedVersion(2))
        );
        assert!(Drawing::from_json(&format!("{{\"version\":\"1\",{body}}}")).is_err());
        // unknown fields from a compatible writer are kept
        let extra =
            format!("{{\"version\":1,\"group\":\"g\",\"style\":{{\"glow\":[1,2.5]}},{body}}}");
        let d = Drawing::from_json(&extra).unwrap();
        assert_eq!(d.kind, DrawingKind::Ray);
        let v = d.to_json_value();
        assert_eq!(v["group"], "g");
        assert_eq!(v["version"], 1);
        assert_eq!(v["style"]["glow"], serde_json::json!([1, 2.5]));
    }

    #[test]
    fn invalid_drawings_are_rejected() {
        for bad in [
            r#"{"kind":"nope","points":[]}"#,
            r#"{"kind":"trend_line","points":[{"time":1,"price":1}]}"#,
            r#"{"kind":"text","points":[{"time":1.5,"price":1}]}"#,
            r#"{"kind":"text","points":[{"time":1,"price":1}],"style":{"color":"red"}}"#,
            "[]",
        ] {
            assert!(Drawing::from_json(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn style_is_sanitised() {
        let d = Drawing::from_json(
            r#"{"kind":"text","points":[{"time":1,"price":1}],"style":{"width":99,"fontSize":1}}"#,
        )
        .unwrap();
        assert_eq!(d.style.width, 10.0);
        assert_eq!(d.style.font_size, 6.0);
    }

    #[test]
    fn position_settings_have_defaults_and_limits() {
        let body = r#""kind":"long_position","points":[{"time":1,"price":100},{"time":9,"price":110},{"time":9,"price":95}]"#;
        let d = Drawing::from_json(&format!("{{{body}}}")).unwrap();
        assert_eq!(d.position, None);
        assert!(d.to_json_value().get("position").is_none());
        let d = Drawing::from_json(&format!("{{{body},\"position\":{{\"risk\":250}}}}")).unwrap();
        let p = d.position.unwrap();
        assert_eq!((p.account_size, p.risk), (10_000.0, 100.0), "at most 100 %");
        let d = Drawing::from_json(&format!(
            "{{{body},\"position\":{{\"accountSize\":2000,\"risk\":50,\"riskUnit\":\"amount\"}}}}"
        ))
        .unwrap();
        let v = d.to_json_value();
        assert_eq!(
            v["position"],
            serde_json::json!({"accountSize": 2000.0, "risk": 50.0, "riskUnit": "amount"})
        );
        assert_eq!(Drawing::from_json_value(v).unwrap(), d);
    }

    #[test]
    fn point_and_level_limits() {
        let pts = |n: usize| (0..n as i64).map(|i| pt(i, 1.0)).collect::<Vec<_>>();
        for &k in DrawingKind::ALL {
            let (min, max) = k.point_range();
            assert!(max <= super::super::kinds::MAX_POINTS);
            assert!(Drawing::new("a", k, pts(min)).validate().is_ok());
            assert!(Drawing::new("a", k, pts(max)).validate().is_ok());
            assert!(Drawing::new("a", k, pts(min - 1)).validate().is_err());
            assert!(Drawing::new("a", k, pts(max + 1)).validate().is_err());
            assert!(k.default_levels().len() <= MAX_LEVELS);
        }
        let mut d = Drawing::new("a", DrawingKind::FibFan, pts(2));
        d.style.levels = Some(vec![FibLevel::new(1.0); MAX_LEVELS + 1]);
        assert!(d.validate().is_err());
        d.style.levels = Some(vec![FibLevel::new(f64::NAN)]);
        assert!(d.validate().is_err());
    }

    #[test]
    fn kind_and_tool_names() {
        use super::super::kinds::{DrawingOption, ToolKind};
        for &k in DrawingKind::ALL {
            assert_eq!(DrawingKind::parse(k.as_str()), Some(k));
            let json = serde_json::to_value(k).unwrap();
            assert_eq!(json, k.as_str());
            assert_eq!(
                k.default_levels().is_empty(),
                !k.has(DrawingOption::Levels),
                "{k:?}"
            );
        }
        assert_eq!(ToolKind::parse("measure"), Some(ToolKind::Measure));
        assert_eq!(ToolKind::parse("zoom"), Some(ToolKind::Zoom));
        assert_eq!(
            ToolKind::parse("rectangle"),
            Some(ToolKind::Draw(DrawingKind::Rectangle))
        );
        assert_eq!(ToolKind::parse("spiral"), None);
        assert_eq!(MagnetMode::parse("weak"), Some(MagnetMode::Weak));
        assert!(DrawingKind::Ray.default_style().extend_right);
        assert!(DrawingKind::ExtendedLine.default_style().extend_left);
    }
}
