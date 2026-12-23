//! Pine indicators on the chart: running scripts over the chart's bars and keeping their
//! outputs in a renderer-friendly, column-wise form.
//!
//! An [`Indicator`] owns a compiled [`Program`], its input values and a [`Runtime`]. The chart
//! keeps it in sync with its bars:
//!
//! - [`Chart::set_bars`](crate::Chart::set_bars) and
//!   [`Chart::prepend_bars`](crate::Chart::prepend_bars) recompute from the first bar
//!   (Pine state only moves forward, so older history means a full rerun);
//! - every bar except the latest runs as *confirmed* history, the latest runs as an
//!   unconfirmed realtime bar, so [`Chart::update_last_bar`](crate::Chart::update_last_bar)
//!   recalculates it through the runtime's non-committing path (no recompute per tick),
//!   [`Chart::update_bar`](crate::Chart::update_bar) with `closed` runs its closing
//!   update, and a newer bar first confirms the previous one if its close never came.
//!
//! Runtime errors stop the script at the failing bar and are kept as an
//! [`IndicatorError`]; values computed before it stay visible. Nothing here panics on bad
//! scripts or data.

use std::collections::BTreeMap;

use crate::requests::{RequestStore, SeriesKey, key_of, loading_text, merge_request};
use candela_model::Bar;
use candela_pine::drawing::Drawings;
use candela_pine::{
    ChartContext, DataRequest, Diagnostic, HostContext, InputKind, Limits, LineIndex, Lit,
    LogEvent, OutputKind, PlotInfo, Program, Runtime, ScriptInfo, ScriptOutput, compile,
};

/// Identifier of an indicator on a chart (unique for the chart's lifetime).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct IndicatorId(pub u32);

/// A host clock in milliseconds, used to bound how long a script may run.
pub type IndicatorClock = fn() -> f64;

/// Longest a full recalculation of one indicator may take when a clock is set (ms).
pub const RECOMPUTE_BUDGET_MS: f64 = 10_000.0;

/// A compile error or runtime error with its location in the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndicatorError {
    /// Human-readable message.
    pub message: String,
    /// 1-based line of the start of the span.
    pub line: u32,
    /// 1-based column (in characters) of the start of the span.
    pub column: u32,
    /// Byte offset of the start.
    pub start: u32,
    /// Byte offset of the end.
    pub end: u32,
    /// `bar_index` of the failing bar (runtime errors only).
    pub bar_index: Option<i64>,
}

impl IndicatorError {
    fn new(src: &str, index: &LineIndex, d: &Diagnostic, bar_index: Option<i64>) -> Self {
        let lc = index.line_col(src, d.span.start);
        Self {
            message: d.message.clone(),
            line: lc.line,
            column: lc.col,
            start: d.span.start,
            end: d.span.end,
            bar_index,
        }
    }
}

/// How a `plot()` is drawn (`plot.style_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlotStyle {
    /// Line that bridges `na` gaps.
    Line,
    /// Line broken by `na`.
    LineBr,
    /// Step line that bridges `na` gaps.
    StepLine,
    /// Step line with a diamond at every value.
    StepLineDiamond,
    /// Step line broken by `na`.
    StepLineBr,
    /// Thin vertical bars from the base value.
    Histogram,
    /// A `+` at every value.
    Cross,
    /// Line with the area down to the base value filled.
    Area,
    /// Area broken by `na`.
    AreaBr,
    /// Bars as wide as candles from the base value.
    Columns,
    /// A dot at every value.
    Circles,
}

impl PlotStyle {
    fn parse(s: &str) -> Self {
        match s {
            "linebr" => Self::LineBr,
            "stepline" => Self::StepLine,
            "stepline_diamond" => Self::StepLineDiamond,
            "steplinebr" => Self::StepLineBr,
            "histogram" => Self::Histogram,
            "cross" => Self::Cross,
            "area" => Self::Area,
            "areabr" => Self::AreaBr,
            "columns" => Self::Columns,
            "circles" => Self::Circles,
            _ => Self::Line,
        }
    }

    /// Whether the style is drawn from a base value (included in auto-scale).
    pub fn has_base(self) -> bool {
        matches!(
            self,
            Self::Histogram | Self::Columns | Self::Area | Self::AreaBr
        )
    }
}

/// Dash pattern of lines (`hline.style_*`, `plot.linestyle_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineStyle {
    /// Solid.
    Solid,
    /// Dashed.
    Dashed,
    /// Dotted.
    Dotted,
}

impl LineStyle {
    fn parse(s: &str, default: LineStyle) -> Self {
        match s {
            "solid" => Self::Solid,
            "dashed" => Self::Dashed,
            "dotted" => Self::Dotted,
            _ => default,
        }
    }
}

/// Where a shape or character is placed (`location.*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Location {
    /// Above the bar's high (top of the pane in indicator panes).
    AboveBar,
    /// Below the bar's low (bottom of the pane in indicator panes).
    BelowBar,
    /// Top of the pane.
    Top,
    /// Bottom of the pane.
    Bottom,
    /// At the series value.
    Absolute,
}

impl Location {
    fn parse(s: &str) -> Self {
        match s {
            "belowbar" => Self::BelowBar,
            "top" => Self::Top,
            "bottom" => Self::Bottom,
            "absolute" => Self::Absolute,
            _ => Self::AboveBar,
        }
    }
}

