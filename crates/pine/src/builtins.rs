//! The built-in registry: every built-in function is a row of (name,
//! signature, implementation), every built-in variable or constant a row of
//! (name, qualified type, source). The checker resolves overloads against
//! these rows; adding a built-in never touches the parser or the checker.
//!
//! Signatures use a small notation close to the Pine reference:
//! `"series float source, simple int length = 14"`. A missing qualifier means
//! `series` (anything accepted). `T` is a generic type bound by the arguments.
//! A name ending in `...` is variadic. A name starting with `$` is hidden: it
//! is never passed by the caller and always takes its default (used to feed
//! `high`/`low`/`close`/`volume` into `ta.*` states).

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::drawing::{self, DrawFn, ObjKind};
use crate::output::{InputKind, OutputKind};
use crate::state::StateKind as S;
use crate::stdlib as f;
use crate::strategy::{StratCmd, StratFn, StratVar, TradeField};
use crate::types::{QType, Qual, Ty, Value};

/// A pure built-in: arguments in parameter order, `Err` is a runtime error.
pub(crate) type PureFn = fn(&[Value]) -> Result<Value, String>;

/// Built-in functions that need the host context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Spec {
    RoundToMintick,
    /// Time, session, barstate, chart and logging built-ins (`src/hostfns.rs`).
    Ext(crate::hostfns::ExtSpec),
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Impl {
    Pure(PureFn),
    State(S),
    Out(OutputKind),
    Input(Option<InputKind>),
    Indicator,
    Spec(Spec),
    /// `strategy()` declaration.
    Strategy,
    /// A `strategy.*` command.
    Strat(StratCmd),
    /// A `strategy.*` function of one number.
    StratFn(StratFn),
    /// `strategy.opentrades.*` (`true`) / `strategy.closedtrades.*` (`false`).
    Trade(bool, TradeField),
    /// `alert()`.
    Alert,
    /// `alertcondition()`.
    AlertCondition,
    /// A drawing-object function (`line.new`, `label.set_text`, …).
    Draw(DrawFn),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TPat {
    Int,
    Float,
    Bool,
    Str,
    /// `string` or `int` (text sizes).
    StrInt,
    Color,
    Plot,
    Hline,
    /// A drawing object type or `chart.point`.
    Obj(ObjKind),
    /// `array<line>`, `array<chart.point>`, ...
    ObjArray(ObjKind),
    /// `array<float>` (only as a result).
    FloatArray,
    T,
    Any,
}

#[derive(Clone, Debug)]
pub(crate) enum RPat {
    One(TPat),
    Tuple(Vec<TPat>),
    Void,
}

#[derive(Clone, Debug)]
pub(crate) struct PSpec {
    pub name: &'static str,
    pub ty: TPat,
    pub qual: Qual,
    pub default: Option<&'static str>,
    pub hidden: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Builtin {
    pub name: &'static str,
    pub params: Vec<PSpec>,
    pub variadic: bool,
    pub ret: RPat,
    /// `None`: the strongest qualifier of the arguments.
    pub ret_qual: Option<Qual>,
    pub imp: Impl,
}

/// Built-in series that come from the current bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BarVar {
    Open,
    High,
    Low,
    Close,
    Volume,
    Hl2,
    Hlc3,
    Ohlc4,
    Hlcc4,
    Time,
    BarIndex,
    IsFirst,
    IsConfirmed,
}

impl BarVar {
    pub fn from_source_name(name: &str) -> Option<BarVar> {
        Some(match name {
            "open" => BarVar::Open,
            "high" => BarVar::High,
            "low" => BarVar::Low,
            "close" => BarVar::Close,
            "volume" => BarVar::Volume,
            "hl2" => BarVar::Hl2,
            "hlc3" => BarVar::Hlc3,
            "ohlc4" => BarVar::Ohlc4,
            "hlcc4" => BarVar::Hlcc4,
            _ => return None,
        })
    }

    pub fn source_name(self) -> Option<&'static str> {
        Some(match self {
            BarVar::Open => "open",
            BarVar::High => "high",
            BarVar::Low => "low",
            BarVar::Close => "close",
            BarVar::Volume => "volume",
            BarVar::Hl2 => "hl2",
            BarVar::Hlc3 => "hlc3",
            BarVar::Ohlc4 => "ohlc4",
            BarVar::Hlcc4 => "hlcc4",
            _ => return None,
        })
    }
}

/// Values from the host context (fixed for a run).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HostVar {
    Ticker,
    TickerId,
    Prefix,
    Description,
    Currency,
    BaseCurrency,
    Type,
    Mintick,
    PointValue,
    Timezone,
    Session,
    Period,
    Multiplier,
    IsIntraday,
    IsDaily,
    IsWeekly,
    IsMonthly,
    IsDwm,
    IsMinutes,
    IsSeconds,
}

