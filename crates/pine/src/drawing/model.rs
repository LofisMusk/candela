//! Public, renderer-independent description of the drawing objects that exist
//! after an update ([`Drawings`]). Plain serde data: the chart renders it and
//! the web build passes it to JavaScript as JSON (colours as `"#RRGGBBAA"`,
//! `na` numbers as `null`).

use serde::{Serialize, Serializer};

/// How the x coordinates of an object are expressed (`xloc.*`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum XLoc {
    /// Bar index (`xloc.bar_index`, the default).
    #[default]
    BarIndex,
    /// UNIX time in milliseconds (`xloc.bar_time`).
    BarTime,
}

/// Extension of a line or box past its points (`extend.*`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Extend {
    /// `extend.none`
    #[default]
    None,
    /// `extend.left`
    Left,
    /// `extend.right`
    Right,
    /// `extend.both`
    Both,
}

impl Extend {
    /// Extends towards older bars.
    pub fn left(self) -> bool {
        matches!(self, Extend::Left | Extend::Both)
    }

    /// Extends towards newer bars.
    pub fn right(self) -> bool {
        matches!(self, Extend::Right | Extend::Both)
    }
}

/// Vertical anchor of a label (`yloc.*`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum YLoc {
    /// At the label's `y` price (`yloc.price`, the default).
    #[default]
    Price,
    /// Above the bar's high; `y` is ignored (`yloc.abovebar`).
    #[serde(rename = "abovebar")]
    AboveBar,
    /// Below the bar's low; `y` is ignored (`yloc.belowbar`).
    #[serde(rename = "belowbar")]
    BelowBar,
}

/// Line style of lines, box borders and polylines (`line.style_*`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LineStyle {
    /// `line.style_solid`
    #[default]
    Solid,
    /// `line.style_dotted`
    Dotted,
    /// `line.style_dashed`
    Dashed,
    /// `line.style_arrow_left`: solid with an arrow head at the first point.
    ArrowLeft,
    /// `line.style_arrow_right`: solid with an arrow head at the second point.
    ArrowRight,
    /// `line.style_arrow_both`
    ArrowBoth,
}

/// Shape of a label (`label.style_*`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LabelStyle {
    /// Text only, no shape (`label.style_none`).
    None,
    /// `label.style_xcross`
    Xcross,
    /// `label.style_cross`
    Cross,
    /// `label.style_triangleup`
    #[serde(rename = "triangleup")]
    TriangleUp,
    /// `label.style_triangledown`
    #[serde(rename = "triangledown")]
    TriangleDown,
    /// `label.style_flag`
    Flag,
    /// `label.style_circle`
    Circle,
    /// `label.style_arrowup`
    #[serde(rename = "arrowup")]
    ArrowUp,
    /// `label.style_arrowdown`
    #[serde(rename = "arrowdown")]
    ArrowDown,
    /// Bubble whose pointer points up at the anchor (`label.style_label_up`).
    LabelUp,
    /// Bubble whose pointer points down at the anchor (`label.style_label_down`, the default).
    #[default]
    LabelDown,
    /// Pointer on the left (`label.style_label_left`).
    LabelLeft,
    /// Pointer on the right (`label.style_label_right`).
    LabelRight,
    /// `label.style_label_lower_left`
    LabelLowerLeft,
    /// `label.style_label_lower_right`
    LabelLowerRight,
    /// `label.style_label_upper_left`
    LabelUpperLeft,
    /// `label.style_label_upper_right`
    LabelUpperRight,
    /// Bubble centred on the anchor, no pointer (`label.style_label_center`).
    LabelCenter,
    /// `label.style_square`
    Square,
    /// `label.style_diamond`
    Diamond,
    /// Text with an outline in the label colour (`label.style_text_outline`).
    TextOutline,
}

