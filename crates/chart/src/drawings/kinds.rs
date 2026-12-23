//! The drawing kinds and tools, and what each kind is by default: number of points, style,
//! levels, and which settings apply to it.

use serde::{Deserialize, Serialize};

use super::model::{DEFAULT_FIB_LEVELS, DEFAULT_NOTE_TEXT, DrawingStyle, FibLevel};

/// Most points of a drawing (freehand strokes are simplified to fit). Servers that do not
/// know a kind accept up to this many, so new kinds must not go past it.
pub const MAX_POINTS: usize = 64;

macro_rules! kinds {
    ($($(#[$doc:meta])* $kind:ident $name:literal $min:literal $max:expr;)*) => {
        /// What a drawing is. Serialised in `snake_case` (`"trend_line"`, `"fib_retracement"`).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum DrawingKind {
            $($(#[$doc])* #[serde(rename = $name)] $kind,)*
        }

        impl DrawingKind {
            /// Every kind.
            pub const ALL: &'static [DrawingKind] = &[$(DrawingKind::$kind,)*];

            /// Fewest and most points a drawing of this kind has (equal for most kinds).
            pub fn point_range(self) -> (usize, usize) {
                match self {
                    $(DrawingKind::$kind => ($min, $max),)*
                }
            }

            /// The wire name (`"trend_line"`, ...).
            pub fn as_str(self) -> &'static str {
                match self {
                    $(DrawingKind::$kind => $name,)*
                }
            }
        }
    };
}

kinds! {
    /// Segment between two points.
    TrendLine "trend_line" 2 2;
    /// Line from the first point through the second, extended past the second.
    Ray "ray" 2 2;
    /// Line through two points, extended both ways.
    ExtendedLine "extended_line" 2 2;
    /// Horizontal line across the pane at a price.
    HorizontalLine "horizontal_line" 1 1;
    /// Horizontal line from a point to the right edge.
    HorizontalRay "horizontal_ray" 1 1;
    /// Vertical line at a time.
    VerticalLine "vertical_line" 1 1;
    /// Fibonacci retracement between two points (level 1 at the first, 0 at the second).
    FibRetracement "fib_retracement" 2 2;
    /// Rectangle with two opposite corners.
    Rectangle "rectangle" 2 2;
    /// Text note anchored at one point.
    Text "text" 1 1;

    /// Segment with an arrow head at the second point.
    ArrowLine "arrow_line" 2 2;
    /// Segment with a box: price and percent change, bars, duration and angle.
    InfoLine "info_line" 2 2;
    /// Segment with the angle it has on screen.
    TrendAngle "trend_angle" 2 2;
    /// Horizontal and vertical line through one point.
    CrossLine "cross_line" 1 1;
    /// Line through the first two points and its parallel through the third.
    ParallelChannel "parallel_channel" 3 3;
    /// Line through the first two points and a horizontal one at the third point's price.
    FlatChannel "flat_channel" 3 3;
    /// Linear regression of the closes between two times, with deviation lines.
    RegressionTrend "regression_trend" 2 2;
    /// Median line from A through the middle of B–C, parallels through B and C.
    Pitchfork "pitchfork" 3 3;
    /// Pitchfork that starts at A's time, half way to B in price.
    SchiffPitchfork "schiff_pitchfork" 3 3;
    /// Pitchfork that starts half way from A to B in time and price.
    ModifiedSchiffPitchfork "modified_schiff_pitchfork" 3 3;
    /// Pitchfork from the middle of B–C, parallel to the line from the middle of A–B to C.
    InsidePitchfork "inside_pitchfork" 3 3;

    /// Planned long trade: entry (left), target and stop (both at the right end).
    LongPosition "long_position" 3 3;
    /// Planned short trade: entry (left), target and stop (both at the right end).
    ShortPosition "short_position" 3 3;

    /// Fib levels of the move A–B projected from C.
    FibExtension "fib_extension" 3 3;
    /// Parallels at fib ratios of a channel's width.
    FibChannel "fib_channel" 3 3;
    /// Vertical lines at Fibonacci multiples of the distance between two points.
    FibTimeZones "fib_time_zones" 2 2;
    /// Rays from the first point through the fib levels at the second point's time.
    FibFan "fib_fan" 2 2;
    /// Circles around the first point; ratio 1 goes through the second.
    FibCircles "fib_circles" 2 2;
    /// Box divided at Gann ratios in price and time.
    GannBox "gann_box" 2 2;
    /// Rays from the first point; 1/1 goes through the second.
    GannFan "gann_fan" 2 2;

    /// Ellipse in the box between two corners.
    Ellipse "ellipse" 2 2;
    /// Circle around the first point through the second.
    Circle "circle" 2 2;
    /// Triangle.
    Triangle "triangle" 3 3;
    /// Rectangle with one side between the first two points, the other through the third.
    RotatedRectangle "rotated_rectangle" 3 3;
    /// Straight segments with an arrow head at the end.
    Path "path" 2 MAX_POINTS;
    /// Straight segments, optionally closed and filled.
    Polyline "polyline" 2 MAX_POINTS;
    /// Half ellipse from the first point to the second through the third, filled.
    Arc "arc" 3 3;
    /// Curve from the first point to the second through the third.
    Curve "curve" 3 3;
    /// Freehand line.
    Brush "brush" 2 MAX_POINTS;
    /// Wide translucent freehand line.
    Highlighter "highlighter" 2 MAX_POINTS;
    /// Arrow pointing up at a point.
    ArrowUp "arrow_up" 1 1;
    /// Arrow pointing down at a point.
    ArrowDown "arrow_down" 1 1;

    /// Text box (second point) that points at the first point.
    Callout "callout" 2 2;
    /// The price at a point.
    PriceLabel "price_label" 1 1;
    /// Pin whose text shows while it is selected or under the pointer.
    Note "note" 1 1;
    /// Bars and time between two points.
    DateRange "date_range" 2 2;
    /// Price change between two points.
    PriceRange "price_range" 2 2;
    /// Price change, bars and time between two points.
    DatePriceRange "date_price_range" 2 2;

    /// Harmonic pattern X, A, B, C, D with its ratios.
    Xabcd "xabcd" 5 5;
    /// Harmonic pattern A, B, C, D with its ratios.
    Abcd "abcd" 4 4;
    /// Head and shoulders: start, left shoulder, neck, head, neck, right shoulder, end.
    HeadShoulders "head_shoulders" 7 7;
    /// Three drives with their ratios.
    ThreeDrives "three_drives" 7 7;
    /// Triangle pattern A, B, C, D with its sides extended to where they meet.
    TrianglePattern "triangle_pattern" 4 4;
    /// Elliott impulse wave 0-1-2-3-4-5.
    ElliottImpulse "elliott_impulse" 6 6;
    /// Elliott correction wave 0-A-B-C.
    ElliottCorrection "elliott_correction" 4 4;
}

/// A setting that applies to some kinds; hosts build the style bar from
/// [`DrawingKind::options`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DrawingOption {
    /// `style.color`.
    Color,
    /// `style.width` and `style.line_style`.
    Line,
    /// `style.fill_color`.
    Fill,
    /// `style.extend_left` and `style.extend_right`.
    Extend,
    /// `style.levels`.
    Levels,
    /// `style.hide_labels`.
    Labels,
    /// `style.text` and `style.font_size`.
    Text,
    /// `style.closed`.
    Closed,
    /// `position` (account size and risk).
    Position,
}

impl DrawingOption {
    /// The wire name (`"color"`, `"line"`, ...).
    pub fn as_str(self) -> &'static str {
        match self {
            DrawingOption::Color => "color",
            DrawingOption::Line => "line",
            DrawingOption::Fill => "fill",
            DrawingOption::Extend => "extend",
            DrawingOption::Levels => "levels",
            DrawingOption::Labels => "labels",
            DrawingOption::Text => "text",
            DrawingOption::Closed => "closed",
            DrawingOption::Position => "position",
        }
    }
}