#[derive(Clone, Debug)]
pub(crate) enum VarImpl {
    Lit(Value),
    Bar(BarVar),
    Host(HostVar),
    State(S, &'static [BarVar]),
    Strat(StratVar),
    /// Evaluated by the runtime with the host context (`src/hostfns.rs`).
    Spec(Spec),
    /// Reads the drawing objects (`line.all`, ...).
    Draw(&'static str, DrawFn),
}

#[derive(Clone, Debug)]
pub(crate) struct BVar {
    pub qt: QType,
    pub imp: VarImpl,
}

pub(crate) struct Registry {
    pub fns: HashMap<&'static str, Vec<Builtin>>,
    pub vars: HashMap<&'static str, BVar>,
    pub namespaces: Vec<&'static str>,
}

pub(crate) fn registry() -> &'static Registry {
    static REG: OnceLock<Registry> = OnceLock::new();
    REG.get_or_init(build)
}

impl Registry {
    pub fn is_namespace(&self, name: &str) -> bool {
        self.namespaces.contains(&name)
    }
}

fn parse_ty(word: &str) -> TPat {
    match word {
        "int" => TPat::Int,
        "float" => TPat::Float,
        "bool" => TPat::Bool,
        "string" => TPat::Str,
        "string/int" => TPat::StrInt,
        "color" => TPat::Color,
        "plot" => TPat::Plot,
        "hline" => TPat::Hline,
        "T" => TPat::T,
        "any" => TPat::Any,
        "array<float>" => TPat::FloatArray,
        _ => {
            let (inner, array) = match word
                .strip_prefix("array<")
                .and_then(|w| w.strip_suffix('>'))
            {
                Some(inner) => (inner, true),
                None => (word, false),
            };
            match ObjKind::from_name(inner) {
                Some(k) if array => TPat::ObjArray(k),
                Some(k) => TPat::Obj(k),
                None => unreachable!("bad registry type {word}"),
            }
        }
    }
}

fn parse_qual(word: &str) -> Option<Qual> {
    Some(match word {
        "const" => Qual::Const,
        "input" => Qual::Input,
        "simple" => Qual::Simple,
        "series" => Qual::Series,
        _ => return None,
    })
}

fn parse_params(spec: &'static str) -> (Vec<PSpec>, bool) {
    let mut params = Vec::new();
    let mut variadic = false;
    for part in spec.split(", ").filter(|p| !p.trim().is_empty()) {
        let (decl, default) = match part.split_once(" = ") {
            Some((d, v)) => (d, Some(v.trim())),
            None => (part, None),
        };
        let words: Vec<&'static str> = decl.split_whitespace().collect();
        let (qual, rest) = match parse_qual(words[0]) {
            Some(q) => (q, &words[1..]),
            None => (Qual::Series, &words[..]),
        };
        let mut name = rest[1];
        let hidden = name.starts_with('$');
        if hidden {
            name = &name[1..];
        }
        if let Some(n) = name.strip_suffix("...") {
            name = n;
            variadic = true;
        }
        params.push(PSpec {
            name,
            ty: parse_ty(rest[0]),
            qual,
            default,
            hidden,
        });
    }
    (params, variadic)
}

fn parse_ret(spec: &str) -> (RPat, Option<Qual>) {
    let spec = spec.trim();
    if spec == "void" {
        return (RPat::Void, None);
    }
    let (qual, rest) = match spec.split_once(' ') {
        Some((q, r)) if parse_qual(q).is_some() => (parse_qual(q), r.trim()),
        _ => (None, spec),
    };
    if let Some(inner) = rest.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        let items = inner.split(',').map(|t| parse_ty(t.trim())).collect();
        (RPat::Tuple(items), qual)
    } else {
        (RPat::One(parse_ty(rest)), qual)
    }
}