/// Text size: a `size.*` constant, or a number of points (JSON: a string or a number).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TextSize {
    /// `size.auto`: fits the object (boxes), else normal.
    Auto,
    /// `size.tiny`
    Tiny,
    /// `size.small`
    Small,
    /// `size.normal`
    #[default]
    Normal,
    /// `size.large`
    Large,
    /// `size.huge`
    Huge,
    /// An explicit size (`size = 14`), at least 1.
    #[serde(untagged)]
    Points(u32),
}

/// Horizontal text alignment (`text.align_left/center/right`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HAlign {
    /// `text.align_left`
    Left,
    /// `text.align_center`
    #[default]
    Center,
    /// `text.align_right`
    Right,
}

/// Vertical text alignment (`text.align_top/center/bottom`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VAlign {
    /// `text.align_top`
    Top,
    /// `text.align_center`
    #[default]
    Center,
    /// `text.align_bottom`
    Bottom,
}

/// Text wrapping inside boxes (`text.wrap_*`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TextWrap {
    /// `text.wrap_none`
    #[default]
    None,
    /// `text.wrap_auto`: wrap to the box width.
    Auto,
}

/// Font family (`font.family_*`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FontFamily {
    /// `font.family_default`
    #[default]
    Default,
    /// `font.family_monospace`
    Monospace,
}

/// Table anchor in the pane (`position.*`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Position {
    /// `position.top_left`
    TopLeft,
    /// `position.top_center`
    TopCenter,
    /// `position.top_right`
    #[default]
    TopRight,
    /// `position.middle_left`
    MiddleLeft,
    /// `position.middle_center`
    MiddleCenter,
    /// `position.middle_right`
    MiddleRight,
    /// `position.bottom_left`
    BottomLeft,
    /// `position.bottom_center`
    BottomCenter,
    /// `position.bottom_right`
    BottomRight,
}

impl Position {
    /// Horizontal part: `-1` left, `0` centre, `1` right.
    pub fn h(self) -> i8 {
        match self {
            Position::TopLeft | Position::MiddleLeft | Position::BottomLeft => -1,
            Position::TopCenter | Position::MiddleCenter | Position::BottomCenter => 0,
            _ => 1,
        }
    }

    /// Vertical part: `-1` top, `0` middle, `1` bottom.
    pub fn v(self) -> i8 {
        match self {
            Position::TopLeft | Position::TopCenter | Position::TopRight => -1,
            Position::MiddleLeft | Position::MiddleCenter | Position::MiddleRight => 0,
            _ => 1,
        }
    }
}

/// Text style flags (`text.format_bold`, `text.format_italic`, combinable with `+`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
pub struct TextFormat {
    /// Bold text.
    pub bold: bool,
    /// Italic text.
    pub italic: bool,
}

/// Common text attributes of labels, box texts and table cells.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextStyle {
    /// The text; lines are separated by `\n`. Empty = no text.
    pub text: String,
    /// Text colour (`None` = `na`, invisible).
    #[serde(serialize_with = "color_opt")]
    pub color: Option<u32>,
    /// Size.
    pub size: TextSize,
    /// Horizontal alignment.
    pub halign: HAlign,
    /// Vertical alignment (boxes and cells).
    pub valign: VAlign,
    /// Wrapping (boxes).
    pub wrap: TextWrap,
    /// Font family.
    pub font: FontFamily,
    /// Bold / italic.
    pub format: TextFormat,
}

/// A `line` object.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineObj {
    /// Object id (global creation order).
    pub id: u32,
    /// First point x (bar index or time, see `xloc`); `None` = `na` (not drawn).
    pub x1: Option<i64>,
    /// First point price (`NaN` = `na`).
    pub y1: f64,
    /// Second point x.
    pub x2: Option<i64>,
    /// Second point price.
    pub y2: f64,
    /// Meaning of `x1`/`x2`.
    pub xloc: XLoc,
    /// Extension past the points.
    pub extend: Extend,
    /// Colour (`None` = `na`, invisible).
    #[serde(serialize_with = "color_opt")]
    pub color: Option<u32>,
    /// Style.
    pub style: LineStyle,
    /// Width in logical pixels (at least 1).
    pub width: u32,
    /// Draw on the main chart pane even if the script is in its own pane.
    pub force_overlay: bool,
}