/// A `plotshape` shape (`shape.*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shape {
    /// Diagonal cross.
    XCross,
    /// Upright cross.
    Cross,
    /// Triangle pointing up.
    TriangleUp,
    /// Triangle pointing down.
    TriangleDown,
    /// Flag.
    Flag,
    /// Circle.
    Circle,
    /// Arrow pointing up.
    ArrowUp,
    /// Arrow pointing down.
    ArrowDown,
    /// Label box pointing up.
    LabelUp,
    /// Label box pointing down.
    LabelDown,
    /// Square.
    Square,
    /// Diamond.
    Diamond,
}

impl Shape {
    fn parse(s: &str) -> Self {
        match s {
            "cross" => Self::Cross,
            "triangleup" => Self::TriangleUp,
            "triangledown" => Self::TriangleDown,
            "flag" => Self::Flag,
            "circle" => Self::Circle,
            "arrowup" => Self::ArrowUp,
            "arrowdown" => Self::ArrowDown,
            "labelup" => Self::LabelUp,
            "labeldown" => Self::LabelDown,
            "square" => Self::Square,
            "diamond" => Self::Diamond,
            _ => Self::XCross,
        }
    }
}

/// Size of a shape or character (`size.*`), in logical pixels.
fn shape_size(s: &str) -> f64 {
    match s {
        "tiny" => 6.0,
        "normal" => 14.0,
        "large" => 20.0,
        "huge" => 28.0,
        _ => 10.0, // auto, small
    }
}

/// Where an output is shown (`display = display.*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Display {
    /// Drawn in the pane.
    pub pane: bool,
    /// Value shown in the status line.
    pub status_line: bool,
    /// Value label on the price axis.
    pub price_scale: bool,
}

impl Display {
    /// `display.*` bit flags (Pine v6: `display.pane` = 1, `data_window` = 2,
    /// `status_line` = 4, `price_scale` = 8, `all` = every bit); `None` = `display.all`.
    fn from_flags(flags: Option<i64>) -> Self {
        let f = flags.unwrap_or(candela_pine::DISPLAY_ALL);
        Self {
            pane: f & candela_pine::DISPLAY_PANE != 0,
            status_line: f & candela_pine::DISPLAY_STATUS_LINE != 0,
            price_scale: f & candela_pine::DISPLAY_PRICE_SCALE != 0,
        }
    }
}

/// Decoded, kind-specific description of one output.
#[derive(Debug, Clone, PartialEq)]
pub enum OutputSpec {
    /// `plot()`.
    Plot {
        /// Style.
        style: PlotStyle,
        /// Line width in logical px.
        linewidth: f64,
        /// Base value of histograms, columns and areas.
        histbase: f64,
    },
    /// `plotshape()`.
    Shape {
        /// The shape.
        shape: Shape,
        /// Placement.
        location: Location,
        /// Size in logical px.
        size: f64,
        /// Text next to the shape.
        text: String,
    },
    /// `plotchar()`.
    Char {
        /// The character (or short string).
        ch: String,
        /// Placement.
        location: Location,
        /// Size in logical px.
        size: f64,
        /// Text next to the character.
        text: String,
    },
    /// `plotarrow()`.
    Arrow {
        /// Shortest arrow (logical px).
        minheight: f64,
        /// Longest arrow (logical px).
        maxheight: f64,
    },
    /// `plotcandle()`.
    Candle,
    /// `plotbar()`.
    Bar,
    /// `hline()`.
    Hline {
        /// Dash pattern.
        linestyle: LineStyle,
        /// Width in logical px.
        linewidth: f64,
    },
    /// `fill()` between two plots or two hlines (output ids).
    Fill {
        /// First output id.
        a: u32,
        /// Second output id.
        b: u32,
        /// Whether both are hlines.
        hlines: bool,
        /// Whether the colour is a vertical gradient: per bar the values `[top_value,
        /// bottom_value]` and the colours `[top_color, bottom_color]`.
        gradient: bool,
    },
    /// `bgcolor()`.
    Bgcolor,
    /// `barcolor()`.
    Barcolor,
}

/// Static description of one output, decoded from its Pine arguments.
#[derive(Debug, Clone, PartialEq)]
pub struct OutputDesc {
    /// Output id (index into [`Indicator::data`]).
    pub id: u32,
    /// `title`.
    pub title: String,
    /// Where it is shown.
    pub display: Display,
    /// Shift in bars (`offset`).
    pub offset: i64,
    /// Only the last N bars are drawn (`show_last`).
    pub show_last: Option<usize>,
    /// Kind-specific details.
    pub spec: OutputSpec,
}

fn prop<'a>(p: &'a PlotInfo, name: &str) -> Option<&'a Lit> {
    p.props.iter().find(|q| q.name == name).map(|q| &q.value)
}

fn prop_str<'a>(p: &'a PlotInfo, name: &str) -> &'a str {
    match prop(p, name) {
        Some(Lit::Str(s)) => s,
        _ => "",
    }
}

fn prop_f64(p: &PlotInfo, name: &str) -> Option<f64> {
    match prop(p, name) {
        Some(Lit::Int(i)) => Some(*i as f64),
        Some(Lit::Float(f)) if f.is_finite() => Some(*f),
        _ => None,
    }
}