impl DrawingKind {
    /// Parses a wire name.
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|k| k.as_str() == s)
    }

    /// Clicks that finish a new drawing: the fewest and the most. They differ from
    /// [`DrawingKind::point_range`] for positions (one click places a default trade).
    pub fn click_range(self) -> (usize, usize) {
        if self.is_position() {
            (1, 1)
        } else {
            self.point_range()
        }
    }

    /// Whether the user decides how many points it has (a click on the last point ends it).
    pub fn is_open_ended(self) -> bool {
        matches!(self, DrawingKind::Path | DrawingKind::Polyline)
    }

    /// Whether it is drawn in one stroke, without snapping.
    pub fn is_freehand(self) -> bool {
        matches!(self, DrawingKind::Brush | DrawingKind::Highlighter)
    }

    /// Whether it is a planned trade.
    pub fn is_position(self) -> bool {
        matches!(self, DrawingKind::LongPosition | DrawingKind::ShortPosition)
    }

    /// The settings that apply, in style bar order.
    pub fn options(self) -> &'static [DrawingOption] {
        use DrawingKind as K;
        use DrawingOption::{Closed, Color, Extend, Fill, Labels, Levels, Line, Position, Text};
        match self {
            K::TrendLine => &[Color, Line, Extend],
            K::InfoLine | K::TrendAngle => &[Color, Line, Extend, Labels],
            K::Ray
            | K::ExtendedLine
            | K::HorizontalLine
            | K::HorizontalRay
            | K::VerticalLine
            | K::CrossLine
            | K::ArrowLine
            | K::Path
            | K::Curve
            | K::Brush => &[Color, Line],
            K::Highlighter => &[Color, Line],
            K::Polyline => &[Color, Line, Fill, Closed],
            K::Rectangle | K::ParallelChannel | K::FlatChannel => &[Color, Line, Fill, Extend],
            K::RotatedRectangle | K::Ellipse | K::Circle | K::Triangle | K::Arc => {
                &[Color, Line, Fill]
            }
            K::RegressionTrend => &[Color, Line, Fill, Extend, Levels, Labels],
            K::Pitchfork | K::SchiffPitchfork | K::ModifiedSchiffPitchfork | K::InsidePitchfork => {
                &[Color, Line, Fill, Levels]
            }
            K::FibRetracement | K::FibExtension | K::FibChannel => {
                &[Color, Line, Extend, Levels, Labels]
            }
            K::FibTimeZones | K::FibFan | K::FibCircles | K::GannBox | K::GannFan => {
                &[Color, Line, Levels, Labels]
            }
            K::LongPosition | K::ShortPosition => &[Labels, Position],
            K::Text => &[Color, Text],
            K::ArrowUp | K::ArrowDown | K::PriceLabel | K::Note => &[Color, Text],
            K::Callout => &[Color, Line, Fill, Text],
            K::DateRange | K::PriceRange | K::DatePriceRange => &[Color, Line, Fill, Labels],
            K::Xabcd | K::Abcd | K::HeadShoulders | K::ThreeDrives | K::TrianglePattern => {
                &[Color, Line, Fill, Labels]
            }
            K::ElliottImpulse | K::ElliottCorrection => &[Color, Line, Labels],
        }
    }

    /// Whether `opt` applies.
    pub fn has(self, opt: DrawingOption) -> bool {
        self.options().contains(&opt)
    }

    /// The levels of a drawing that has none of its own: values, colours and which are
    /// shown. Empty for kinds without levels.
    pub fn default_levels(self) -> Vec<FibLevel> {
        use DrawingKind as K;
        let levels = |shown: &[f64], hidden: &[f64]| {
            let mut all: Vec<FibLevel> = shown.iter().map(|&v| FibLevel::new(v)).collect();
            all.extend(hidden.iter().map(|&v| FibLevel {
                visible: false,
                ..FibLevel::new(v)
            }));
            all.sort_by(|a, b| a.value.total_cmp(&b.value));
            all
        };
        match self {
            K::FibRetracement => levels(
                &DEFAULT_FIB_LEVELS,
                &[-0.618, -0.272, 1.272, 1.618, 2.618, 3.618, 4.236],
            ),
            K::FibExtension => levels(
                &[0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0, 1.618, 2.618],
                &[1.272, 1.414, 2.0, 3.618, 4.236],
            ),
            K::FibChannel => levels(
                &[0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0, 1.618],
                &[-0.618, 2.618, 3.618, 4.236],
            ),
            K::FibTimeZones => levels(
                &[0.0, 1.0, 2.0, 3.0, 5.0, 8.0, 13.0, 21.0, 34.0, 55.0, 89.0],
                &[],
            ),
            K::FibFan => levels(&[0.0, 0.236, 0.382, 0.5, 0.618, 0.786, 1.0], &[]),
            K::FibCircles => levels(
                &[0.236, 0.382, 0.5, 0.618, 0.786, 1.0, 1.618],
                &[2.618, 3.618, 4.236],
            ),
            K::GannBox => levels(&[0.0, 0.25, 0.382, 0.5, 0.618, 0.75, 1.0], &[]),
            K::GannFan => levels(&[0.125, 0.25, 1.0 / 3.0, 0.5, 1.0, 2.0, 3.0, 4.0, 8.0], &[]),
            K::RegressionTrend => levels(&[-2.0, 2.0], &[-3.0, -1.0, 1.0, 3.0]),
            K::Pitchfork | K::SchiffPitchfork | K::ModifiedSchiffPitchfork | K::InsidePitchfork => {
                levels(&[0.5, 1.0], &[0.25, 0.382, 0.618, 0.75, 1.5, 2.0])
            }
            _ => Vec::new(),
        }
    }

    /// The style of a new drawing (rays extend right, extended lines both ways, notes get
    /// placeholder text, brushes are wider).
    pub fn default_style(self) -> DrawingStyle {
        let mut s = DrawingStyle::default();
        match self {
            DrawingKind::Ray => s.extend_right = true,
            DrawingKind::ExtendedLine => {
                s.extend_left = true;
                s.extend_right = true;
            }
            DrawingKind::Text | DrawingKind::Callout | DrawingKind::Note => {
                s.text = DEFAULT_NOTE_TEXT.to_owned();
            }
            DrawingKind::Brush => s.width = 2.0,
            DrawingKind::Highlighter => s.width = 16.0,
            _ => {}
        }
        s
    }

    /// The theme colour it has when `style.color` is not set: `"accent"`, `"up"` or
    /// `"down"`.
    pub fn default_color(self) -> &'static str {
        match self {
            DrawingKind::ArrowUp => "up",
            DrawingKind::ArrowDown => "down",
            _ => "accent",
        }
    }

    /// Opacity of the fill when `style.fill_color` is not set (a callout has the chart's
    /// background, everything else the drawing's colour).
    pub fn fill_alpha(self) -> f32 {
        use DrawingKind as K;
        match self {
            K::Callout => 1.0,
            K::ParallelChannel
            | K::FlatChannel
            | K::RegressionTrend
            | K::Pitchfork
            | K::SchiffPitchfork
            | K::ModifiedSchiffPitchfork
            | K::InsidePitchfork => 0.1,
            K::DateRange | K::PriceRange | K::DatePriceRange => 0.15,
            _ => super::geom::RECT_FILL_ALPHA,
        }
    }

    /// Whether `Shift` constrains a point to 45° steps around the one before it.
    pub(crate) fn angle_constrained(self) -> bool {
        use DrawingKind as K;
        matches!(
            self,
            K::TrendLine
                | K::Ray
                | K::ExtendedLine
                | K::ArrowLine
                | K::InfoLine
                | K::TrendAngle
                | K::ParallelChannel
                | K::FlatChannel
                | K::RotatedRectangle
                | K::FibRetracement
                | K::FibExtension
                | K::FibChannel
                | K::FibFan
                | K::GannFan
                | K::Path
                | K::Polyline
        )
    }
}