/// A `label` object.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LabelObj {
    /// Object id.
    pub id: u32,
    /// Anchor x (bar index or time).
    pub x: Option<i64>,
    /// Anchor price (used with `yloc.price`).
    pub y: f64,
    /// Meaning of `x`.
    pub xloc: XLoc,
    /// Vertical anchor.
    pub yloc: YLoc,
    /// Shape.
    pub style: LabelStyle,
    /// Shape colour (`None` = transparent).
    #[serde(serialize_with = "color_opt")]
    pub color: Option<u32>,
    /// Text (`valign`/`wrap` unused).
    pub text: TextStyle,
    /// Tooltip shown on hover / tap; empty = none.
    pub tooltip: String,
    /// Draw on the main chart pane.
    pub force_overlay: bool,
}

/// A `box` object.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoxObj {
    /// Object id.
    pub id: u32,
    /// Left x.
    pub left: Option<i64>,
    /// Top price.
    pub top: f64,
    /// Right x.
    pub right: Option<i64>,
    /// Bottom price.
    pub bottom: f64,
    /// Meaning of `left`/`right`.
    pub xloc: XLoc,
    /// Horizontal extension to the pane edges.
    pub extend: Extend,
    /// Border colour (`None` = no border).
    #[serde(serialize_with = "color_opt")]
    pub border_color: Option<u32>,
    /// Border width in logical pixels (0 = no border).
    pub border_width: u32,
    /// Border style.
    pub border_style: LineStyle,
    /// Background colour (`None` = none).
    #[serde(serialize_with = "color_opt")]
    pub bgcolor: Option<u32>,
    /// Text inside the box.
    pub text: TextStyle,
    /// Draw on the main chart pane.
    pub force_overlay: bool,
}

/// One point of a polyline, resolved with the polyline's `xloc`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct PolyPoint {
    /// Bar index or time.
    pub x: Option<i64>,
    /// Price.
    pub y: f64,
}

/// A `polyline` object.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PolylineObj {
    /// Object id.
    pub id: u32,
    /// Points in order.
    pub points: Vec<PolyPoint>,
    /// Draw a smooth curve through the points.
    pub curved: bool,
    /// Connect the last point to the first.
    pub closed: bool,
    /// Meaning of the points' `x`.
    pub xloc: XLoc,
    /// Line colour (`None` = no line).
    #[serde(serialize_with = "color_opt")]
    pub line_color: Option<u32>,
    /// Fill colour of the enclosed area (`None` = no fill).
    #[serde(serialize_with = "color_opt")]
    pub fill_color: Option<u32>,
    /// Line style.
    pub line_style: LineStyle,
    /// Line width.
    pub line_width: u32,
    /// Draw on the main chart pane.
    pub force_overlay: bool,
}

/// A `linefill` object: the area between two lines.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinefillObj {
    /// Object id.
    pub id: u32,
    /// Id of the first line (always present in the same [`Drawings`]).
    pub line1: u32,
    /// Id of the second line.
    pub line2: u32,
    /// Fill colour (`None` = invisible).
    #[serde(serialize_with = "color_opt")]
    pub color: Option<u32>,
}

/// One table cell that was set with `table.cell()`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TableCell {
    /// Column (from 0).
    pub column: u32,
    /// Row (from 0).
    pub row: u32,
    /// Text and its style.
    pub text: TextStyle,
    /// Width in percent of the pane width (0 = fit the text).
    pub width: f64,
    /// Height in percent of the pane height (0 = fit the text).
    pub height: f64,
    /// Background (`None` = the table background).
    #[serde(serialize_with = "color_opt")]
    pub bgcolor: Option<u32>,
    /// Tooltip; empty = none.
    pub tooltip: String,
}

