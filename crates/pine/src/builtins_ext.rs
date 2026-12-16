//! Registry rows added for Pine v6 coverage (see `docs/pine-coverage.md`):
//! time and calendar functions, `timeframe.*`, `session.*`, more `barstate.*`,
//! `syminfo.*` and `ta.*`, `chart.*`, `input.*` variants, `log.*`,
//! `runtime.error`, `str.format_time` / `str.match`, `math.random` and
//! `max_bars_back`. Merged into the registry by `builtins::build`, so other
//! sessions can keep adding rows to `builtins.rs` without conflicts.

use std::collections::HashMap;

use crate::builtins::{BVar, BarVar, Impl, Spec, VarImpl};
use crate::hostfns::{self as h, ExtSpec as E, Part};
use crate::output::{InputKind, LogLevel};
use crate::state::StateKind;
use crate::state_ext::ExtKind as X;
use crate::types::{QType, Qual, Ty, Value};

type Row = (&'static str, &'static str, &'static str, Impl);

fn ext(k: X) -> Impl {
    Impl::State(StateKind::Ext(k))
}

fn spec(e: E) -> Impl {
    Impl::Spec(Spec::Ext(e))
}

/// Function rows, in the same notation as `builtins.rs`.
pub(crate) fn rows() -> Vec<Row> {
    use Impl::Pure;
    let mut rows: Vec<Row> = vec![
        // ---- time and calendar ----
        (
            "timestamp",
            "string dateString",
            "int",
            Pure(h::timestamp_str),
        ),
        (
            "timestamp",
            "string timezone, int year, int month, int day, int hour = 0, int minute = 0, int second = 0",
            "int",
            Pure(h::timestamp_tz),
        ),
        (
            "timestamp",
            "int year, int month, int day, int hour = 0, int minute = 0, int second = 0, \
             string $timezone = syminfo.timezone",
            "int",
            Pure(h::timestamp_exchange),
        ),
        (
            "str.format_time",
            "int time, string format = \"yyyy-MM-dd'T'HH:mm:ssZ\", string timezone = syminfo.timezone",
            "string",
            Pure(h::str_format_time),
        ),
        (
            "str.match",
            "string source, string regex",
            "string",
            Pure(h::str_match),
        ),
        // ---- timeframe ----
        (
            "timeframe.in_seconds",
            "simple string timeframe = timeframe.period",
            "simple int",
            Pure(h::tf_in_seconds),
        ),
        (
            "timeframe.from_seconds",
            "int seconds",
            "string",
            Pure(h::tf_from_seconds),
        ),
        (
            "timeframe.change",
            "simple string timeframe",
            "series bool",
            spec(E::TfChange),
        ),
        // ---- misc ----
        (
            "runtime.error",
            "series string message",
            "void",
            spec(E::RuntimeError),
        ),
        (
            "log.info",
            "series string formatString, any arg...",
            "void",
            spec(E::Log(LogLevel::Info)),
        ),
        (
            "log.warning",
            "series string formatString, any arg...",
            "void",
            spec(E::Log(LogLevel::Warning)),
        ),
        (
            "log.error",
            "series string formatString, any arg...",
            "void",
            spec(E::Log(LogLevel::Error)),
        ),
        (
            "max_bars_back",
            "series T var, const int num",
            "void",
            Pure(void),
        ),
        (
            "math.random",
            "series float min = 0, series float max = 1, simple int seed = na",
            "series float",
            ext(X::Random),
        ),
        // ---- ta ----
        (
            "ta.range",
            "series float source, simple int length",
            "series float",
            ext(X::Range),
        ),
        (
            "ta.max",
            "series float source",
            "series float",
            ext(X::AllMax),
        ),
        (
            "ta.min",
            "series float source",
            "series float",
            ext(X::AllMin),
        ),
        (
            "ta.mode",
            "series float source, simple int length",
            "series float",
            ext(X::Mode),
        ),
        (
            "ta.percentile_linear_interpolation",
            "series float source, simple int length, simple float percentage",
            "series float",
            ext(X::PercentileLinear),
        ),
        (
            "ta.percentile_nearest_rank",
            "series float source, simple int length, simple float percentage",
            "series float",
            ext(X::PercentileNearest),
        ),
        (
            "ta.rci",
            "series float source, simple int length",
            "series float",
            ext(X::Rci),
        ),
        (
            "ta.cmo",
            "series float source, simple int length",
            "series float",
            ext(X::Cmo),
        ),
        (
            "ta.change",
            "series int source, simple int length = 1",
            "series int",
            ext(X::ChangeInt),
        ),
        (
            "ta.change",
            "series bool source, simple int length = 1",
            "series bool",
            ext(X::ChangeBool),
        ),
        (
            "ta.valuewhen",
            "series bool condition, series int source, simple int occurrence",
            "series int",
            ext(X::ValueWhenAny),
        ),
        (
            "ta.valuewhen",
            "series bool condition, series bool source, simple int occurrence",
            "series bool",
            ext(X::ValueWhenAny),
        ),
        (
            "ta.valuewhen",
            "series bool condition, series string source, simple int occurrence",
            "series string",
            ext(X::ValueWhenAny),
        ),
        (
            "ta.valuewhen",
            "series bool condition, series color source, simple int occurrence",
            "series color",
            ext(X::ValueWhenAny),
        ),
        (
            "ta.vwap",
            "series float source, series bool anchor, series float $volume = volume",
            "series float",
            ext(X::VwapAnchored),
        ),
        (
            "ta.vwap",
            "series float source, series bool anchor, simple float stdev_mult, \
             series float $volume = volume",
            "series [float, float, float]",
            ext(X::VwapBands),
        ),
        // ---- inputs ----
        (
            "input.time",
            "const int defval, const string title = \"\", const string tooltip = \"\", \
             const string inline = \"\", const string group = \"\", const bool confirm = false, \
             const int display = display.all, const bool active = true",
            "input int",
            Impl::Input(Some(InputKind::Time)),
        ),
        (
            "input.price",
            "const float defval, const string title = \"\", const string tooltip = \"\", \
             const string inline = \"\", const string group = \"\", const bool confirm = false, \
             const int display = display.all, const bool active = true",
            "input float",
            Impl::Input(Some(InputKind::Price)),
        ),
        (
            "input.session",
            "const string defval, const string title = \"\", any options = na, \
             const string tooltip = \"\", const string inline = \"\", const string group = \"\", \
             const bool confirm = false, const int display = display.all, const bool active = true",
            "input string",
            Impl::Input(Some(InputKind::Session)),
        ),
        (
            "input.symbol",
            "const string defval, const string title = \"\", const string tooltip = \"\", \
             const string inline = \"\", const string group = \"\", const bool confirm = false, \
             const int display = display.all, const bool active = true",
            "input string",
            Impl::Input(Some(InputKind::Symbol)),
        ),
        (
            "input.text_area",
            "const string defval, const string title = \"\", const string tooltip = \"\", \
             const string group = \"\", const bool confirm = false, \
             const int display = display.all, const bool active = true",
            "input string",
            Impl::Input(Some(InputKind::TextArea)),
        ),
    ];
    // `time()` / `time_close()`: (timeframe, session, timezone, bars_back).
    for (name, close) in [("time", false), ("time_close", true)] {
        rows.push((
            name,
            "series string timeframe, series string session = \"\", \
             series string timezone = syminfo.timezone, series int bars_back = 0",
            "series int",
            spec(E::TimeFn { close }),
        ));
        rows.push((
            name,
            "series string timeframe, series string $session = \"\", \
             series string $timezone = syminfo.timezone, series int bars_back",
            "series int",
            spec(E::TimeFn { close }),
        ));
        rows.push((
            name,
            "series string timeframe, series string session, \
             series string $timezone = syminfo.timezone, series int bars_back",
            "series int",
            spec(E::TimeFn { close }),
        ));
    }
    for (name, f) in [
        ("year", h::year as crate::builtins::PureFn),
        ("month", h::month),
        ("weekofyear", h::weekofyear),
        ("dayofmonth", h::dayofmonth),
        ("dayofweek", h::dayofweek),
        ("hour", h::hour),
        ("minute", h::minute),
        ("second", h::second),
    ] {
        rows.push((
            name,
            "series int time, series string timezone = syminfo.timezone",
            "series int",
            Pure(f),
        ));
    }
    rows
}

fn void(_: &[Value]) -> Result<Value, String> {
    Ok(Value::Void)
}

/// Variables and constants; returns the new namespaces.
pub(crate) fn extend_vars(vars: &mut HashMap<&'static str, BVar>) -> Vec<&'static str> {
    let mut put = |name: &'static str, qual: Qual, ty: Ty, imp: VarImpl| {
        vars.insert(
            name,
            BVar {
                qt: QType::new(qual, ty),
                imp,
            },
        );
    };
    use Qual::{Const, Series, Simple};
    let sp = |e: E| VarImpl::Spec(Spec::Ext(e));
    for (name, e) in [
        ("last_bar_index", E::LastBarIndex),
        ("last_bar_time", E::LastBarTime),
        ("time_close", E::TimeClose),
        ("time_tradingday", E::TimeTradingDay),
        ("timenow", E::TimeNow),
        ("year", E::BarPart(Part::Year)),
        ("month", E::BarPart(Part::Month)),
        ("weekofyear", E::BarPart(Part::WeekOfYear)),
        ("dayofmonth", E::BarPart(Part::DayOfMonth)),
        ("dayofweek", E::BarPart(Part::DayOfWeek)),
        ("hour", E::BarPart(Part::Hour)),
        ("minute", E::BarPart(Part::Minute)),
        ("second", E::BarPart(Part::Second)),
    ] {
        put(name, Series, Ty::Int, sp(e));
    }
    for (name, e) in [
        ("barstate.islast", E::IsLast),
        ("barstate.ishistory", E::IsHistory),
        ("barstate.isrealtime", E::IsRealtime),
        ("barstate.isnew", E::IsNew),
        ("barstate.islastconfirmedhistory", E::IsLastConfirmedHistory),
        ("session.ismarket", E::SessionIsMarket),
        ("session.isfirstbar", E::SessionIsFirstBar),
        ("session.islastbar", E::SessionIsLastBar),
        ("session.isfirstbar_regular", E::SessionIsFirstBar),
        ("session.islastbar_regular", E::SessionIsLastBar),
    ] {
        put(name, Series, Ty::Bool, sp(e));
    }
    for name in ["session.ispremarket", "session.ispostmarket"] {
        put(name, Series, Ty::Bool, VarImpl::Lit(Value::Bool(false)));
    }
    put("timeframe.main_period", Simple, Ty::Str, sp(E::MainPeriod));
    put(
        "timeframe.isticks",
        Simple,
        Ty::Bool,
        VarImpl::Lit(Value::Bool(false)),
    );
    for (name, e, ty) in [
        ("syminfo.root", E::SymRoot, Ty::Str),
        ("syminfo.minmove", E::SymMinMove, Ty::Int),
        ("syminfo.pricescale", E::SymPriceScale, Ty::Int),
        ("syminfo.main_tickerid", E::SymMainTickerId, Ty::Str),
        ("syminfo.mincontract", E::SymMinContract, Ty::Float),
        ("syminfo.volumetype", E::SymVolumeType, Ty::Str),
        ("chart.bg_color", E::ChartBg, Ty::Color),
        ("chart.fg_color", E::ChartFg, Ty::Color),
    ] {
        put(name, Simple, ty, sp(e));
    }
    for (name, e) in [
        ("chart.left_visible_bar_time", E::ChartLeftTime),
        ("chart.right_visible_bar_time", E::ChartRightTime),
    ] {
        put(name, Series, Ty::Int, sp(e));
    }
    // Chart types: Candela only draws standard bars and candles.
    put(
        "chart.is_standard",
        Simple,
        Ty::Bool,
        VarImpl::Lit(Value::Bool(true)),
    );
    for name in [
        "chart.is_heikinashi",
        "chart.is_renko",
        "chart.is_linebreak",
        "chart.is_kagi",
        "chart.is_pnf",
        "chart.is_range",
    ] {
        put(name, Simple, Ty::Bool, VarImpl::Lit(Value::Bool(false)));
    }
    // Fundamental symbol data Candela has no source for: `na`.
    for (name, ty) in [
        ("syminfo.country", Ty::Str),
        ("syminfo.industry", Ty::Str),
        ("syminfo.sector", Ty::Str),
        ("syminfo.isin", Ty::Str),
        ("syminfo.current_contract", Ty::Str),
        ("syminfo.employees", Ty::Int),
        ("syminfo.shareholders", Ty::Int),
        ("syminfo.expiration_date", Ty::Int),
        ("syminfo.shares_outstanding_float", Ty::Float),
        ("syminfo.shares_outstanding_total", Ty::Float),
        ("syminfo.target_price_average", Ty::Float),
        ("syminfo.target_price_date", Ty::Int),
        ("syminfo.target_price_estimates", Ty::Float),
        ("syminfo.target_price_high", Ty::Float),
        ("syminfo.target_price_low", Ty::Float),
        ("syminfo.target_price_median", Ty::Float),
        ("syminfo.recommendations_buy", Ty::Int),
        ("syminfo.recommendations_buy_strong", Ty::Int),
        ("syminfo.recommendations_date", Ty::Int),
        ("syminfo.recommendations_hold", Ty::Int),
        ("syminfo.recommendations_sell", Ty::Int),
        ("syminfo.recommendations_sell_strong", Ty::Int),
        ("syminfo.recommendations_total", Ty::Int),
    ] {
        put(name, Simple, ty, VarImpl::Lit(Value::Na));
    }
    // Volume-based `ta.*` variables.
    use BarVar as B;
    const HLCV: &[BarVar] = &[B::High, B::Low, B::Close, B::Volume];
    const CV: &[BarVar] = &[B::Close, B::Volume];
    const HLC: &[BarVar] = &[B::High, B::Low, B::Close];
    const OHLCV: &[BarVar] = &[B::Open, B::High, B::Low, B::Close, B::Volume];
    for (name, k, bars) in [
        ("ta.accdist", X::Accdist, HLCV),
        ("ta.iii", X::Iii, HLCV),
        ("ta.nvi", X::Nvi, CV),
        ("ta.pvi", X::Pvi, CV),
        ("ta.pvt", X::Pvt, CV),
        ("ta.wad", X::Wad, HLC),
        ("ta.wvad", X::Wvad, OHLCV),
    ] {
        put(
            name,
            Series,
            Ty::Float,
            VarImpl::State(StateKind::Ext(k), bars),
        );
    }
    // Constants.
    for (i, day) in [
        "sunday",
        "monday",
        "tuesday",
        "wednesday",
        "thursday",
        "friday",
        "saturday",
    ]
    .iter()
    .enumerate()
    {
        let name: &'static str = Box::leak(format!("dayofweek.{day}").into_boxed_str());
        put(name, Const, Ty::Int, VarImpl::Lit(Value::Int(i as i64 + 1)));
    }
    for (name, v) in [
        ("session.regular", "regular"),
        ("session.extended", "extended"),
        // Arguments of request.* (wave 2); defined now so scripts that use
        // them fail on the request.* call with a clear message.
        ("barmerge.gaps_on", "gaps_on"),
        ("barmerge.gaps_off", "gaps_off"),
        ("barmerge.lookahead_on", "lookahead_on"),
        ("barmerge.lookahead_off", "lookahead_off"),
        ("adjustment.none", "none"),
        ("adjustment.splits", "splits"),
        ("adjustment.dividends", "dividends"),
        ("backadjustment.on", "on"),
        ("backadjustment.off", "off"),
        ("backadjustment.inherit", "inherit"),
        ("settlement_as_close.on", "on"),
        ("settlement_as_close.off", "off"),
        ("settlement_as_close.inherit", "inherit"),
        ("earnings.actual", "actual"),
        ("earnings.estimate", "estimate"),
        ("earnings.standardized", "standardized"),
        ("dividends.gross", "gross"),
        ("dividends.net", "net"),
        ("splits.numerator", "numerator"),
        ("splits.denominator", "denominator"),
    ] {
        put(name, Const, Ty::Str, VarImpl::Lit(Value::str(v)));
    }
    // `display.*` are bit flags so `display.all - display.status_line` works.
    for (name, v) in [
        ("display.none", 0),
        ("display.pane", DISPLAY_PANE),
        ("display.data_window", DISPLAY_DATA_WINDOW),
        ("display.status_line", DISPLAY_STATUS_LINE),
        ("display.price_scale", DISPLAY_PRICE_SCALE),
        ("display.pine_screener", DISPLAY_PINE_SCREENER),
        ("display.all", DISPLAY_ALL),
    ] {
        put(name, Const, Ty::Int, VarImpl::Lit(Value::Int(v)));
    }
    vec![
        "session",
        "chart",
        "dayofweek",
        "runtime",
        "log",
        "request",
        "ticker",
        "barmerge",
        "adjustment",
        "backadjustment",
        "settlement_as_close",
        "earnings",
        "dividends",
        "splits",
    ]
}

/// Bit flag of `display.pane` (Pine v6), as stored in the `display` prop of plots and inputs.
pub const DISPLAY_PANE: i64 = 1;
/// Bit flag of `display.data_window` (Pine v6), as stored in the `display` prop of plots and inputs.
pub const DISPLAY_DATA_WINDOW: i64 = 2;
/// Bit flag of `display.status_line` (Pine v6), as stored in the `display` prop of plots and inputs.
pub const DISPLAY_STATUS_LINE: i64 = 4;
/// Bit flag of `display.price_scale` (Pine v6), as stored in the `display` prop of plots and inputs.
pub const DISPLAY_PRICE_SCALE: i64 = 8;
/// Bit flag of `display.pine_screener` (Pine v6), as stored in the `display` prop of plots and inputs.
pub const DISPLAY_PINE_SCREENER: i64 = 16;
/// Bit flag of `display.all` (Pine v6), as stored in the `display` prop of plots and inputs.
pub const DISPLAY_ALL: i64 = 31;

/// A precise message for Pine v6 variables and constants that belong to
/// features not available yet, or `None` when the name is simply unknown.
pub(crate) fn unsupported_var(name: &str) -> Option<String> {
    let drawing = [
        "line.",
        "label.",
        "box.",
        "table.",
        "polyline.",
        "linefill.",
        "extend.",
        "xloc.",
        "yloc.",
        "font.",
        "text.",
        "position.",
    ];
    if drawing.iter().any(|p| name.starts_with(p)) {
        return Some(format!(
            "'{name}' is not supported yet: drawing objects are in progress"
        ));
    }
    if name.starts_with("order.") {
        return Some(format!(
            "'{name}' is not supported yet: it needs arrays (collections, in progress)"
        ));
    }
    None
}

/// A precise message for Pine v6 functions that exist but are not available
/// in Candela (yet), or `None` when the name is simply unknown.
pub(crate) fn unsupported(name: &str) -> Option<String> {
    let wave2 = "arrives with Pine compatibility wave 2 (see docs/pine-coverage.md)";
    let msg = match name {
        "request.security" | "request.security_lower_tf" => {
            format!("'{name}' is not supported yet: other symbols and timeframes {wave2}")
        }
        "request.financial"
        | "request.economic"
        | "request.earnings"
        | "request.dividends"
        | "request.splits"
        | "request.quandl"
        | "request.currency_rate"
        | "request.seed"
        | "request.footprint" => format!(
            "'{name}' is not available: Candela has no data source for it (fundamental, \
             economic and alternative data are not provided by the market data gateway)"
        ),
        n if n.starts_with("ticker.") => {
            format!("'{name}' is not supported yet: tickers for request.* {wave2}")
        }
        n if n.starts_with("array.")
            || n.starts_with("matrix.")
            || n.starts_with("map.")
            || n == "str.split"
            || n == "ta.pivot_point_levels"
            || n == "input.enum" =>
        {
            format!(
                "'{name}' is not supported yet: it needs arrays, maps, matrices or enums \
                 (collections, in progress)"
            )
        }
        n if [
            "line.",
            "label.",
            "box.",
            "table.",
            "polyline.",
            "linefill.",
            "chart.point.",
        ]
        .iter()
        .any(|p| n.starts_with(p)) =>
        {
            format!("'{name}' is not supported yet: drawing objects are in progress")
        }
        _ => return None,
    };
    Some(msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_flags_add_up() {
        assert_eq!(
            DISPLAY_PANE
                + DISPLAY_DATA_WINDOW
                + DISPLAY_STATUS_LINE
                + DISPLAY_PRICE_SCALE
                + DISPLAY_PINE_SCREENER,
            DISPLAY_ALL
        );
    }

    #[test]
    fn unsupported_messages() {
        assert!(unsupported("request.security").is_some_and(|m| m.contains("wave 2")));
        assert!(unsupported("request.financial").is_some_and(|m| m.contains("no data source")));
        assert!(unsupported("array.new_float").is_some_and(|m| m.contains("collections")));
        assert!(unsupported("label.new").is_some_and(|m| m.contains("drawing")));
        assert!(unsupported("nope").is_none());
    }
}