impl OutputDesc {
    /// Decodes a Pine output description (props resolved by [`Runtime::plots`]).
    pub fn from_plot(p: &PlotInfo) -> Self {
        let width = |name| prop_f64(p, name).unwrap_or(1.0).clamp(1.0, 10.0);
        let spec = match p.kind {
            OutputKind::Plot => OutputSpec::Plot {
                style: PlotStyle::parse(prop_str(p, "style")),
                linewidth: width("linewidth"),
                histbase: prop_f64(p, "histbase").unwrap_or(0.0),
            },
            OutputKind::Shape => OutputSpec::Shape {
                shape: Shape::parse(prop_str(p, "style")),
                location: Location::parse(prop_str(p, "location")),
                size: shape_size(prop_str(p, "size")),
                text: prop_str(p, "text").to_owned(),
            },
            OutputKind::Char => OutputSpec::Char {
                ch: match prop_str(p, "char") {
                    "" => "★".to_owned(),
                    c => c.to_owned(),
                },
                location: Location::parse(prop_str(p, "location")),
                size: shape_size(prop_str(p, "size")),
                text: prop_str(p, "text").to_owned(),
            },
            OutputKind::Arrow => OutputSpec::Arrow {
                minheight: prop_f64(p, "minheight").unwrap_or(5.0).max(1.0),
                maxheight: prop_f64(p, "maxheight").unwrap_or(100.0).max(1.0),
            },
            OutputKind::Candle => OutputSpec::Candle,
            OutputKind::Bar => OutputSpec::Bar,
            OutputKind::Hline => OutputSpec::Hline {
                linestyle: LineStyle::parse(prop_str(p, "linestyle"), LineStyle::Dashed),
                linewidth: width("linewidth"),
            },
            OutputKind::Fill => {
                let id = |n: &str| match prop(p, n) {
                    Some(Lit::Int(i)) => u32::try_from(*i).ok(),
                    _ => None,
                };
                let hlines = id("hline1").is_some();
                let (a, b) = if hlines {
                    (id("hline1"), id("hline2"))
                } else {
                    (id("plot1"), id("plot2"))
                };
                OutputSpec::Fill {
                    a: a.unwrap_or(u32::MAX),
                    b: b.unwrap_or(u32::MAX),
                    hlines,
                    gradient: p.is_gradient(),
                }
            }
            OutputKind::Bgcolor => OutputSpec::Bgcolor,
            OutputKind::Barcolor => OutputSpec::Barcolor,
        };
        let show_last = prop_f64(p, "show_last")
            .filter(|n| *n >= 0.0)
            .map(|n| n as usize);
        Self {
            id: p.id,
            title: p.title().to_owned(),
            display: Display::from_flags(prop_f64(p, "display").map(|f| f as i64)),
            offset: prop_f64(p, "offset")
                .unwrap_or(0.0)
                .clamp(-10_000.0, 10_000.0) as i64,
            show_last,
            spec,
        }
    }
}

/// Values of one output, column-wise: `values[component][bar]`, `colors[component][bar]`.
/// Colours are `0xRRGGBBAA`; `0` means `na` (nothing drawn, same as fully transparent).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OutputData {
    /// Series values per component (see [`OutputKind`]); `NaN` is `na`.
    pub values: Vec<Vec<f64>>,
    /// Colours per component.
    pub colors: Vec<Vec<u32>>,
}

impl OutputData {
    /// Value of component `c` at bar `i` (`NaN` when missing).
    pub fn value(&self, c: usize, i: usize) -> f64 {
        self.values
            .get(c)
            .and_then(|v| v.get(i))
            .copied()
            .unwrap_or(f64::NAN)
    }

    /// Colour of component `c` at bar `i` (`0` = `na`).
    pub fn color(&self, c: usize, i: usize) -> u32 {
        self.colors
            .get(c)
            .and_then(|v| v.get(i))
            .copied()
            .unwrap_or(0)
    }

    fn clear(&mut self) {
        self.values.iter_mut().for_each(Vec::clear);
        self.colors.iter_mut().for_each(Vec::clear);
    }

    fn write(&mut self, i: usize, values: &[f64], colors: &[Option<u32>]) {
        if self.values.len() < values.len() {
            self.values.resize_with(values.len(), Vec::new);
        }
        if self.colors.len() < colors.len() {
            self.colors.resize_with(colors.len(), Vec::new);
        }
        for (dst, v) in self.values.iter_mut().zip(values) {
            put(dst, i, *v, f64::NAN);
        }
        for (dst, c) in self.colors.iter_mut().zip(colors) {
            // Transparent black is not `na`: a gradient still ends in it.
            const TRANSPARENT: u32 = 0x0101_0100;
            let c = c.map_or(0, |c| if c == 0 { TRANSPARENT } else { c });
            put(dst, i, c, 0);
        }
    }

    fn insert_front(&mut self, n: usize) {
        for v in &mut self.values {
            v.splice(0..0, std::iter::repeat_n(f64::NAN, n));
        }
        for c in &mut self.colors {
            c.splice(0..0, std::iter::repeat_n(0, n));
        }
    }
}

fn put<T: Copy>(dst: &mut Vec<T>, i: usize, v: T, fill: T) {
    if i < dst.len() {
        dst[i] = v;
    } else {
        dst.resize(i, fill);
        dst.push(v);
    }
}

/// What changed in the chart's bars since the last sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BarsChange {
    /// Everything (new series or older history prepended).
    All,
    /// The latest bar was updated in place; `closed`: its final update.
    Last { closed: bool },
    /// One bar was appended; `closed`: it is already final.
    Appended { closed: bool },
}