/// A merged cell range (`table.merge_cells`); the top-left cell's content fills it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CellMerge {
    /// First column.
    pub start_column: u32,
    /// First row.
    pub start_row: u32,
    /// Last column (inclusive).
    pub end_column: u32,
    /// Last row (inclusive).
    pub end_row: u32,
}

/// A `table` object, anchored to the pane (not to bars or prices).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TableObj {
    /// Object id.
    pub id: u32,
    /// Anchor in the pane.
    pub position: Position,
    /// Number of columns.
    pub columns: u32,
    /// Number of rows.
    pub rows: u32,
    /// Background of the whole table.
    #[serde(serialize_with = "color_opt")]
    pub bgcolor: Option<u32>,
    /// Outer frame colour.
    #[serde(serialize_with = "color_opt")]
    pub frame_color: Option<u32>,
    /// Outer frame width (0 = none).
    pub frame_width: u32,
    /// Colour of the lines between cells.
    #[serde(serialize_with = "color_opt")]
    pub border_color: Option<u32>,
    /// Width of the lines between cells (0 = none).
    pub border_width: u32,
    /// Cells that were set, by row then column.
    pub cells: Vec<TableCell>,
    /// Merged ranges.
    pub merges: Vec<CellMerge>,
    /// Draw on the main chart pane.
    pub force_overlay: bool,
}

/// Every drawing object that exists after the last update, each list in
/// creation order. Drawing order (back to front): linefills, boxes, lines,
/// polylines, labels, tables.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Drawings {
    /// `line` objects.
    pub lines: Vec<LineObj>,
    /// `label` objects.
    pub labels: Vec<LabelObj>,
    /// `box` objects.
    pub boxes: Vec<BoxObj>,
    /// `polyline` objects.
    pub polylines: Vec<PolylineObj>,
    /// `linefill` objects (both lines exist).
    pub linefills: Vec<LinefillObj>,
    /// `table` objects.
    pub tables: Vec<TableObj>,
}

impl Drawings {
    /// No object at all.
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
            && self.labels.is_empty()
            && self.boxes.is_empty()
            && self.polylines.is_empty()
            && self.linefills.is_empty()
            && self.tables.is_empty()
    }
}

/// `0xRRGGBBAA` as `"#RRGGBBAA"`, `None` as `null`.
fn color_opt<S: Serializer>(c: &Option<u32>, s: S) -> Result<S::Ok, S::Error> {
    match c {
        Some(c) => s.serialize_str(&format!("#{c:08X}")),
        None => s.serialize_none(),
    }
}

// ---------- constants ----------

macro_rules! names {
    ($ty:ident { $($v:ident = $s:literal),* $(,)? }) => {
        impl $ty {
            /// Parses the value of the Pine constant (e.g. `xloc.bar_time` = `"bar_time"`).
            pub(crate) fn parse(s: &str) -> Option<Self> {
                Some(match s { $($s => $ty::$v,)* _ => return None })
            }

            /// The value of the Pine constant.
            #[allow(dead_code)]
            pub(crate) fn name(self) -> &'static str {
                match self { $($ty::$v => $s,)* }
            }

            /// Every value, in declaration order.
            #[allow(dead_code)]
            pub(crate) const ALL: &'static [$ty] = &[$($ty::$v),*];
        }
    };
}