fn build() -> Registry {
    use Impl::{Out, Pure, State};
    let ind = Impl::Indicator;
    let mut rows: Vec<(&'static str, &'static str, &'static str, Impl)> = vec![
        // ---- declarations ----
        (
            "indicator",
            "const string title, const string shorttitle = \"\", const bool overlay = false, \
             const string format = \"inherit\", const int precision = na, const string scale = na, \
             const int max_bars_back = na, const string timeframe = \"\", const bool timeframe_gaps = true, \
             const bool explicit_plot_zorder = false, const int max_lines_count = 50, \
             const int max_labels_count = 50, const int max_boxes_count = 50, \
             const int calc_bars_count = na, const int max_polylines_count = 50, \
             const bool dynamic_requests = false, const bool behind_chart = true",
            "void",
            ind,
        ),
        (
            "strategy",
            "const string title, const string shorttitle = \"\", const bool overlay = false, \
             const string format = \"inherit\", const int precision = na, const string scale = na, \
             const int pyramiding = 0, const bool calc_on_order_fills = false, \
             const bool calc_on_every_tick = false, const int max_bars_back = na, \
             const int backtest_fill_limits_assumption = 0, const string default_qty_type = \"fixed\", \
             const float default_qty_value = 1, const float initial_capital = 1000000, \
             const string currency = \"NONE\", const int slippage = 0, \
             const string commission_type = \"percent\", const float commission_value = 0, \
             const bool process_orders_on_close = false, const string close_entries_rule = \"FIFO\", \
             const float margin_long = 100, const float margin_short = 100, \
             const bool explicit_plot_zorder = false, const int max_lines_count = 50, \
             const int max_labels_count = 50, const int max_boxes_count = 50, \
             const int calc_bars_count = na, const float risk_free_rate = 2, \
             const bool use_bar_magnifier = false, const bool fill_orders_on_standard_ohlc = false, \
             const int max_polylines_count = 50, const bool dynamic_requests = false, \
             const bool behind_chart = true",
            "void",
            Impl::Strategy,
        ),
        // ---- strategy orders ----
        (
            "strategy.entry",
            "series string id, series string direction, series float qty = na, series float limit = na, \
             series float stop = na, series string oca_name = \"\", series string oca_type = \"none\", \
             series string comment = \"\", series string alert_message = \"\", series bool disable_alert = false",
            "void",
            Impl::Strat(StratCmd::Entry),
        ),
        (
            "strategy.order",
            "series string id, series string direction, series float qty = na, series float limit = na, \
             series float stop = na, series string oca_name = \"\", series string oca_type = \"none\", \
             series string comment = \"\", series string alert_message = \"\", series bool disable_alert = false",
            "void",
            Impl::Strat(StratCmd::Order),
        ),
        (
            "strategy.exit",
            "series string id, series string from_entry = \"\", series float qty = na, \
             series float qty_percent = na, series float profit = na, series float limit = na, \
             series float loss = na, series float stop = na, series float trail_price = na, \
             series float trail_points = na, series float trail_offset = na, series string oca_name = \"\", \
             series string comment = \"\", series string comment_profit = \"\", series string comment_loss = \"\", \
             series string comment_trailing = \"\", series string alert_message = \"\", \
             series string alert_profit = \"\", series string alert_loss = \"\", \
             series string alert_trailing = \"\", series bool disable_alert = false",
            "void",
            Impl::Strat(StratCmd::Exit),
        ),
        (
            "strategy.close",
            "series string id, series string comment = \"\", series float qty = na, \
             series float qty_percent = na, series string alert_message = \"\", \
             series bool immediately = false, series bool disable_alert = false",
            "void",
            Impl::Strat(StratCmd::Close),
        ),
        (
            "strategy.close_all",
            "series string comment = \"\", series string alert_message = \"\", \
             series bool immediately = false, series bool disable_alert = false",
            "void",
            Impl::Strat(StratCmd::CloseAll),
        ),
        (
            "strategy.cancel",
            "series string id",
            "void",
            Impl::Strat(StratCmd::Cancel),
        ),
        (
            "strategy.cancel_all",
            "",
            "void",
            Impl::Strat(StratCmd::CancelAll),
        ),
        (
            "strategy.risk.allow_entry_in",
            "simple string value",
            "void",
            Impl::Strat(StratCmd::AllowEntryIn),
        ),
        (
            "strategy.risk.max_position_size",
            "simple float contracts",
            "void",
            Impl::Strat(StratCmd::MaxPositionSize),
        ),
        (
            "strategy.risk.max_drawdown",
            "simple float value, simple string type, simple string alert_message = na",
            "void",
            Impl::Strat(StratCmd::MaxDrawdown),
        ),
        (
            "strategy.risk.max_intraday_loss",
            "simple float value, simple string type, simple string alert_message = na",
            "void",
            Impl::Strat(StratCmd::MaxIntradayLoss),
        ),
        (
            "strategy.risk.max_intraday_filled_orders",
            "simple int count, simple string alert_message = na",
            "void",
            Impl::Strat(StratCmd::MaxIntradayFilledOrders),
        ),
        (
            "strategy.risk.max_cons_loss_days",
            "simple int count, simple string alert_message = na",
            "void",
            Impl::Strat(StratCmd::MaxConsLossDays),
        ),
        (
            "strategy.convert_to_account",
            "series float value",
            "series float",
            Impl::StratFn(StratFn::Convert),
        ),
        (
            "strategy.convert_to_symbol",
            "series float value",
            "series float",
            Impl::StratFn(StratFn::Convert),
        ),
        (
            "strategy.default_entry_qty",
            "series float fill_price",
            "series float",
            Impl::StratFn(StratFn::DefaultEntryQty),
        ),
        // ---- core ----
        ("na", "T x", "bool", Pure(f::na)),
        ("nz", "int source", "int", Pure(f::nz_int)),
        ("nz", "float source", "float", Pure(f::nz_float)),
        ("nz", "T source, T replacement", "T", Pure(f::nz2)),
        ("fixnan", "series T source", "series T", State(S::FixNan)),
        ("int", "int x", "int", Pure(f::to_int)),
        ("int", "float x", "int", Pure(f::to_int)),
        ("float", "float x", "float", Pure(f::to_float)),
        ("bool", "bool x", "bool", Pure(f::ident)),
        ("bool", "float x", "bool", Pure(f::to_bool)),
        ("string", "string x", "string", Pure(f::ident)),
        ("color", "color x", "color", Pure(f::ident)),
        // ---- math ----
        ("math.abs", "int number", "int", Pure(f::abs)),
        ("math.abs", "float number", "float", Pure(f::abs)),
        ("math.sign", "float number", "float", Pure(f::sign)),
        ("math.ceil", "float number", "int", Pure(f::ceil)),
        ("math.floor", "float number", "int", Pure(f::floor)),
        ("math.round", "float number", "int", Pure(f::round)),
        (
            "math.round",
            "float number, int precision",
            "float",
            Pure(f::round_prec),
        ),
        ("math.sqrt", "float number", "float", Pure(f::sqrt)),
        (
            "math.pow",
            "float base, float exponent",
            "float",
            Pure(f::pow),
        ),
        ("math.exp", "float number", "float", Pure(f::exp)),
        ("math.log", "float number", "float", Pure(f::ln)),
        ("math.log10", "float number", "float", Pure(f::log10)),
        ("math.sin", "float angle", "float", Pure(f::sin)),
        ("math.cos", "float angle", "float", Pure(f::cos)),
        ("math.tan", "float angle", "float", Pure(f::tan)),
        ("math.asin", "float angle", "float", Pure(f::asin)),
        ("math.acos", "float angle", "float", Pure(f::acos)),
        ("math.atan", "float angle", "float", Pure(f::atan)),
        (
            "math.todegrees",
            "float radians",
            "float",
            Pure(f::todegrees),
        ),
        (
            "math.toradians",
            "float degrees",
            "float",
            Pure(f::toradians),
        ),
        (
            "math.max",
            "int number0, int number1, int number...",
            "int",
            Pure(f::max),
        ),
        (
            "math.max",
            "float number0, float number1, float number...",
            "float",
            Pure(f::max),
        ),
        (
            "math.min",
            "int number0, int number1, int number...",
            "int",
            Pure(f::min),
        ),
        (
            "math.min",
            "float number0, float number1, float number...",
            "float",
            Pure(f::min),
        ),
        (
            "math.avg",
            "float number0, float number1, float number...",
            "float",
            Pure(f::avg),
        ),
        (
            "math.sum",
            "series float source, series int length",
            "series float",
            State(S::Sum),
        ),
        (
            "math.round_to_mintick",
            "float number",
            "float",
            Impl::Spec(Spec::RoundToMintick),
        ),
        // ---- str ----
        ("str.tostring", "T value", "string", Pure(f::tostring)),
        (
            "str.tostring",
            "float value, string format",
            "string",
            Pure(f::tostring_fmt),
        ),
        ("str.tonumber", "string string", "float", Pure(f::tonumber)),
        ("str.length", "string string", "int", Pure(f::str_length)),
        (
            "str.contains",
            "string source, string str",
            "bool",
            Pure(f::str_contains),
        ),
        (
            "str.startswith",
            "string source, string str",
            "bool",
            Pure(f::str_startswith),
        ),
        (
            "str.endswith",
            "string source, string str",
            "bool",
            Pure(f::str_endswith),
        ),
        (
            "str.pos",
            "string source, string str",
            "int",
            Pure(f::str_pos),
        ),
        (
            "str.substring",
            "string source, int begin_pos",
            "string",
            Pure(f::str_substring),
        ),
        (
            "str.substring",
            "string source, int begin_pos, int end_pos",
            "string",
            Pure(f::str_substring),
        ),
        ("str.upper", "string source", "string", Pure(f::str_upper)),
        ("str.lower", "string source", "string", Pure(f::str_lower)),
        ("str.trim", "string source", "string", Pure(f::str_trim)),
        (
            "str.replace",
            "string source, string target, string replacement, int occurrence = 0",
            "string",
            Pure(f::str_replace),
        ),
        (
            "str.replace_all",
            "string source, string target, string replacement",
            "string",
            Pure(f::str_replace_all),
        ),
        (
            "str.repeat",
            "string source, int repeat, string separator = \"\"",
            "string",
            Pure(f::str_repeat),
        ),
        (
            "str.format",
            "string formatString, any arg...",
            "string",
            Pure(crate::hostfns::str_format),
        ),
        // ---- color ----
        (
            "color.new",
            "color color, float transp",
            "color",
            Pure(f::color_new),
        ),
        (
            "color.rgb",
            "float red, float green, float blue, float transp = 0",
            "color",
            Pure(f::color_rgb),
        ),
        ("color.r", "color color", "float", Pure(f::color_r)),
        ("color.g", "color color", "float", Pure(f::color_g)),
        ("color.b", "color color", "float", Pure(f::color_b)),
        ("color.t", "color color", "float", Pure(f::color_t)),
        (
            "color.from_gradient",
            "float value, float bottom_value, float top_value, color bottom_color, color top_color",
            "color",
            Pure(f::color_gradient),
        ),
        // ---- ta ----
        (
            "ta.sma",
            "series float source, series int length",
            "series float",
            State(S::Sma),
        ),
        (
            "ta.ema",
            "series float source, simple int length",
            "series float",
            State(S::Ema),
        ),
        (
            "ta.rma",
            "series float source, simple int length",
            "series float",
            State(S::Rma),
        ),
        (
            "ta.wma",
            "series float source, series int length",
            "series float",
            State(S::Wma),
        ),
        (
            "ta.hma",
            "series float source, simple int length",
            "series float",
            State(S::Hma),
        ),
        (
            "ta.swma",
            "series float source",
            "series float",
            State(S::Swma),
        ),
        (
            "ta.alma",
            "series float source, series int length, simple float offset, simple float sigma, simple bool floor = false",
            "series float",
            State(S::Alma),
        ),
        (
            "ta.linreg",
            "series float source, series int length, simple int offset",
            "series float",
            State(S::Linreg),
        ),
        (
            "ta.vwma",
            "series float source, series int length, series float $volume = volume",
            "series float",
            State(S::Vwma),
        ),
        (
            "ta.rsi",
            "series float source, simple int length",
            "series float",
            State(S::Rsi),
        ),
        (
            "ta.macd",
            "series float source, simple int fastlen, simple int slowlen, simple int siglen",
            "series [float, float, float]",
            State(S::Macd),
        ),
        (
            "ta.stoch",
            "series float source, series float high, series float low, series int length",
            "series float",
            State(S::Stoch),
        ),
        (
            "ta.cci",
            "series float source, series int length",
            "series float",
            State(S::Cci),
        ),
        (
            "ta.mfi",
            "series float source, series int length, series float $volume = volume",
            "series float",
            State(S::Mfi),
        ),
        (
            "ta.mom",
            "series float source, series int length",
            "series float",
            State(S::Mom),
        ),
        (
            "ta.roc",
            "series float source, series int length",
            "series float",
            State(S::Roc),
        ),
        (
            "ta.tr",
            "simple bool handle_na, series float $high = high, series float $low = low, series float $close = close",
            "series float",
            State(S::Tr),
        ),
        (
            "ta.atr",
            "simple int length, series float $high = high, series float $low = low, series float $close = close",
            "series float",
            State(S::Atr),
        ),
        (
            "ta.bb",
            "series float source, series int length, simple float mult",
            "series [float, float, float]",
            State(S::Bb),
        ),
        (
            "ta.bbw",
            "series float source, series int length, simple float mult",
            "series float",
            State(S::Bbw),
        ),
        (
            "ta.kc",
            "series float source, simple int length, simple float mult, simple bool useTrueRange = true, \
             series float $high = high, series float $low = low, series float $close = close",
            "series [float, float, float]",
            State(S::Kc),
        ),
        (
            "ta.kcw",
            "series float source, simple int length, simple float mult, simple bool useTrueRange = true, \
             series float $high = high, series float $low = low, series float $close = close",
            "series float",
            State(S::Kcw),
        ),
        (
            "ta.dmi",
            "simple int diLength, simple int adxSmoothing, series float $high = high, series float $low = low, series float $close = close",
            "series [float, float, float]",
            State(S::Dmi),
        ),
        (
            "ta.supertrend",
            "series float factor, simple int atrPeriod, series float $high = high, series float $low = low, series float $close = close",
            "series [float, int]",
            State(S::Supertrend),
        ),
        (
            "ta.sar",
            "simple float start, simple float inc, simple float max, series float $high = high, series float $low = low, series float $close = close",
            "series float",
            State(S::Sar),
        ),
        (
            "ta.vwap",
            "series float source, series float $volume = volume, series int $time = time",
            "series float",
            State(S::Vwap),
        ),
        (
            "ta.cum",
            "series float source",
            "series float",
            State(S::Cum),
        ),
        (
            "ta.change",
            "series float source, series int length = 1",
            "series float",
            State(S::Change),
        ),
        (
            "ta.highest",
            "series float source, series int length",
            "series float",
            State(S::Highest),
        ),
        (
            "ta.highest",
            "series int length, series float $source = high",
            "series float",
            State(S::HighestRev),
        ),
        (
            "ta.lowest",
            "series float source, series int length",
            "series float",
            State(S::Lowest),
        ),
        (
            "ta.lowest",
            "series int length, series float $source = low",
            "series float",
            State(S::LowestRev),
        ),
        (
            "ta.highestbars",
            "series float source, series int length",
            "series int",
            State(S::HighestBars),
        ),
        (
            "ta.highestbars",
            "series int length, series float $source = high",
            "series int",
            State(S::HighestBarsRev),
        ),
        (
            "ta.lowestbars",
            "series float source, series int length",
            "series int",
            State(S::LowestBars),
        ),
        (
            "ta.lowestbars",
            "series int length, series float $source = low",
            "series int",
            State(S::LowestBarsRev),
        ),
        (
            "ta.crossover",
            "series float source1, series float source2",
            "series bool",
            State(S::Crossover),
        ),
        (
            "ta.crossunder",
            "series float source1, series float source2",
            "series bool",
            State(S::Crossunder),
        ),
        (
            "ta.cross",
            "series float source1, series float source2",
            "series bool",
            State(S::Cross),
        ),
        (
            "ta.rising",
            "series float source, series int length",
            "series bool",
            State(S::Rising),
        ),
        (
            "ta.falling",
            "series float source, series int length",
            "series bool",
            State(S::Falling),
        ),
        (
            "ta.pivothigh",
            "series float source, series int leftbars, series int rightbars",
            "series float",
            State(S::PivotHigh),
        ),
        (
            "ta.pivothigh",
            "series int leftbars, series int rightbars, series float $source = high",
            "series float",
            State(S::PivotHighRev),
        ),
        (
            "ta.pivotlow",
            "series float source, series int leftbars, series int rightbars",
            "series float",
            State(S::PivotLow),
        ),
        (
            "ta.pivotlow",
            "series int leftbars, series int rightbars, series float $source = low",
            "series float",
            State(S::PivotLowRev),
        ),
        (
            "ta.valuewhen",
            "series bool condition, series float source, simple int occurrence",
            "series float",
            State(S::ValueWhen),
        ),
        (
            "ta.barssince",
            "series bool condition",
            "series int",
            State(S::BarsSince),
        ),
        (
            "ta.stdev",
            "series float source, series int length, simple bool biased = true",
            "series float",
            State(S::Stdev),
        ),
        (
            "ta.variance",
            "series float source, series int length, simple bool biased = true",
            "series float",
            State(S::Variance),
        ),
        (
            "ta.dev",
            "series float source, series int length",
            "series float",
            State(S::Dev),
        ),
        (
            "ta.median",
            "series float source, series int length",
            "series float",
            State(S::Median),
        ),
        (
            "ta.percentrank",
            "series float source, series int length",
            "series float",
            State(S::PercentRank),
        ),
        (
            "ta.correlation",
            "series float source1, series float source2, series int length",
            "series float",
            State(S::Correlation),
        ),
        (
            "ta.cog",
            "series float source, series int length",
            "series float",
            State(S::Cog),
        ),
        (
            "ta.wpr",
            "series int length, series float $high = high, series float $low = low, series float $close = close",
            "series float",
            State(S::Wpr),
        ),
        (
            "ta.tsi",
            "series float source, simple int short_length, simple int long_length",
            "series float",
            State(S::Tsi),
        ),
        // ---- inputs ----
        (
            "input",
            "series T defval, const string title = \"\", const string tooltip = \"\", const string inline = \"\", const string group = \"\", const int display = display.all",
            "input T",
            Impl::Input(None),
        ),
        (
            "input.int",
            "const int defval, const string title = \"\", const int minval = na, const int maxval = na, \
             const int step = na, const string tooltip = \"\", const string inline = \"\", const string group = \"\", \
             const bool confirm = false, const int display = display.all, input bool active = true, any options = na",
            "input int",
            Impl::Input(Some(InputKind::Int)),
        ),
        (
            "input.float",
            "const float defval, const string title = \"\", const float minval = na, const float maxval = na, \
             const float step = na, const string tooltip = \"\", const string inline = \"\", const string group = \"\", \
             const bool confirm = false, const int display = display.all, input bool active = true, any options = na",
            "input float",
            Impl::Input(Some(InputKind::Float)),
        ),
        (
            "input.bool",
            "const bool defval, const string title = \"\", const string tooltip = \"\", const string inline = \"\", \
             const string group = \"\", const bool confirm = false, const int display = display.all, input bool active = true",
            "input bool",
            Impl::Input(Some(InputKind::Bool)),
        ),
        (
            "input.string",
            "const string defval, const string title = \"\", any options = na, const string tooltip = \"\", \
             const string inline = \"\", const string group = \"\", const bool confirm = false, \
             const int display = display.all, input bool active = true",
            "input string",
            Impl::Input(Some(InputKind::Str)),
        ),
        (
            "input.color",
            "const color defval, const string title = \"\", const string tooltip = \"\", const string inline = \"\", \
             const string group = \"\", const bool confirm = false, const int display = display.all, input bool active = true",
            "input color",
            Impl::Input(Some(InputKind::Color)),
        ),
        (
            "input.source",
            "series float defval, const string title = \"\", const string tooltip = \"\", const string inline = \"\", \
             const string group = \"\", const int display = display.all, input bool active = true",
            "series float",
            Impl::Input(Some(InputKind::Source)),
        ),
        (
            "input.timeframe",
            "const string defval, const string title = \"\", any options = na, const string tooltip = \"\", \
             const string inline = \"\", const string group = \"\", const bool confirm = false, \
             const int display = display.all, input bool active = true",
            "input string",
            Impl::Input(Some(InputKind::Timeframe)),
        ),
        // ---- alerts ----
        (
            "alert",
            "series string message, input string freq = alert.freq_once_per_bar",
            "void",
            Impl::Alert,
        ),
        (
            "alertcondition",
            "series bool condition, const string title = \"\", const string message = \"\"",
            "void",
            Impl::AlertCondition,
        ),
        // ---- outputs ----
        (
            "plot",
            "series float series, const string title = \"\", series color color = #2196F3FF, input int linewidth = 1, \
             input string style = \"line\", input bool trackprice = false, input float histbase = 0, \
             simple int offset = 0, input bool join = false, const bool editable = true, input int show_last = na, \
             input int display = display.all, const string format = na, const int precision = na, \
             const bool force_overlay = false, input string linestyle = \"solid\"",
            "plot",
            Out(OutputKind::Plot),
        ),
        (
            "plotshape",
            "series float series, const string title = \"\", input string style = \"xcross\", \
             input string location = \"abovebar\", series color color = #2196F3FF, simple int offset = 0, \
             const string text = \"\", series color textcolor = na, const bool editable = true, \
             const string size = \"auto\", input int show_last = na, input int display = display.all, \
             const string format = na, const int precision = na, const bool force_overlay = false",
            "void",
            Out(OutputKind::Shape),
        ),
        (
            "plotshape",
            "series bool series, const string title = \"\", input string style = \"xcross\", \
             input string location = \"abovebar\", series color color = #2196F3FF, simple int offset = 0, \
             const string text = \"\", series color textcolor = na, const bool editable = true, \
             const string size = \"auto\", input int show_last = na, input int display = display.all, \
             const string format = na, const int precision = na, const bool force_overlay = false",
            "void",
            Out(OutputKind::Shape),
        ),
        (
            "plotchar",
            "series float series, const string title = \"\", input string char = \"★\", \
             input string location = \"abovebar\", series color color = #2196F3FF, simple int offset = 0, \
             const string text = \"\", series color textcolor = na, const bool editable = true, \
             const string size = \"auto\", input int show_last = na, input int display = display.all, \
             const string format = na, const int precision = na, const bool force_overlay = false",
            "void",
            Out(OutputKind::Char),
        ),
        (
            "plotchar",
            "series bool series, const string title = \"\", input string char = \"★\", \
             input string location = \"abovebar\", series color color = #2196F3FF, simple int offset = 0, \
             const string text = \"\", series color textcolor = na, const bool editable = true, \
             const string size = \"auto\", input int show_last = na, input int display = display.all, \
             const string format = na, const int precision = na, const bool force_overlay = false",
            "void",
            Out(OutputKind::Char),
        ),
        (
            "plotarrow",
            "series float series, const string title = \"\", series color colorup = #4CAF50FF, \
             series color colordown = #FF5252FF, simple int offset = 0, input int minheight = 5, \
             input int maxheight = 100, const bool editable = true, input int show_last = na, \
             input int display = display.all, const string format = na, const int precision = na, \
             const bool force_overlay = false",
            "void",
            Out(OutputKind::Arrow),
        ),
        (
            "plotcandle",
            "series float open, series float high, series float low, series float close, const string title = \"\", \
             series color color = #2196F3FF, series color wickcolor = na, const bool editable = true, \
             input int show_last = na, series color bordercolor = na, input int display = display.all, \
             const string format = na, const int precision = na, const bool force_overlay = false",
            "void",
            Out(OutputKind::Candle),
        ),
        (
            "plotbar",
            "series float open, series float high, series float low, series float close, const string title = \"\", \
             series color color = #2196F3FF, const bool editable = true, input int show_last = na, \
             input int display = display.all, const string format = na, const int precision = na, \
             const bool force_overlay = false",
            "void",
            Out(OutputKind::Bar),
        ),
        (
            "hline",
            "input float price, const string title = \"\", input color color = #787B86FF, \
             input string linestyle = \"dashed\", input int linewidth = 1, const bool editable = true, \
             input int display = display.all",
            "hline",
            Out(OutputKind::Hline),
        ),
        (
            "fill",
            "plot plot1, plot plot2, series color color = #2196F3FF, const string title = \"\", \
             const bool editable = true, input int show_last = na, const bool fillgaps = false, \
             input int display = display.all",
            "void",
            Out(OutputKind::Fill),
        ),
        (
            "fill",
            "hline hline1, hline hline2, series color color = #2196F3FF, const string title = \"\", \
             const bool editable = true, const bool fillgaps = false, input int display = display.all",
            "void",
            Out(OutputKind::Fill),
        ),
        (
            "fill",
            "plot plot1, plot plot2, series float top_value, series float bottom_value, \
             series color top_color, series color bottom_color, const string title = \"\", \
             input int display = display.all, const bool fillgaps = false, const bool editable = true",
            "void",
            Out(OutputKind::Fill),
        ),
        (
            "fill",
            "hline hline1, hline hline2, series float top_value, series float bottom_value, \
             series color top_color, series color bottom_color, const string title = \"\", \
             input int display = display.all, const bool fillgaps = false, const bool editable = true",
            "void",
            Out(OutputKind::Fill),
        ),
        (
            "bgcolor",
            "series color color, simple int offset = 0, const bool editable = true, input int show_last = na, \
             const string title = \"\", input int display = display.all, const bool force_overlay = false",
            "void",
            Out(OutputKind::Bgcolor),
        ),
        (
            "barcolor",
            "series color color, simple int offset = 0, const bool editable = true, input int show_last = na, \
             const string title = \"\", input int display = display.all",
            "void",
            Out(OutputKind::Barcolor),
        ),
    ];
    rows.extend(crate::builtins_ext::rows());
    rows.extend(drawing::rows());
    rows.extend(crate::request::ticker::rows());
    let mut fns: HashMap<&'static str, Vec<Builtin>> = HashMap::new();
    for (name, params, ret, imp) in rows {
        let (params, variadic) = parse_params(params);
        let (ret, ret_qual) = parse_ret(ret);
        fns.entry(name).or_default().push(Builtin {
            name,
            params,
            variadic,
            ret,
            ret_qual,
            imp,
        });
    }

    for (open, ns) in [
        (false, "strategy.closedtrades."),
        (true, "strategy.opentrades."),
    ] {
        use TradeField as T;
        for (field, name, ret) in [
            (T::EntryPrice, "entry_price", TPat::Float),
            (T::EntryBarIndex, "entry_bar_index", TPat::Int),
            (T::EntryTime, "entry_time", TPat::Int),
            (T::EntryId, "entry_id", TPat::Str),
            (T::EntryComment, "entry_comment", TPat::Str),
            (T::ExitPrice, "exit_price", TPat::Float),
            (T::ExitBarIndex, "exit_bar_index", TPat::Int),
            (T::ExitTime, "exit_time", TPat::Int),
            (T::ExitId, "exit_id", TPat::Str),
            (T::ExitComment, "exit_comment", TPat::Str),
            (T::Size, "size", TPat::Float),
            (T::Profit, "profit", TPat::Float),
            (T::ProfitPercent, "profit_percent", TPat::Float),
            (T::Commission, "commission", TPat::Float),
            (T::MaxRunup, "max_runup", TPat::Float),
            (T::MaxRunupPercent, "max_runup_percent", TPat::Float),
            (T::MaxDrawdown, "max_drawdown", TPat::Float),
            (T::MaxDrawdownPercent, "max_drawdown_percent", TPat::Float),
        ] {
            if open && name.starts_with("exit_") {
                continue;
            }
            let full: &'static str = Box::leak(format!("{ns}{name}").into_boxed_str());
            let (params, variadic) = parse_params("series int trade_num");
            fns.entry(full).or_default().push(Builtin {
                name: full,
                params,
                variadic,
                ret: RPat::One(ret),
                ret_qual: Some(Qual::Series),
                imp: Impl::Trade(open, field),
            });
        }
    }

    let mut vars: HashMap<&'static str, BVar> = HashMap::new();
    let series = |ty| QType::new(Qual::Series, ty);
    {
        use StratVar as V;
        for (name, var, ty) in [
            ("strategy.position_size", V::PositionSize, Ty::Float),
            (
                "strategy.position_avg_price",
                V::PositionAvgPrice,
                Ty::Float,
            ),
            (
                "strategy.position_entry_name",
                V::PositionEntryName,
                Ty::Str,
            ),
            ("strategy.equity", V::Equity, Ty::Float),
            ("strategy.netprofit", V::NetProfit, Ty::Float),
            ("strategy.netprofit_percent", V::NetProfitPercent, Ty::Float),
            ("strategy.openprofit", V::OpenProfit, Ty::Float),
            (
                "strategy.openprofit_percent",
                V::OpenProfitPercent,
                Ty::Float,
            ),
            ("strategy.grossprofit", V::GrossProfit, Ty::Float),
            (
                "strategy.grossprofit_percent",
                V::GrossProfitPercent,
                Ty::Float,
            ),
            ("strategy.grossloss", V::GrossLoss, Ty::Float),
            ("strategy.grossloss_percent", V::GrossLossPercent, Ty::Float),
            ("strategy.closedtrades", V::ClosedTrades, Ty::Int),
            ("strategy.opentrades", V::OpenTrades, Ty::Int),
            ("strategy.wintrades", V::WinTrades, Ty::Int),
            ("strategy.losstrades", V::LossTrades, Ty::Int),
            ("strategy.eventrades", V::EvenTrades, Ty::Int),
            ("strategy.initial_capital", V::InitialCapital, Ty::Float),
            ("strategy.max_drawdown", V::MaxDrawdown, Ty::Float),
            (
                "strategy.max_drawdown_percent",
                V::MaxDrawdownPercent,
                Ty::Float,
            ),
            ("strategy.max_runup", V::MaxRunup, Ty::Float),
            ("strategy.max_runup_percent", V::MaxRunupPercent, Ty::Float),
            (
                "strategy.max_contracts_held_all",
                V::MaxContractsHeldAll,
                Ty::Float,
            ),
            (
                "strategy.max_contracts_held_long",
                V::MaxContractsHeldLong,
                Ty::Float,
            ),
            (
                "strategy.max_contracts_held_short",
                V::MaxContractsHeldShort,
                Ty::Float,
            ),
            ("strategy.avg_trade", V::AvgTrade, Ty::Float),
            ("strategy.avg_trade_percent", V::AvgTradePercent, Ty::Float),
            ("strategy.avg_winning_trade", V::AvgWinningTrade, Ty::Float),
            (
                "strategy.avg_winning_trade_percent",
                V::AvgWinningTradePercent,
                Ty::Float,
            ),
            ("strategy.avg_losing_trade", V::AvgLosingTrade, Ty::Float),
            (
                "strategy.avg_losing_trade_percent",
                V::AvgLosingTradePercent,
                Ty::Float,
            ),
            (
                "strategy.opentrades.capital_held",
                V::CapitalHeld,
                Ty::Float,
            ),
            ("strategy.account_currency", V::AccountCurrency, Ty::Str),
            (
                "strategy.closedtrades.first_index",
                V::ClosedTradesFirstIndex,
                Ty::Int,
            ),
            (
                "strategy.margin_liquidation_price",
                V::MarginLiquidationPrice,
                Ty::Float,
            ),
        ] {
            vars.insert(
                name,
                BVar {
                    qt: series(ty),
                    imp: VarImpl::Strat(var),
                },
            );
        }
    }
    let simple = |ty| QType::new(Qual::Simple, ty);
    for (name, var, ty) in [
        ("open", BarVar::Open, Ty::Float),
        ("high", BarVar::High, Ty::Float),
        ("low", BarVar::Low, Ty::Float),
        ("close", BarVar::Close, Ty::Float),
        ("volume", BarVar::Volume, Ty::Float),
        ("hl2", BarVar::Hl2, Ty::Float),
        ("hlc3", BarVar::Hlc3, Ty::Float),
        ("ohlc4", BarVar::Ohlc4, Ty::Float),
        ("hlcc4", BarVar::Hlcc4, Ty::Float),
        ("time", BarVar::Time, Ty::Int),
        ("bar_index", BarVar::BarIndex, Ty::Int),
        ("barstate.isfirst", BarVar::IsFirst, Ty::Bool),
        ("barstate.isconfirmed", BarVar::IsConfirmed, Ty::Bool),
    ] {
        vars.insert(
            name,
            BVar {
                qt: series(ty),
                imp: VarImpl::Bar(var),
            },
        );
    }
    for (name, var, ty) in [
        ("syminfo.ticker", HostVar::Ticker, Ty::Str),
        ("syminfo.tickerid", HostVar::TickerId, Ty::Str),
        ("syminfo.prefix", HostVar::Prefix, Ty::Str),
        ("syminfo.description", HostVar::Description, Ty::Str),
        ("syminfo.currency", HostVar::Currency, Ty::Str),
        ("syminfo.basecurrency", HostVar::BaseCurrency, Ty::Str),
        ("syminfo.type", HostVar::Type, Ty::Str),
        ("syminfo.mintick", HostVar::Mintick, Ty::Float),
        ("syminfo.pointvalue", HostVar::PointValue, Ty::Float),
        ("syminfo.timezone", HostVar::Timezone, Ty::Str),
        ("syminfo.session", HostVar::Session, Ty::Str),
        ("timeframe.period", HostVar::Period, Ty::Str),
        ("timeframe.multiplier", HostVar::Multiplier, Ty::Int),
        ("timeframe.isintraday", HostVar::IsIntraday, Ty::Bool),
        ("timeframe.isdaily", HostVar::IsDaily, Ty::Bool),
        ("timeframe.isweekly", HostVar::IsWeekly, Ty::Bool),
        ("timeframe.ismonthly", HostVar::IsMonthly, Ty::Bool),
        ("timeframe.isdwm", HostVar::IsDwm, Ty::Bool),
        ("timeframe.isminutes", HostVar::IsMinutes, Ty::Bool),
        ("timeframe.isseconds", HostVar::IsSeconds, Ty::Bool),
    ] {
        vars.insert(
            name,
            BVar {
                qt: simple(ty),
                imp: VarImpl::Host(var),
            },
        );
    }
    const HLC: &[BarVar] = &[BarVar::High, BarVar::Low, BarVar::Close];
    const CV: &[BarVar] = &[BarVar::Close, BarVar::Volume];
    const VWAP: &[BarVar] = &[BarVar::Hlc3, BarVar::Volume, BarVar::Time];
    for (name, kind, args) in [
        ("ta.tr", S::TrVar, HLC),
        ("ta.obv", S::Obv, CV),
        ("ta.vwap", S::Vwap, VWAP),
    ] {
        vars.insert(
            name,
            BVar {
                qt: series(Ty::Float),
                imp: VarImpl::State(kind, args),
            },
        );
    }

    let mut lit = |name: &'static str, v: Value| {
        let ty = match &v {
            Value::Int(_) => Ty::Int,
            Value::Float(_) => Ty::Float,
            Value::Bool(_) => Ty::Bool,
            Value::Color(_) => Ty::Color,
            _ => Ty::Str,
        };
        vars.insert(
            name,
            BVar {
                qt: QType::new(Qual::Const, ty),
                imp: VarImpl::Lit(v),
            },
        );
    };
    lit("math.pi", Value::Float(std::f64::consts::PI));
    lit("math.e", Value::Float(std::f64::consts::E));
    lit("math.phi", Value::Float(1.618_033_988_749_895));
    lit("math.rphi", Value::Float(0.618_033_988_749_895));
    for (name, rgb) in COLORS {
        lit(name, Value::Color((rgb << 8) | 0xFF));
    }
    for (ns, names) in [
        (
            "plot.style_",
            &[
                "line",
                "linebr",
                "stepline",
                "stepline_diamond",
                "steplinebr",
                "histogram",
                "cross",
                "area",
                "areabr",
                "columns",
                "circles",
            ][..],
        ),
        ("plot.linestyle_", &["solid", "dashed", "dotted"][..]),
        ("hline.style_", &["solid", "dotted", "dashed"][..]),
        (
            "shape.",
            &[
                "xcross",
                "cross",
                "triangleup",
                "triangledown",
                "flag",
                "circle",
                "arrowup",
                "arrowdown",
                "labelup",
                "labeldown",
                "square",
                "diamond",
            ][..],
        ),
        (
            "location.",
            &["abovebar", "belowbar", "top", "bottom", "absolute"][..],
        ),
        (
            "size.",
            &["auto", "tiny", "small", "normal", "large", "huge"][..],
        ),
        (
            "format.",
            &["inherit", "price", "volume", "percent", "mintick"][..],
        ),
        ("scale.", &["right", "left", "none"][..]),
        ("order.", &["ascending", "descending"][..]),
        (
            "alert.freq_",
            &["all", "once_per_bar", "once_per_bar_close"][..],
        ),
        (
            "strategy.",
            &["long", "short", "fixed", "cash", "percent_of_equity"][..],
        ),
        (
            "strategy.commission.",
            &["percent", "cash_per_contract", "cash_per_order"][..],
        ),
        ("strategy.oca.", &["none", "cancel", "reduce"][..]),
        ("strategy.direction.", &["all", "long", "short"][..]),
        (
            "currency.",
            &[
                "NONE", "USD", "EUR", "GBP", "JPY", "CHF", "CAD", "AUD", "NZD", "CNY", "HKD",
                "SGD", "SEK", "NOK", "DKK", "PLN", "CZK", "HUF", "TRY", "ZAR", "MXN", "BRL", "INR",
                "KRW", "RUB", "ILS", "BTC", "ETH", "USDT", "USDC",
            ][..],
        ),
    ] {
        for n in names {
            let full: &'static str = Box::leak(format!("{ns}{n}").into_boxed_str());
            lit(full, Value::str(n));
        }
    }
    for (name, v) in drawing::constants() {
        lit(name, v);
    }
    for (name, kind, f) in drawing::all_vars() {
        vars.insert(
            name,
            BVar {
                qt: QType::new(Qual::Series, Ty::Array(Box::new(Ty::Obj(kind)))),
                imp: VarImpl::Draw(name, f),
            },
        );
    }
    let extra_namespaces = crate::builtins_ext::extend_vars(&mut vars);
    let mut registry = Registry {
        fns,
        vars,
        namespaces: vec![
            "math",
            "ta",
            "str",
            "color",
            "input",
            "syminfo",
            "timeframe",
            "barstate",
            "plot",
            "hline",
            "shape",
            "location",
            "size",
            "format",
            "scale",
            "display",
            "strategy",
            "currency",
            "alert",
            "order",
            "array",
            "matrix",
            "map",
        ],
    };
    registry.namespaces.extend(extra_namespaces);
    registry.namespaces.extend(drawing::NAMESPACES);
    registry
}

/// Named colours (`color.*`), `0xRRGGBB`. Values follow the public Pine reference.
const COLORS: [(&str, u32); 17] = [
    ("color.aqua", 0x00BCD4),
    ("color.black", 0x363A45),
    ("color.blue", 0x2196F3),
    ("color.fuchsia", 0xE040FB),
    ("color.gray", 0x787B86),
    ("color.green", 0x4CAF50),
    ("color.lime", 0x00E676),
    ("color.maroon", 0x880E4F),
    ("color.navy", 0x311B92),
    ("color.olive", 0x808000),
    ("color.orange", 0xFF9800),
    ("color.purple", 0x9C27B0),
    ("color.red", 0xFF5252),
    ("color.silver", 0xB2B5BE),
    ("color.teal", 0x00897B),
    ("color.white", 0xFFFFFF),
    ("color.yellow", 0xFFEB3B),
];