/// A drawing tool: a drawing kind, or a tool that leaves nothing to save.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolKind {
    /// Creates drawings of this kind.
    Draw(DrawingKind),
    /// Measures price, percent, bar and time differences between two points.
    Measure,
    /// Zooms to a box dragged on the chart.
    Zoom,
}

impl ToolKind {
    /// The wire name: a [`DrawingKind`] name, `"measure"` or `"zoom"`.
    pub fn as_str(self) -> &'static str {
        match self {
            ToolKind::Draw(k) => k.as_str(),
            ToolKind::Measure => "measure",
            ToolKind::Zoom => "zoom",
        }
    }

    /// Parses a wire name.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "measure" => Some(ToolKind::Measure),
            "zoom" => Some(ToolKind::Zoom),
            _ => DrawingKind::parse(s).map(ToolKind::Draw),
        }
    }

    /// Fewest and most clicks to finish.
    pub(crate) fn click_range(self) -> (usize, usize) {
        match self {
            ToolKind::Draw(k) => k.click_range(),
            ToolKind::Measure | ToolKind::Zoom => (2, 2),
        }
    }

    /// The kind it draws, if any.
    pub(crate) fn kind(self) -> Option<DrawingKind> {
        match self {
            ToolKind::Draw(k) => Some(k),
            ToolKind::Measure | ToolKind::Zoom => None,
        }
    }

    /// Whether points are placed exactly under the pointer, without snapping to bars.
    pub(crate) fn is_free(self) -> bool {
        self == ToolKind::Zoom || self.kind().is_some_and(DrawingKind::is_freehand)
    }
}
