//! Public data produced by the compiler and the runtime: script metadata,
//! inputs, plots and the per-bar [`ScriptOutput`].

use std::collections::BTreeMap;

use crate::Span;
use crate::alert::{AlertConditionInfo, AlertEvent};
use crate::ast::ScriptKind;
use crate::strategy::StrategyProps;
use crate::types::Lit;

/// Kind of a visual output declared by the script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputKind {
    /// `plot()`: one value, one colour (`color`).
    Plot,
    /// `plotshape()`: one value, colours `[color, textcolor]`.
    Shape,
    /// `plotchar()`: one value, colours `[color, textcolor]`.
    Char,
    /// `plotarrow()`: one value, colours `[colorup, colordown]`.
    Arrow,
    /// `plotcandle()`: values `[open, high, low, close]`, colours `[color, wickcolor, bordercolor]`.
    Candle,
    /// `plotbar()`: values `[open, high, low, close]`, colours `[color]`.
    Bar,
    /// `hline()`: value `[price]`, colours `[color]`.
    Hline,
    /// `fill()`: no values, colours `[color]`; `plot1`/`plot2` (or `hline1`/`hline2`) props hold output ids.
    /// The gradient form ([`PlotInfo::is_gradient`]) has values `[top_value, bottom_value]` and
    /// colours `[top_color, bottom_color]`: `top_color` at the price `top_value`, `bottom_color` at
    /// `bottom_value`, interpolated in between.
    Fill,
    /// `bgcolor()`: no values, colours `[color]`.
    Bgcolor,
    /// `barcolor()`: no values, colours `[color]`.
    Barcolor,
}

impl OutputKind {
    /// The Pine function name.
    pub fn name(self) -> &'static str {
        match self {
            OutputKind::Plot => "plot",
            OutputKind::Shape => "plotshape",
            OutputKind::Char => "plotchar",
            OutputKind::Arrow => "plotarrow",
            OutputKind::Candle => "plotcandle",
            OutputKind::Bar => "plotbar",
            OutputKind::Hline => "hline",
            OutputKind::Fill => "fill",
            OutputKind::Bgcolor => "bgcolor",
            OutputKind::Barcolor => "barcolor",
        }
    }
}

/// A named, compile-time known argument of a declaration (`title`, `linewidth`, `style`, …).
#[derive(Clone, Debug, PartialEq)]
pub struct Prop {
    /// Argument name from the Pine reference.
    pub name: String,
    /// Its value.
    pub value: Lit,
}

/// Static description of one output (`plot`, `plotshape`, `hline`, `fill`, …).
#[derive(Clone, Debug, PartialEq)]
pub struct PlotInfo {
    /// Index into [`ScriptOutput::plots`].
    pub id: u32,
    /// What kind of output it is.
    pub kind: OutputKind,
    /// Arguments that are known at compile time (title, style, linewidth, …).
    pub props: Vec<Prop>,
    /// Where the call is in the source.
    pub span: Span,
}

impl PlotInfo {
    /// The `title` argument, or an empty string.
    pub fn title(&self) -> &str {
        prop_str(&self.props, "title")
    }

    /// A `fill()` with a vertical gradient (see [`OutputKind::Fill`]); it has the
    /// prop `gradient = true`.
    pub fn is_gradient(&self) -> bool {
        self.props
            .iter()
            .any(|p| p.name == "gradient" && p.value == Lit::Bool(true))
    }
}

fn prop_str<'a>(props: &'a [Prop], name: &str) -> &'a str {
    props
        .iter()
        .find(|p| p.name == name)
        .and_then(|p| match &p.value {
            Lit::Str(s) => Some(s.as_str()),
            _ => None,
        })
        .unwrap_or("")
}