/// One indicator on the chart.
pub struct Indicator {
    id: IndicatorId,
    source: String,
    lines: LineIndex,
    program: Program,
    inputs: BTreeMap<u32, Lit>,
    visible: bool,
    runtime: Option<Runtime>,
    outputs: Vec<OutputDesc>,
    input_values: Vec<Lit>,
    data: Vec<OutputData>,
    /// Bars with results (a prefix of the chart's bars).
    len: usize,
    error: Option<IndicatorError>,
    /// `log.*()` messages of confirmed bars (oldest dropped past [`MAX_LOGS`]).
    logs: std::collections::VecDeque<LogEvent>,
    /// `log.*()` messages of the latest unconfirmed update (replaced on every tick).
    live_logs: Vec<LogEvent>,
    /// Pine drawing objects after the last update (`line.new`, `label.new`, ...).
    drawings: Drawings,
    /// [`Runtime::drawings_revision`] that `drawings` was taken at.
    drawings_rev: Option<u64>,
    /// Series the script requests (`request.security`), as far as known.
    requests: Vec<DataRequest>,
    /// Requested series that are not loaded yet: the script waits for them.
    waiting: Vec<DataRequest>,
}

/// Most `log.*()` messages kept per indicator.
pub const MAX_LOGS: usize = 1000;

impl std::fmt::Debug for Indicator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Indicator")
            .field("id", &self.id)
            .field("title", &self.info().title)
            .field("len", &self.len)
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

/// Compiles `source`, turning diagnostics into [`IndicatorError`]s.
pub fn compile_indicator(source: &str) -> Result<Program, Vec<IndicatorError>> {
    compile(source).map_err(|diags| {
        let lines = LineIndex::new(source);
        diags
            .iter()
            .map(|d| IndicatorError::new(source, &lines, d, None))
            .collect()
    })
}

impl Indicator {
    pub(crate) fn new(
        id: IndicatorId,
        source: &str,
        program: Program,
        inputs: BTreeMap<u32, Lit>,
    ) -> Self {
        let outputs = program
            .info()
            .plots
            .iter()
            .map(OutputDesc::from_plot)
            .collect();
        let n = program.info().plots.len();
        Self {
            id,
            source: source.to_owned(),
            lines: LineIndex::new(source),
            program,
            inputs,
            visible: true,
            runtime: None,
            outputs,
            input_values: Vec::new(),
            data: vec![OutputData::default(); n],
            len: 0,
            error: None,
            logs: std::collections::VecDeque::new(),
            live_logs: Vec::new(),
            drawings: Drawings::default(),
            drawings_rev: None,
            requests: Vec::new(),
            waiting: Vec::new(),
        }
    }

    /// Series the script requests with `request.security` / `request.security_lower_tf`
    /// (found by a dry run, plus any found while running). Keep these loaded and live.
    pub fn requests(&self) -> &[DataRequest] {
        &self.requests
    }

    /// Requested series that are not loaded yet; the script runs once they are pushed.
    pub fn pending_requests(&self) -> &[DataRequest] {
        &self.waiting
    }

    /// Status-line text while the script waits for requested data
    /// (`Loading BINANCE:ETHUSDT (1D)…`).
    pub fn loading(&self) -> Option<String> {
        loading_text(&self.waiting)
    }

    /// Whether the script uses (or waits for) a requested series.
    pub(crate) fn uses_series(&self, key: &SeriesKey) -> bool {
        self.requests
            .iter()
            .chain(&self.waiting)
            .any(|r| r.symbol == key.0 && r.timeframe == key.1)
    }

    /// A live update of a requested series: passes it to the runtime and recalculates the
    /// latest chart bar (unconfirmed, unless its close already ran) so the change shows
    /// without waiting for a chart tick.
    pub(crate) fn request_bar_updated(
        &mut self,
        key: &SeriesKey,
        bar: &Bar,
        confirmed: bool,
        bars: &[Bar],
    ) {
        let Some(rt) = self.runtime.as_mut() else {
            return;
        };
        rt.update_request_bar(&key.0, &key.1, bar, confirmed);
        let n = bars.len();
        // A last bar whose close already ran keeps its value (closed bars never rerun).
        let last_open = rt.bar_count() < n as i64;
        if n > 0 && last_open && self.len + 1 >= n {
            self.step(bars, n - 1, false);
            self.refresh_drawings();
        }
    }

    /// The indicator's id.
    pub fn id(&self) -> IndicatorId {
        self.id
    }

    /// Script metadata (title, overlay, inputs, outputs).
    pub fn info(&self) -> &ScriptInfo {
        self.program.info()
    }

    /// The Pine source.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Input values given by the host (missing ones use the defaults).
    pub fn inputs(&self) -> &BTreeMap<u32, Lit> {
        &self.inputs
    }

    /// Effective input values (host values or defaults), by input id.
    pub fn input_values(&self) -> &[Lit] {
        &self.input_values
    }

    /// Whether the indicator is drawn.
    pub fn visible(&self) -> bool {
        self.visible
    }

    /// Whether it draws on the price pane (`indicator(overlay = true)`).
    pub fn overlay(&self) -> bool {
        self.info().overlay
    }

    /// Decoded output descriptions, indexed by output id.
    pub fn outputs(&self) -> &[OutputDesc] {
        &self.outputs
    }

    /// Output values, indexed by output id, then column-wise by bar index.
    pub fn data(&self) -> &[OutputData] {
        &self.data
    }

    /// Number of bars with results.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether no bar has results.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The runtime error that stopped the script, if any.
    pub fn error(&self) -> Option<&IndicatorError> {
        self.error.as_ref()
    }

