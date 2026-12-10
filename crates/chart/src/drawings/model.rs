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
//! is rejected (so the host keeps it untouched instead of losing fields). Unknown fields are
//! ignored when reading.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::theme::Color;

/// Current version of the drawing JSON format.
pub const DRAWING_FORMAT_VERSION: u32 = 1;

/// Fibonacci retracement levels used when a drawing has none of its own.
pub const DEFAULT_FIB_LEVELS: [f64; 7] = [0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0];

/// Default font size of text notes (logical px).
pub const DEFAULT_FONT_SIZE: f64 = 14.0;

/// Default text of a new text note.
pub const DEFAULT_NOTE_TEXT: &str = "Text";

/// What a drawing is. Serialised in `snake_case` (`"trend_line"`, `"fib_retracement"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrawingKind {
    /// Segment between two points.
    TrendLine,
    /// Line from the first point through the second, extended past the second.
    Ray,
    /// Line through two points, extended both ways.
    ExtendedLine,
    /// Horizontal line across the pane at a price (one point).
    HorizontalLine,
    /// Horizontal line from a point to the right edge (one point).
    HorizontalRay,
    /// Vertical line at a time (one point).
    VerticalLine,
    /// Fibonacci retracement between two points (level 1 at the first, 0 at the second).
    FibRetracement,
    /// Rectangle with two opposite corners.
    Rectangle,
    /// Text note anchored at one point.
    Text,
}

impl DrawingKind {
    /// Every kind, in toolbar order.
    pub const ALL: [DrawingKind; 9] = [
        DrawingKind::TrendLine,
        DrawingKind::Ray,
        DrawingKind::ExtendedLine,
        DrawingKind::HorizontalLine,
        DrawingKind::HorizontalRay,
        DrawingKind::VerticalLine,
        DrawingKind::FibRetracement,
        DrawingKind::Rectangle,
        DrawingKind::Text,
    ];

    /// How many points define a drawing of this kind.
    pub fn point_count(self) -> usize {
        match self {
            DrawingKind::HorizontalLine
            | DrawingKind::HorizontalRay
            | DrawingKind::VerticalLine
            | DrawingKind::Text => 1,
            _ => 2,
        }
    }

    /// The wire name (`"trend_line"`, ...).
    pub fn as_str(self) -> &'static str {
        match self {
            DrawingKind::TrendLine => "trend_line",
            DrawingKind::Ray => "ray",
            DrawingKind::ExtendedLine => "extended_line",
            DrawingKind::HorizontalLine => "horizontal_line",
            DrawingKind::HorizontalRay => "horizontal_ray",
            DrawingKind::VerticalLine => "vertical_line",
            DrawingKind::FibRetracement => "fib_retracement",
            DrawingKind::Rectangle => "rectangle",
            DrawingKind::Text => "text",
        }
    }

    /// Parses a wire name.
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// Whether `Shift` constrains this kind's second point to 45° steps.
    pub(crate) fn angle_constrained(self) -> bool {
        matches!(
            self,
            DrawingKind::TrendLine
                | DrawingKind::Ray
                | DrawingKind::ExtendedLine
                | DrawingKind::FibRetracement
        )
    }
}

/// A drawing tool: a drawing kind, or the measure tool (transient, never saved).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolKind {
    /// Creates drawings of this kind.
    Draw(DrawingKind),
    /// Measures price, percent, bar and time differences between two points.
    Measure,
}

impl ToolKind {
    /// The wire name: a [`DrawingKind`] name or `"measure"`.
    pub fn as_str(self) -> &'static str {
        match self {
            ToolKind::Draw(k) => k.as_str(),
            ToolKind::Measure => "measure",
        }
    }

    /// Parses a wire name.
    pub fn parse(s: &str) -> Option<Self> {
        if s == "measure" {
            return Some(ToolKind::Measure);
        }
        DrawingKind::parse(s).map(ToolKind::Draw)
    }

    /// Points needed to finish.
    pub(crate) fn point_count(self) -> usize {
        match self {
            ToolKind::Draw(k) => k.point_count(),
            ToolKind::Measure => 2,
        }
    }
}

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