/// Kind of a user input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKind {
    /// `input.int`
    Int,
    /// `input.float`
    Float,
    /// `input.bool`
    Bool,
    /// `input.string`
    Str,
    /// `input.color`
    Color,
    /// `input.source`: the value is a source name (`"close"`, `"hl2"`, …).
    Source,
    /// `input.timeframe`: the value is a timeframe string (`"60"`, `"D"`, …).
    Timeframe,
    /// `input.time`: the value is an `int` UTC timestamp in milliseconds.
    Time,
    /// `input.price`: a `float` price (the chart may let users pick it).
    Price,
    /// `input.session`: a session string such as `"0930-1600:23456"`.
    Session,
    /// `input.symbol`: a symbol such as `"BINANCE:BTCUSDT"`.
    Symbol,
    /// `input.text_area`: a multi-line string.
    TextArea,
}

/// Static description of one input, for the settings dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct InputInfo {
    /// Key of this input in [`crate::HostContext::inputs`] (inputs are numbered in source order).
    pub id: u32,
    /// Input kind.
    pub kind: InputKind,
    /// Default value.
    pub defval: Lit,
    /// Allowed values (`options = [...]`), empty if free.
    pub options: Vec<Lit>,
    /// Other compile-time arguments (`title`, `minval`, `maxval`, `step`, `group`, `tooltip`, …).
    pub props: Vec<Prop>,
}

impl InputInfo {
    /// The `title` argument, or an empty string.
    pub fn title(&self) -> &str {
        prop_str(&self.props, "title")
    }
}

/// Script metadata from `indicator()` or `strategy()` plus all inputs and outputs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScriptInfo {
    /// `title`.
    pub title: String,
    /// `shorttitle` (falls back to the title).
    pub shorttitle: String,
    /// `overlay`: draw on the price pane.
    pub overlay: bool,
    /// `precision`, if given.
    pub precision: Option<i64>,
    /// `format` (`"inherit"`, `"price"`, `"volume"`, `"percent"`, …).
    pub format: String,
    /// All compile-time `indicator()` / `strategy()` arguments.
    pub props: Vec<Prop>,
    /// `Some` for strategies: the settings from `strategy()`.
    pub strategy: Option<StrategyProps>,
    /// Inputs in source order.
    pub inputs: Vec<InputInfo>,
    /// Outputs in source order; ids index [`ScriptOutput::plots`].
    pub plots: Vec<PlotInfo>,
    /// `alertcondition()` calls in source order; ids index
    /// [`ScriptOutput::alert_conditions`].
    pub alert_conditions: Vec<AlertConditionInfo>,
    /// `Some` for libraries: the `library()` arguments and the exports.
    pub library: Option<LibraryInfo>,
}

/// A compiled `library()` script.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LibraryInfo {
    /// `title`: the name importing scripts use (`import user/<title>/1`).
    pub title: String,
    /// `overlay`.
    pub overlay: bool,
    /// `dynamic_requests` (default `true`).
    pub dynamic_requests: bool,
    /// Exported items in source order.
    pub exports: Vec<ExportInfo>,
}

/// What an exported library item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportKind {
    /// `export f(...) =>`
    Function,
    /// `export method m(Type self, ...) =>`
    Method,
    /// `export type T`
    Type,
    /// `export enum E`
    Enum,
    /// `export const int X = ...`
    Constant,
}

impl ExportKind {
    /// `"function"`, `"method"`, `"type"`, `"enum"` or `"constant"`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Function => "function",
            Self::Method => "method",
            Self::Type => "type",
            Self::Enum => "enum",
            Self::Constant => "constant",
        }
    }
}

/// One exported library item, for editors (completion, hover).
#[derive(Clone, Debug, PartialEq)]
pub struct ExportInfo {
    /// What it is.
    pub kind: ExportKind,
    /// Its name (`alias.<name>` in importing scripts).
    pub name: String,
    /// A one-line signature: `f(float x, simple int len = 14)`,
    /// `type Zone { float top, float bottom }`, `enum Dir { up, down }`,
    /// `const int LIMIT = 5`.
    pub signature: String,
    /// The `//@function` / `//@type` / `//@enum` / `//@variable` text above
    /// the item, if any.
    pub doc: String,
}