    /// `log.*()` messages, oldest first: confirmed bars (at most [`MAX_LOGS`]),
    /// then the latest unconfirmed update of the live bar.
    pub fn logs(&self) -> impl Iterator<Item = &LogEvent> {
        self.logs.iter().chain(&self.live_logs)
    }

    /// Line index of [`Indicator::source`].
    pub fn line_index(&self) -> &LineIndex {
        &self.lines
    }

    /// Short status line text for the inputs, e.g. `14 close`: numbers, strings and
    /// sources whose `display` includes the status line; booleans and colours are left out.
    pub fn inputs_summary(&self) -> String {
        let mut parts = Vec::new();
        for (def, v) in self.info().inputs.iter().zip(&self.input_values) {
            let display = def
                .props
                .iter()
                .find(|p| p.name == "display")
                .and_then(|p| match &p.value {
                    Lit::Int(i) => Some(*i),
                    _ => None,
                });
            if !Display::from_flags(display).status_line {
                continue;
            }
            match (def.kind, v) {
                (InputKind::Bool | InputKind::Color, _) => {}
                (_, Lit::Int(i)) => parts.push(i.to_string()),
                (_, Lit::Float(f)) => parts.push(trim_float(*f)),
                (_, Lit::Str(s)) if !s.is_empty() => parts.push(s.clone()),
                _ => {}
            }
        }
        parts.join(" ")
    }

    pub(crate) fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    pub(crate) fn set_inputs(&mut self, inputs: BTreeMap<u32, Lit>) {
        self.inputs = inputs;
    }