/// One Fibonacci level.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FibLevel {
    /// Ratio (`0.618`); `0` sits at the second point, `1` at the first.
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
    /// Rectangle fill; absent = the line colour at 20 % opacity.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "color_opt")]
    pub fill_color: Option<Color>,
    /// Text of a note (lines separated by `\n`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Font size of a note in logical px.
    #[serde(default = "default_font_size")]
    pub font_size: f64,
    /// Fibonacci levels; absent = [`DEFAULT_FIB_LEVELS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub levels: Option<Vec<FibLevel>>,
    /// Hide the fib level labels.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hide_labels: bool,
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
        }
    }
}

impl DrawingStyle {
    /// The default style of a new drawing of `kind` (rays extend right, extended lines
    /// both ways, notes get placeholder text).
    pub fn for_kind(kind: DrawingKind) -> Self {
        let mut s = Self::default();
        match kind {
            DrawingKind::Ray => s.extend_right = true,
            DrawingKind::ExtendedLine => {
                s.extend_left = true;
                s.extend_right = true;
            }
            DrawingKind::Text => s.text = DEFAULT_NOTE_TEXT.to_owned(),
            _ => {}
        }
        s
    }

    /// The fib levels to draw (the defaults when none are set).
    pub fn fib_levels(&self) -> Vec<FibLevel> {
        match &self.levels {
            Some(l) => l.clone(),
            None => DEFAULT_FIB_LEVELS
                .iter()
                .map(|&v| FibLevel::new(v))
                .collect(),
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
    /// Anchors; exactly [`DrawingKind::point_count`] of them.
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
}

impl Drawing {
    /// A new visible, unlocked drawing with the default style of `kind`.
    pub fn new(id: impl Into<String>, kind: DrawingKind, points: Vec<DrawingPoint>) -> Self {
        Self {
            id: id.into(),
            kind,
            points,
            style: DrawingStyle::for_kind(kind),
            locked: false,
            visible: true,
        }
    }

    /// Checks the point count and values.
    pub fn validate(&self) -> Result<(), DrawingFormatError> {
        let n = self.kind.point_count();
        if self.points.len() != n {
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
        Ok(())
    }

    /// Clamps style values into sane ranges (width 0.5..=10, font size 6..=72).
    pub(crate) fn sanitize(&mut self) {
        self.style.width = self.style.width.clamp(0.5, 10.0);
        self.style.font_size = self.style.font_size.clamp(6.0, 72.0);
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
    pub fn from_json_value(v: Value) -> Result<Self, DrawingFormatError> {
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

/// Serde helper: `Option<Color>` as `"#RRGGBBAA"`.
mod color_opt {
    use serde::{Deserialize, Deserializer, Serializer};

    use crate::theme::Color;

    pub(super) fn serialize<S: Serializer>(c: &Option<Color>, s: S) -> Result<S::Ok, S::Error> {
        match c {
            Some(c) => {
                let [r, g, b, a] = c.to_rgba8();
                s.serialize_str(&format!("#{r:02X}{g:02X}{b:02X}{a:02X}"))
            }
            None => s.serialize_none(),
        }
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Color>, D::Error> {
        let s: Option<String> = Option::deserialize(d)?;
        match s {
            None => Ok(None),
            Some(s) => Color::parse(&s)
                .map(Some)
                .ok_or_else(|| serde::de::Error::custom(format!("bad colour {s:?}"))),
        }
    }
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
        assert_eq!(h.style.fib_levels().len(), DEFAULT_FIB_LEVELS.len());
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
        // unknown fields from a compatible writer are ignored
        let extra = format!("{{\"version\":1,\"group\":\"g\",{body}}}");
        assert_eq!(Drawing::from_json(&extra).unwrap().kind, DrawingKind::Ray);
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
    fn kind_and_tool_names() {
        for k in DrawingKind::ALL {
            assert_eq!(DrawingKind::parse(k.as_str()), Some(k));
            let json = serde_json::to_value(k).unwrap();
            assert_eq!(json, k.as_str());
        }
        assert_eq!(ToolKind::parse("measure"), Some(ToolKind::Measure));
        assert_eq!(
            ToolKind::parse("rectangle"),
            Some(ToolKind::Draw(DrawingKind::Rectangle))
        );
        assert_eq!(ToolKind::parse("brush"), None);
        assert_eq!(MagnetMode::parse("weak"), Some(MagnetMode::Weak));
        assert!(DrawingStyle::for_kind(DrawingKind::Ray).extend_right);
        assert!(DrawingStyle::for_kind(DrawingKind::ExtendedLine).extend_left);
    }
}