impl ScriptInfo {
    /// Whether the script is an indicator, a strategy or a library. Use
    /// [`crate::script_kind`] for scripts that fail to compile.
    pub fn kind(&self) -> ScriptKind {
        if self.library.is_some() {
            ScriptKind::Library
        } else if self.strategy.is_some() {
            ScriptKind::Strategy
        } else {
            ScriptKind::Indicator
        }
    }
}

/// Values of one output on one bar. See [`OutputKind`] for the meaning of
/// `values` and `colors`. `NaN` / `None` mean `na` (nothing drawn).
#[derive(Clone, Debug, PartialEq)]
pub struct PlotPoint {
    /// Series values.
    pub values: Vec<f64>,
    /// Colours as `0xRRGGBBAA`.
    pub colors: Vec<Option<u32>>,
}

/// Everything the script produced for one bar update.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptOutput {
    /// `bar_index` of the bar.
    pub bar_index: i64,
    /// Bar open time (UTC ms).
    pub time: i64,
    /// Whether the bar was confirmed (closed); unconfirmed results are
    /// replaced by the next update of the same bar.
    pub confirmed: bool,
    /// One point per [`PlotInfo`], indexed by id.
    pub plots: Vec<PlotPoint>,
    /// Value of every `alertcondition()` on this update, indexed by
    /// [`AlertConditionInfo::id`] (`na` is `false`). Raw per update: the
    /// host applies the frequency the user picked for the alert.
    pub alert_conditions: Vec<bool>,
    /// `alert()` calls that triggered on this update, in call order, after
    /// their `freq` was applied (see [`crate::AlertFreq`]). Events of an
    /// unconfirmed update are final: they are not reported again when the
    /// same bar updates or closes, except for `alert.freq_all`.
    pub alerts: Vec<AlertEvent>,
    /// `log.info()` / `log.warning()` / `log.error()` messages of this
    /// update, in call order (for the editor's console).
    pub logs: Vec<LogEvent>,
}

/// Severity of a [`LogEvent`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogLevel {
    /// `log.info()`
    Info,
    /// `log.warning()`
    Warning,
    /// `log.error()`
    Error,
}

impl LogLevel {
    /// `"info"`, `"warning"` or `"error"`.
    pub fn name(self) -> &'static str {
        match self {
            LogLevel::Info => "info",
            LogLevel::Warning => "warning",
            LogLevel::Error => "error",
        }
    }
}

/// One `log.*()` call.
#[derive(Clone, Debug, PartialEq)]
pub struct LogEvent {
    /// Severity.
    pub level: LogLevel,
    /// The formatted message.
    pub message: String,
    /// `bar_index` of the bar.
    pub bar_index: i64,
    /// Bar open time (UTC ms).
    pub time: i64,
    /// Whether the update was confirmed (realtime ticks log too).
    pub confirmed: bool,
    /// The `log.*()` call in the source.
    pub span: Span,
}

/// Chart and dataset facts a script can read (`last_bar_index`,
/// `last_bar_time`, `timenow`, `chart.*`, `barstate.isrealtime`). Set with
/// [`crate::Runtime::set_chart_context`]; every field is optional.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChartContext {
    /// `bar_index` of the last bar of the dataset. Unset: the current bar
    /// (`Runtime::run_history` fills it from its bars). Never below the bar
    /// being executed, so it grows when new bars arrive.
    pub last_bar_index: Option<i64>,
    /// Open time of the last bar (UTC ms). Unset: the current bar's time.
    pub last_bar_time: Option<i64>,
    /// Whether the last bar is still forming (a realtime bar): it is then
    /// `barstate.isrealtime` and the bar before it is
    /// `barstate.islastconfirmedhistory`.
    pub last_bar_realtime: bool,
    /// `timenow` (UTC ms). Unset: the current bar's open time.
    pub now: Option<i64>,
    /// `chart.bg_color` as `0xRRGGBBAA`. Unset: the dark theme's background.
    pub bg_color: Option<u32>,
    /// `chart.fg_color` as `0xRRGGBBAA`. Unset: the dark theme's text colour.
    pub fg_color: Option<u32>,
    /// `chart.left_visible_bar_time`. Unset: `0` (everything is visible).
    pub visible_from: Option<i64>,
    /// `chart.right_visible_bar_time`. Unset: `last_bar_time`.
    pub visible_to: Option<i64>,
}