    /// Value range of everything drawn in the pane for bars `from..=to` (chart indices).
    pub(crate) fn value_range(&self, from: usize, to: usize) -> Option<(f64, f64)> {
        if !self.visible {
            return None;
        }
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        let mut add = |v: f64| {
            if v.is_finite() {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        };
        for (desc, data) in self.outputs.iter().zip(&self.data) {
            if !desc.display.pane {
                continue;
            }
            let comps: &[usize] = match &desc.spec {
                OutputSpec::Plot { .. } | OutputSpec::Hline { .. } => &[0],
                OutputSpec::Shape { location, .. } | OutputSpec::Char { location, .. }
                    if *location == Location::Absolute =>
                {
                    &[0]
                }
                OutputSpec::Candle | OutputSpec::Bar => &[1, 2],
                _ => continue,
            };
            if let OutputSpec::Hline { .. } = desc.spec {
                if self.len > 0 {
                    add(data.value(0, self.len - 1));
                }
                continue;
            }
            let mut any = false;
            for i in from..=to {
                let Some(j) = self.data_index(desc, i) else {
                    continue;
                };
                for &c in comps {
                    let v = data.value(c, j);
                    any |= v.is_finite();
                    add(v);
                }
            }
            if any
                && let OutputSpec::Plot {
                    style, histbase, ..
                } = desc.spec
                && style.has_base()
            {
                add(histbase);
            }
        }
        (lo <= hi).then_some((lo, hi))
    }

    /// Data index drawn at chart bar `i` for `desc` (applies `offset` and `show_last`).
    pub(crate) fn data_index(&self, desc: &OutputDesc, i: usize) -> Option<usize> {
        let j = i as i64 - desc.offset;
        if j < 0 || j >= self.len as i64 {
            return None;
        }
        let j = j as usize;
        if let Some(n) = desc.show_last
            && j + n < self.len
        {
            return None;
        }
        Some(j)
    }

    /// Pine drawing objects (`line`, `label`, `box`, `table`, `polyline`, `linefill`) that
    /// exist after the last update. After a runtime error: the objects up to that bar.
    pub fn drawings(&self) -> &Drawings {
        &self.drawings
    }

    /// Brings the results in line with `bars` after `change` (no requested data).
    #[cfg(test)]
    pub(crate) fn sync(
        &mut self,
        bars: &[Bar],
        change: BarsChange,
        host: &HostContext,
        chart: &ChartContext,
        clock: Option<IndicatorClock>,
    ) {
        static NONE: RequestStore = RequestStore::new();
        self.sync_with(bars, change, host, chart, clock, &NONE);
    }

    /// Brings the results in line with `bars` after `change`; `requests` holds the data
    /// pushed for `request.*` calls.
    pub(crate) fn sync_with(
        &mut self,
        bars: &[Bar],
        change: BarsChange,
        host: &HostContext,
        chart: &ChartContext,
        clock: Option<IndicatorClock>,
        requests: &RequestStore,
    ) {
        self.sync_bars(bars, change, host, chart, clock, requests);
        self.refresh_drawings();
    }

    /// Takes a new snapshot of the drawing objects if the runtime changed them. Snapshots
    /// are taken once per sync, not per bar, so a full recompute copies them only once.
    fn refresh_drawings(&mut self) {
        if let Some(rt) = &self.runtime {
            let rev = rt.drawings_revision();
            if self.drawings_rev != Some(rev) {
                self.drawings = rt.drawings();
                self.drawings_rev = Some(rev);
            }
        }
    }

    fn sync_bars(
        &mut self,
        bars: &[Bar],
        change: BarsChange,
        host: &HostContext,
        chart: &ChartContext,
        clock: Option<IndicatorClock>,
        requests: &RequestStore,
    ) {
        match change {
            BarsChange::All => self.recompute(bars, host, chart, clock, requests),
            BarsChange::Last { .. } | BarsChange::Appended { .. } if self.runtime.is_none() => {
                if self.error.is_none() && self.waiting.is_empty() {
                    self.recompute(bars, host, chart, clock, requests);
                }
            }
            BarsChange::Last { closed } => {
                self.set_now(clock, chart.now);
                let n = bars.len();
                if n > 0 && self.len + 1 >= n {
                    self.step(bars, n - 1, closed);
                }
            }
            BarsChange::Appended { closed } => {
                self.set_now(clock, chart.now);
                let n = bars.len();
                // The previous bar is confirmed first, unless its close already was.
                let confirmed = self.runtime.as_ref().map_or(0, |rt| rt.bar_count());
                if n >= 2 && self.len + 1 >= n {
                    if confirmed >= n as i64 - 1 || self.step(bars, n - 2, true) {
                        self.step(bars, n - 1, closed);
                    }
                } else if n == 1 {
                    self.step(bars, 0, closed);
                }
            }
        }
    }

    /// Prepares for `n` bars inserted before the existing ones. The caller then runs a full
    /// recompute; shifting the old values keeps them on the right bars until it finishes.
    pub(crate) fn bars_prepended(&mut self, n: usize) {
        for d in &mut self.data {
            d.insert_front(n);
        }
        self.len += n;
    }

    fn recompute(
        &mut self,
        bars: &[Bar],
        host: &HostContext,
        chart: &ChartContext,
        clock: Option<IndicatorClock>,
        requests: &RequestStore,
    ) {
        let mut host = host.clone();
        host.inputs = self.inputs.clone();
        let mut rt = Runtime::new(self.program.clone(), host, Limits::default());
        rt.set_chart_context(ChartContext {
            last_bar_index: bars.len().checked_sub(1).map(|i| i as i64),
            last_bar_time: bars.last().map(|b| b.time),
            // The chart's last bar is live (it runs unconfirmed).
            last_bar_realtime: true,
            ..chart.clone()
        });
        self.logs.clear();
        self.live_logs.clear();
        if let Some(c) = clock {
            rt.set_clock(Box::new(c));
        }
        self.input_values = rt.input_values();
        requests.load_into(&mut rt);
        self.requests = rt.requests();
        self.waiting = self
            .requests
            .iter()
            .filter(|r| !requests.has(&key_of(r)))
            .cloned()
            .collect();
        self.drawings = Drawings::default();
        self.drawings_rev = None;
        self.error = None;
        self.len = 0;
        self.data.iter_mut().for_each(OutputData::clear);
        if !self.waiting.is_empty() {
            // Runs once the host pushed the data (`Chart::set_request_bars`).
            self.runtime = None;
            return;
        }
        self.runtime = Some(rt);
        // History sees the time of the (re)calculation, live updates their own.
        self.set_now(clock, chart.now);
        let start = clock.map(|c| c());
        let last = bars.len().saturating_sub(1);
        for (i, _) in bars.iter().enumerate() {
            if !self.step(bars, i, i < last) {
                break;
            }
            if let (Some(c), Some(t0)) = (clock, start)
                && i % 64 == 63
                && c() - t0 > RECOMPUTE_BUDGET_MS
            {
                self.fail(format!(
                    "calculation stopped: the script took longer than {} s",
                    RECOMPUTE_BUDGET_MS / 1000.0
                ));
                break;
            }
        }
        if let Some(rt) = self.runtime.as_mut() {
            self.outputs = rt.plots().iter().map(OutputDesc::from_plot).collect();
            self.requests = rt.requests();
        }
    }

    /// `timenow` for the next updates: the time of a replay, else the clock's time (UTC
    /// ms). Without a clock scripts see the bar's time.
    fn set_now(&mut self, clock: Option<IndicatorClock>, replay: Option<i64>) {
        let now = replay.or_else(|| clock.map(|c| c() as i64));
        if let (Some(rt), Some(now)) = (self.runtime.as_mut(), now) {
            let mut ctx = rt.chart_context().clone();
            ctx.now = Some(now);
            rt.set_chart_context(ctx);
        }
    }

    /// Runs bar `i`; returns `false` (and records the error) when the script failed.
    fn step(&mut self, bars: &[Bar], i: usize, confirmed: bool) -> bool {
        if self.error.is_some() {
            return false;
        }
        let Some(rt) = self.runtime.as_mut() else {
            return false;
        };
        let last = bars.len() as i64 - 1;
        if rt.chart_context().last_bar_index.is_some_and(|l| l < last) {
            let mut c = rt.chart_context().clone();
            c.last_bar_index = Some(last);
            c.last_bar_time = bars.last().map(|b| b.time);
            rt.set_chart_context(c);
        }
        match rt.update(&bars[i], confirmed) {
            Ok(mut out) => {
                self.write(i, &out);
                if confirmed {
                    self.live_logs.clear();
                    self.logs.extend(out.logs.drain(..));
                    while self.logs.len() > MAX_LOGS {
                        self.logs.pop_front();
                    }
                } else {
                    self.live_logs = std::mem::take(&mut out.logs);
                }
                true
            }
            Err(e) => {
                let missing = rt.missing_requests();
                if !missing.is_empty() {
                    // A request only reached on some bars: wait for its data, then rerun.
                    for r in &missing {
                        merge_request(&mut self.requests, r);
                    }
                    self.waiting = missing;
                    self.refresh_drawings();
                    self.runtime = None;
                    return false;
                }
                let d = Diagnostic {
                    span: e.span,
                    message: e.message,
                };
                self.error = Some(IndicatorError::new(
                    &self.source,
                    &self.lines,
                    &d,
                    Some(e.bar_index),
                ));
                self.refresh_drawings();
                self.runtime = None;
                false
            }
        }
    }

    fn fail(&mut self, message: String) {
        self.error = Some(IndicatorError {
            message,
            line: 1,
            column: 1,
            start: 0,
            end: 0,
            bar_index: None,
        });
        self.refresh_drawings();
        self.runtime = None;
    }

    fn write(&mut self, i: usize, out: &ScriptOutput) {
        for (data, p) in self.data.iter_mut().zip(&out.plots) {
            data.write(i, &p.values, &p.colors);
        }
        self.len = self.len.max(i + 1);
    }
}

/// `2.0` -> `2`, `0.25` -> `0.25`, at most 4 decimals.
fn trim_float(f: f64) -> String {
    let s = format!("{f:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".to_owned()
    } else {
        s.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::tests::sample_bars;

    fn indicator(src: &str) -> Indicator {
        let program = compile_indicator(src).unwrap();
        Indicator::new(IndicatorId(1), src, program, BTreeMap::new())
    }

    const SMA: &str = "//@version=6\nindicator(\"t\", overlay = true)\nlen = input.int(3, \"Len\")\nplot(ta.sma(close, len), \"S\", color = close > open ? color.green : color.red, linewidth = 2)\n";

    #[test]
    fn recompute_and_realtime_updates_match_batch() {
        let bars = sample_bars(50);
        let host = HostContext::default();
        let mut ind = indicator(SMA);
        ind.sync(
            &bars,
            BarsChange::All,
            &host,
            &ChartContext::default(),
            None,
        );
        assert_eq!(ind.len(), 50);
        assert!(ind.error().is_none());
        let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
        let expected = candela_ta::sma(&closes, 3);
        for (i, e) in expected.iter().enumerate() {
            let v = ind.data()[0].value(0, i);
            assert!(e.is_nan() && v.is_nan() || (v - e).abs() < 1e-12, "{i}");
        }
        assert_eq!(ind.data()[0].color(0, 10) & 0xFF, 0xFF);
        match ind.outputs()[0].spec {
            OutputSpec::Plot { linewidth, .. } => assert_eq!(linewidth, 2.0),
            ref s => panic!("{s:?}"),
        }

        // Realtime: update the last bar, then append a new one.
        let mut live = bars.clone();
        live[49].close += 5.0;
        ind.sync(
            &live,
            BarsChange::Last { closed: false },
            &host,
            &ChartContext::default(),
            None,
        );
        let mut b = live[49];
        b.time += 3_600_000;
        b.close = 90.0;
        live.push(b);
        ind.sync(
            &live,
            BarsChange::Appended { closed: false },
            &host,
            &ChartContext::default(),
            None,
        );
        let closes: Vec<f64> = live.iter().map(|b| b.close).collect();
        let expected = candela_ta::sma(&closes, 3);
        assert_eq!(ind.len(), 51);
        for (i, e) in expected.iter().enumerate().skip(45) {
            assert!((ind.data()[0].value(0, i) - e).abs() < 1e-12, "{i}");
        }
    }

    #[test]
    fn live_feed_ticks_close_and_new_bars() {
        // flags: isconfirmed 1, isrealtime 2, isnew 4; plus a varip tick counter and an SMA.
        let src = "//@version=6\nindicator(\"f\")\nvarip int ticks = 0\nticks += 1\nplot((barstate.isconfirmed ? 1 : 0) + (barstate.isrealtime ? 2 : 0) + (barstate.isnew ? 4 : 0))\nplot(ticks)\nplot(ta.sma(close, 3))\n";
        let host = HostContext::default();
        let chart = ChartContext::default();
        let mut ind = indicator(src);
        let mut bars = sample_bars(10);
        ind.sync(&bars, BarsChange::All, &host, &chart, None);
        // History: confirmed, new; the last bar runs as the forming realtime bar.
        assert_eq!(ind.data()[0].value(0, 8), 5.0);
        assert_eq!(ind.data()[0].value(0, 9), 6.0);
        let tick = |ind: &mut Indicator, bars: &[Bar], closed: bool| {
            ind.sync(bars, BarsChange::Last { closed }, &host, &chart, None);
        };
        bars[9].close += 1.0;
        tick(&mut ind, &bars, false);
        assert_eq!(ind.data()[0].value(0, 9), 2.0, "a further tick: not new");
        tick(&mut ind, &bars, true);
        assert_eq!(
            ind.data()[0].value(0, 9),
            3.0,
            "the close is confirmed, realtime"
        );
        assert_eq!(
            ind.data()[1].value(0, 9),
            12.0,
            "10 bars + 2 updates of the last"
        );
        // A new bar after an explicit close is not confirmed twice.
        let mut b = bars[9];
        b.time += 3_600_000;
        b.close = 90.0;
        bars.push(b);
        ind.sync(
            &bars,
            BarsChange::Appended { closed: false },
            &host,
            &chart,
            None,
        );
        assert!(ind.error().is_none(), "{:?}", ind.error());
        assert_eq!(ind.data()[0].value(0, 10), 6.0);
        assert_eq!(ind.data()[1].value(0, 10), 13.0);
        // A bar whose close never came is confirmed by the next one.
        let mut c = b;
        c.time += 3_600_000;
        c.close = 80.0;
        bars.push(c);
        ind.sync(
            &bars,
            BarsChange::Appended { closed: true },
            &host,
            &chart,
            None,
        );
        assert_eq!(ind.data()[0].value(0, 10), 3.0, "implicitly confirmed");
        assert_eq!(
            ind.data()[0].value(0, 11),
            7.0,
            "closed on its first update"
        );
        let closes: Vec<f64> = bars.iter().map(|b| b.close).collect();
        let sma = candela_ta::sma(&closes, 3);
        for (i, want) in sma.iter().enumerate().skip(2) {
            assert!((ind.data()[2].value(0, i) - want).abs() < 1e-12, "{i}");
        }
    }

    #[test]
    fn timenow_follows_the_clock() {
        fn clock() -> f64 {
            1_800_000_000_123.0
        }
        let src = "//@version=6\nindicator(\"n\")\nplot(timenow)\n";
        let host = HostContext::default();
        let chart = ChartContext::default();
        let mut ind = indicator(src);
        let bars = sample_bars(5);
        ind.sync(&bars, BarsChange::All, &host, &chart, Some(clock));
        assert_eq!(ind.data()[0].value(0, 0), 1_800_000_000_123.0);
        assert_eq!(ind.data()[0].value(0, 4), 1_800_000_000_123.0);
        let mut plain = indicator(src);
        plain.sync(&bars, BarsChange::All, &host, &chart, None);
        assert_eq!(plain.data()[0].value(0, 4), bars[4].time as f64);
    }

    #[test]
    fn scripts_see_the_last_bar_and_log_per_bar() {
        let src = "//@version=6\nindicator(\"l\")\nif barstate.islast\n    log.info(\"last {0}\", last_bar_index)\nplot(last_bar_index - bar_index)\n";
        let mut ind = indicator(src);
        let host = HostContext::default();
        let chart = ChartContext::default();
        ind.sync(&sample_bars(20), BarsChange::All, &host, &chart, None);
        assert!(ind.error().is_none(), "{:?}", ind.error());
        assert_eq!(ind.data()[0].value(0, 0), 19.0);
        assert_eq!(ind.data()[0].value(0, 19), 0.0);
        let logs: Vec<_> = ind.logs().map(|l| l.message.clone()).collect();
        assert_eq!(logs, ["last 19"]);
        // a new bar: the previous one is confirmed, the live one logs again
        ind.sync(
            &sample_bars(21),
            BarsChange::Appended { closed: false },
            &host,
            &chart,
            None,
        );
        assert_eq!(ind.data()[0].value(0, 20), 0.0);
        let logs: Vec<_> = ind.logs().map(|l| l.message.clone()).collect();
        assert_eq!(logs, ["last 20"]);
    }

    #[test]
    fn runtime_error_is_kept_with_location() {
        let src =
            "//@version=6\nindicator(\"e\")\nx = close[bar_index > 5 ? 100000 : 0]\nplot(x)\n";
        let mut ind = indicator(src);
        ind.sync(
            &sample_bars(20),
            BarsChange::All,
            &HostContext::default(),
            &ChartContext::default(),
            None,
        );
        let e = ind.error().unwrap();
        assert_eq!(e.line, 3);
        assert_eq!(e.bar_index, Some(6));
        assert_eq!(ind.len(), 6, "values before the error stay");
        // further updates are ignored, not panics
        ind.sync(
            &sample_bars(21),
            BarsChange::Appended { closed: false },
            &HostContext::default(),
            &ChartContext::default(),
            None,
        );
        assert_eq!(ind.len(), 6);
    }

    #[test]
    fn compile_errors_have_positions() {
        let errs = compile_indicator("//@version=6\nindicator(\"x\")\nplot(foo)\n").unwrap_err();
        assert_eq!(errs[0].line, 3);
        assert_eq!(errs[0].column, 6);
        assert_eq!(
            errs[0].start as usize,
            "//@version=6\nindicator(\"x\")\nplot(".len()
        );
    }

    #[test]
    fn inputs_summary_and_value_range() {
        let src = "//@version=6\nindicator(\"r\")\nlen = input.int(14, \"Length\")\nsrc = input.source(close, \"Source\")\nm = input.float(2.5, \"Mult\")\nb = input.bool(true, \"Show\")\nplot(ta.sma(src, len) * m, style = plot.style_columns, histbase = -1)\nhline(1000)\n";
        let mut ind = indicator(src);
        ind.sync(
            &sample_bars(40),
            BarsChange::All,
            &HostContext::default(),
            &ChartContext::default(),
            None,
        );
        assert_eq!(ind.inputs_summary(), "14 close 2.5");
        let (lo, hi) = ind.value_range(0, 39).unwrap();
        assert_eq!(lo, -1.0, "histbase is part of the range");
        assert_eq!(hi, 1000.0, "hlines are part of the range");
        ind.set_visible(false);
        assert!(ind.value_range(0, 39).is_none());
    }

    #[test]
    fn offset_and_show_last() {
        let src = "//@version=6\nindicator(\"o\")\nplot(close, offset = 2, show_last = 5)\n";
        let mut ind = indicator(src);
        ind.sync(
            &sample_bars(20),
            BarsChange::All,
            &HostContext::default(),
            &ChartContext::default(),
            None,
        );
        let d = ind.outputs()[0].clone();
        assert_eq!(d.offset, 2);
        assert_eq!(ind.data_index(&d, 1), None);
        assert_eq!(ind.data_index(&d, 19), Some(17));
        assert_eq!(ind.data_index(&d, 17), Some(15));
        assert_eq!(ind.data_index(&d, 16), None, "older than show_last");
    }

    #[test]
    fn trim_floats() {
        assert_eq!(trim_float(2.0), "2");
        assert_eq!(trim_float(0.25), "0.25");
        assert_eq!(trim_float(-0.00001), "0");
    }
}