names!(XLoc { BarIndex = "bar_index", BarTime = "bar_time" });
names!(Extend {
    None = "none",
    Left = "left",
    Right = "right",
    Both = "both"
});
names!(YLoc {
    Price = "price",
    AboveBar = "abovebar",
    BelowBar = "belowbar"
});
names!(LineStyle {
    Solid = "solid",
    Dotted = "dotted",
    Dashed = "dashed",
    ArrowLeft = "arrow_left",
    ArrowRight = "arrow_right",
    ArrowBoth = "arrow_both",
});
names!(LabelStyle {
    None = "none",
    Xcross = "xcross",
    Cross = "cross",
    TriangleUp = "triangleup",
    TriangleDown = "triangledown",
    Flag = "flag",
    Circle = "circle",
    ArrowUp = "arrowup",
    ArrowDown = "arrowdown",
    LabelUp = "label_up",
    LabelDown = "label_down",
    LabelLeft = "label_left",
    LabelRight = "label_right",
    LabelLowerLeft = "label_lower_left",
    LabelLowerRight = "label_lower_right",
    LabelUpperLeft = "label_upper_left",
    LabelUpperRight = "label_upper_right",
    LabelCenter = "label_center",
    Square = "square",
    Diamond = "diamond",
    TextOutline = "text_outline",
});
impl TextSize {
    /// Parses the value of a `size.*` constant.
    pub(crate) fn parse(s: &str) -> Option<Self> {
        Self::NAMED
            .iter()
            .find(|(_, name)| *name == s)
            .map(|(size, _)| *size)
    }

    /// The `size.*` constants and their values.
    const NAMED: [(TextSize, &'static str); 6] = [
        (TextSize::Auto, "auto"),
        (TextSize::Tiny, "tiny"),
        (TextSize::Small, "small"),
        (TextSize::Normal, "normal"),
        (TextSize::Large, "large"),
        (TextSize::Huge, "huge"),
    ];
}
names!(TextWrap {
    None = "none",
    Auto = "auto"
});
names!(FontFamily {
    Default = "default",
    Monospace = "monospace"
});
names!(Position {
    TopLeft = "top_left",
    TopCenter = "top_center",
    TopRight = "top_right",
    MiddleLeft = "middle_left",
    MiddleCenter = "middle_center",
    MiddleRight = "middle_right",
    BottomLeft = "bottom_left",
    BottomCenter = "bottom_center",
    BottomRight = "bottom_right",
});

impl HAlign {
    /// Parses `text.align_*` (`top`/`bottom` are not horizontal).
    pub(crate) fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "left" => HAlign::Left,
            "center" => HAlign::Center,
            "right" => HAlign::Right,
            _ => return None,
        })
    }
}

impl VAlign {
    /// Parses `text.align_*` (`left`/`right` are not vertical).
    pub(crate) fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "top" => VAlign::Top,
            "center" => VAlign::Center,
            "bottom" => VAlign::Bottom,
            _ => return None,
        })
    }
}

impl TextFormat {
    /// `text.format_none` = 0, `format_bold` = 1, `format_italic` = 2 (sums combine).
    pub(crate) fn from_bits(bits: i64) -> Self {
        TextFormat {
            bold: bits & 1 != 0,
            italic: bits & 2 != 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same<T: Serialize + Copy + std::fmt::Debug>(all: &[T], name: fn(T) -> &'static str) {
        for &v in all {
            assert_eq!(serde_json::to_value(v).ok(), Some(name(v).into()), "{v:?}");
        }
    }

    /// Hosts see the same strings as the Pine constants (`label.style_triangleup` ->
    /// `"triangleup"`), so they can map JSON back to Pine names.
    #[test]
    fn json_names_are_the_pine_constant_values() {
        same(XLoc::ALL, XLoc::name);
        same(Extend::ALL, Extend::name);
        same(YLoc::ALL, YLoc::name);
        same(LineStyle::ALL, LineStyle::name);
        same(LabelStyle::ALL, LabelStyle::name);
        for (size, name) in TextSize::NAMED {
            assert_eq!(serde_json::to_value(size).ok(), Some(name.into()));
        }
        assert_eq!(
            serde_json::to_value(TextSize::Points(14)).ok(),
            Some(14.into())
        );
        same(TextWrap::ALL, TextWrap::name);
        same(FontFamily::ALL, FontFamily::name);
        same(Position::ALL, Position::name);
    }
}