/// Symbol information provided by the host (`syminfo.*`).
#[derive(Clone, Debug, PartialEq)]
pub struct SymInfo {
    /// `syminfo.ticker`, e.g. `BTCUSDT`.
    pub ticker: String,
    /// `syminfo.prefix` (exchange/provider), e.g. `BINANCE`.
    pub prefix: String,
    /// `syminfo.description`.
    pub description: String,
    /// `syminfo.currency`.
    pub currency: String,
    /// `syminfo.basecurrency`.
    pub basecurrency: String,
    /// `syminfo.type` (`crypto`, `stock`, …).
    pub kind: String,
    /// `syminfo.mintick`.
    pub mintick: f64,
    /// `syminfo.pointvalue`.
    pub pointvalue: f64,
    /// `syminfo.timezone` (IANA name).
    pub timezone: String,
    /// `syminfo.session` (Pine session string).
    pub session: String,
}

impl Default for SymInfo {
    fn default() -> Self {
        Self {
            ticker: String::new(),
            prefix: String::new(),
            description: String::new(),
            currency: "USD".to_owned(),
            basecurrency: String::new(),
            kind: String::new(),
            mintick: 0.01,
            pointvalue: 1.0,
            timezone: "Etc/UTC".to_owned(),
            session: "24x7".to_owned(),
        }
    }
}

/// Everything the host passes to a script run.
#[derive(Clone, Debug, PartialEq)]
pub struct HostContext {
    /// Symbol information.
    pub syminfo: SymInfo,
    /// Chart timeframe in Pine notation (`"1"`, `"60"`, `"1S"`, `"D"`, `"W"`, `"M"`, `"3M"`).
    pub timeframe: String,
    /// User input values by [`InputInfo::id`]; missing ones use the default.
    pub inputs: BTreeMap<u32, Lit>,
}

impl Default for HostContext {
    fn default() -> Self {
        Self {
            syminfo: SymInfo::default(),
            timeframe: "D".to_owned(),
            inputs: BTreeMap::new(),
        }
    }
}

/// Safety limits for one script run.
#[derive(Clone, Debug, PartialEq)]
pub struct Limits {
    /// Maximum iterations of a single loop execution.
    pub max_loop_iterations: u64,
    /// Maximum history offset (`x[n]`) and history kept per series.
    pub max_bars_back: usize,
    /// Maximum evaluation steps per bar (a deterministic budget that works
    /// without a clock).
    pub max_steps_per_bar: u64,
    /// Time budget per bar in milliseconds, checked against the clock set
    /// with [`crate::Runtime::set_clock`] (no clock: not checked).
    pub time_budget_ms: Option<f64>,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_loop_iterations: 100_000,
            max_bars_back: 5000,
            max_steps_per_bar: 5_000_000,
            time_budget_ms: Some(500.0),
        }
    }
}

/// A runtime error; the script stops at the bar where it happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeError {
    /// Human-readable message.
    pub message: String,
    /// Where in the source.
    pub span: Span,
    /// `bar_index` of the failing bar.
    pub bar_index: i64,
}

impl std::fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (bar {})", self.message, self.bar_index)
    }
}

impl std::error::Error for RuntimeError {}
