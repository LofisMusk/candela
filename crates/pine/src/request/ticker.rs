//! Ticker ids for `request.*`: `syminfo.tickerid`-style strings and the
//! `ticker.*` functions that build them.
//!
//! A plain ticker id is `PREFIX:TICKER` (`BINANCE:BTCUSDT`). Modifiers
//! (extended session, adjustments, Heikin Ashi) are encoded as `=` followed by
//! a small JSON object with sorted keys, e.g.
//! `={"session":"extended","symbol":"ALPACA:AAPL"}` or
//! `={"symbol":"BINANCE:BTCUSDT","type":"heikinashi"}`; Renko and the other
//! chart types add their settings (`param`, `style`, …). Scripts treat ticker
//! ids as opaque strings, so only `request.*` and `ticker.*` read them.

use crate::builtins::Impl;
use crate::types::Value;
use candela_ta::charttypes::{Built, Size};

type R = Result<Value, String>;
type Row = (&'static str, &'static str, &'static str, Impl);

/// Chart type of a ticker id (`ticker.heikinashi`, …).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ChartType {
    Standard,
    HeikinAshi,
    /// Renko, line break, Kagi or point & figure.
    Built(Built),
}

/// A decoded ticker id.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TickerId {
    /// `PREFIX:TICKER` (prefix may be empty for a bare ticker).
    pub symbol: String,
    pub session: Option<String>,
    pub adjustment: Option<String>,
    pub backadjustment: Option<String>,
    pub settlement_as_close: Option<String>,
    pub chart: ChartType,
}

impl TickerId {
    pub fn plain(symbol: &str) -> TickerId {
        TickerId {
            symbol: symbol.to_owned(),
            session: None,
            adjustment: None,
            backadjustment: None,
            settlement_as_close: None,
            chart: ChartType::Standard,
        }
    }

    /// Parses a ticker id; `Err` for malformed `={...}` strings.
    pub fn parse(s: &str) -> Result<TickerId, String> {
        let s = s.trim();
        let Some(body) = s.strip_prefix('=') else {
            return Ok(TickerId::plain(s));
        };
        let pairs = parse_object(body).ok_or_else(|| format!("invalid ticker id \"{s}\""))?;
        let mut t = TickerId::plain("");
        if let Some((_, kind)) = pairs.iter().find(|(k, _)| k == "type") {
            t.chart = chart_type(kind, &pairs)?;
        }
        for (k, v) in pairs {
            match k.as_str() {
                "symbol" => t.symbol = v,
                "session" => t.session = Some(v),
                "adjustment" => t.adjustment = Some(v),
                "backadjustment" => t.backadjustment = Some(v),
                "settlement_as_close" => t.settlement_as_close = Some(v),
                _ => {}
            }
        }
        if t.symbol.is_empty() {
            return Err(format!("invalid ticker id \"{s}\": no symbol"));
        }
        Ok(t)
    }

    fn has_modifiers(&self) -> bool {
        self.session.is_some()
            || self.adjustment.is_some()
            || self.backadjustment.is_some()
            || self.settlement_as_close.is_some()
            || self.chart != ChartType::Standard
    }

    /// The ticker id string (plain when there are no modifiers).
    pub fn encode(&self) -> String {
        if !self.has_modifiers() {
            return self.symbol.clone();
        }
        let mut pairs: Vec<(&str, &str)> = [
            ("adjustment", &self.adjustment),
            ("backadjustment", &self.backadjustment),
            ("session", &self.session),
            ("settlement_as_close", &self.settlement_as_close),
        ]
        .into_iter()
        .filter_map(|(k, v)| v.as_deref().map(|v| (k, v)))
        .collect();
        pairs.push(("symbol", &self.symbol));
        let chart = chart_pairs(self.chart);
        pairs.extend(chart.iter().map(|(k, v)| (*k, v.as_str())));
        pairs.sort_by(|a, b| a.0.cmp(b.0));
        let body: Vec<String> = pairs
            .iter()
            .map(|(k, v)| format!("\"{k}\":\"{}\"", escape(v)))
            .collect();
        format!("={{{}}}", body.join(","))
    }

    /// Names the requested context: the symbol and the chart type (session and
    /// adjustments do not change the bars Candela has).
    pub fn context_name(&self) -> String {
        TickerId {
            chart: self.chart,
            ..TickerId::plain(&self.symbol)
        }
        .encode()
    }

    /// Adds the chart's prefix to a bare ticker (`"ETHUSDT"` on a Binance
    /// chart is `BINANCE:ETHUSDT`) and upper-cases the prefix.
    pub fn normalize(&mut self, chart_prefix: &str) {
        let sym = self.symbol.trim();
        self.symbol = match sym.split_once(':') {
            Some((p, t)) if !p.is_empty() => format!("{}:{}", p.to_ascii_uppercase(), t),
            Some((_, t)) => qualify(chart_prefix, t),
            None => qualify(chart_prefix, sym),
        };
    }
}

/// The settings of a chart type as ticker id pairs.
fn chart_pairs(c: ChartType) -> Vec<(&'static str, String)> {
    fn size(s: Size) -> [(&'static str, String); 2] {
        let (style, param) = match s {
            Size::Atr(n) => ("ATR", n.to_string()),
            Size::Fixed(x) => ("Traditional", x.to_string()),
            Size::Percent(x) => ("PercentageLTP", x.to_string()),
        };
        [("style", style.to_owned()), ("param", param)]
    }
    let mut out = Vec::new();
    let name = match c {
        ChartType::Standard => return out,
        ChartType::HeikinAshi => "heikinashi",
        ChartType::Built(b) => match b {
            Built::Renko {
                size: s,
                wicks,
                ohlc,
            } => {
                out.extend(size(s));
                out.push(("wicks", wicks.to_string()));
                out.push(("source", if ohlc { "OHLC" } else { "Close" }.to_owned()));
                "renko"
            }
            Built::LineBreak { lines } => {
                out.push(("lines", lines.to_string()));
                "linebreak"
            }
            Built::Kagi { reversal } => {
                out.extend(size(reversal));
                "kagi"
            }
            Built::PointFigure {
                size: s,
                high_low,
                reversal,
            } => {
                out.extend(size(s));
                out.push(("source", if high_low { "hl" } else { "close" }.to_owned()));
                out.push(("reversal", reversal.to_string()));
                "pointfigure"
            }
        },
    };
    out.push(("type", name.to_owned()));
    out
}

/// The chart type `kind` with the settings in `pairs`.
fn chart_type(kind: &str, pairs: &[(String, String)]) -> Result<ChartType, String> {
    let get = |k: &str| {
        pairs
            .iter()
            .find(|(n, _)| n == k)
            .map_or("", |(_, v)| v.as_str())
    };
    let num = |k: &str| get(k).parse::<f64>().unwrap_or(f64::NAN);
    Ok(ChartType::Built(match kind {
        "heikinashi" => return Ok(ChartType::HeikinAshi),
        "renko" => Built::Renko {
            size: size(get("style"), num("param"))?,
            wicks: get("wicks") == "true",
            ohlc: renko_source(get("source"))?,
        },
        "linebreak" => Built::LineBreak {
            lines: whole("number_of_lines", num("lines"))?,
        },
        "kagi" => Built::Kagi {
            reversal: size(get("style"), num("param"))?,
        },
        "pointfigure" => Built::PointFigure {
            size: size(get("style"), num("param"))?,
            high_low: pf_source(get("source"))?,
            reversal: whole("reversal", num("reversal"))?,
        },
        other => {
            return Err(format!("unsupported chart type \"{other}\" in a ticker id"));
        }
    }))
}

/// A box or reversal size from `style` and `param`.
fn size(style: &str, param: f64) -> Result<Size, String> {
    match style {
        "ATR" => whole("param", param).map(Size::Atr),
        "Traditional" if param > 0.0 && param.is_finite() => Ok(Size::Fixed(param)),
        "PercentageLTP" if param > 0.0 && param < 100.0 => Ok(Size::Percent(param)),
        "Traditional" => Err(format!("'param' must be a positive price, got {param}")),
        "PercentageLTP" => Err(format!(
            "'param' must be a percentage between 0 and 100, got {param}"
        )),
        _ => Err(format!(
            "invalid style \"{style}\"; use \"ATR\", \"Traditional\" or \"PercentageLTP\""
        )),
    }
}

/// A count of 1 to 5000.
fn whole(name: &str, x: f64) -> Result<usize, String> {
    if (1.0..=5000.0).contains(&x) {
        Ok(x as usize)
    } else {
        Err(format!("'{name}' must be a whole number from 1, got {x}"))
    }
}

fn renko_source(s: &str) -> Result<bool, String> {
    match s {
        "Close" => Ok(false),
        "OHLC" => Ok(true),
        _ => Err(format!("invalid source \"{s}\"; use \"Close\" or \"OHLC\"")),
    }
}

fn pf_source(s: &str) -> Result<bool, String> {
    match s {
        "close" => Ok(false),
        "hl" => Ok(true),
        _ => Err(format!("invalid source \"{s}\"; use \"hl\" or \"close\"")),
    }
}

fn qualify(prefix: &str, ticker: &str) -> String {
    if prefix.is_empty() {
        ticker.to_owned()
    } else {
        format!("{}:{ticker}", prefix.to_ascii_uppercase())
    }
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Parses `{"k":"v",...}` with string values only.
fn parse_object(s: &str) -> Option<Vec<(String, String)>> {
    let s = s.trim().strip_prefix('{')?.strip_suffix('}')?;
    let mut out = Vec::new();
    let mut chars = s.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| c.is_whitespace() || *c == ',') {
            chars.next();
        }
        if chars.peek().is_none() {
            return Some(out);
        }
        let k = string(&mut chars)?;
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        if chars.next()? != ':' {
            return None;
        }
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        let v = string(&mut chars)?;
        out.push((k, v));
    }
}

fn string(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<String> {
    if chars.next()? != '"' {
        return None;
    }
    let mut out = String::new();
    loop {
        match chars.next()? {
            '"' => return Some(out),
            '\\' => out.push(chars.next()?),
            c => out.push(c),
        }
    }
}

// ---------- ticker.* functions ----------

fn arg(a: &[Value], i: usize) -> Option<&str> {
    match a.get(i) {
        Some(Value::Str(s)) => Some(s),
        _ => None,
    }
}

fn opt(a: &[Value], i: usize) -> Option<String> {
    arg(a, i).filter(|s| !s.is_empty()).map(str::to_owned)
}

/// Keeps a modifier only when it changes something (`session.regular`,
/// `adjustment.none` and the `inherit` settings are the defaults).
fn modifiers(t: &mut TickerId, a: &[Value], from: usize) {
    if let Some(s) = opt(a, from) {
        t.session = (s != "regular").then_some(s);
    }
    if let Some(s) = opt(a, from + 1) {
        t.adjustment = (s != "none").then_some(s);
    }
    if let Some(s) = opt(a, from + 2) {
        t.backadjustment = (s != "inherit").then_some(s);
    }
    if let Some(s) = opt(a, from + 3) {
        t.settlement_as_close = (s != "inherit").then_some(s);
    }
}

fn parsed(a: &[Value], i: usize) -> Result<Option<TickerId>, String> {
    match arg(a, i) {
        Some(s) => TickerId::parse(s).map(Some),
        None => Ok(None),
    }
}

/// `ticker.new(prefix, ticker, session, adjustment, backadjustment, settlement_as_close)`.
fn new(a: &[Value]) -> R {
    let (Some(prefix), Some(ticker)) = (arg(a, 0), arg(a, 1)) else {
        return Ok(Value::Na);
    };
    let mut t = TickerId::plain(&qualify(prefix, ticker));
    modifiers(&mut t, a, 2);
    Ok(Value::str(&t.encode()))
}

/// `ticker.modify(tickerid, session, adjustment, backadjustment, settlement_as_close)`.
fn modify(a: &[Value]) -> R {
    let Some(mut t) = parsed(a, 0)? else {
        return Ok(Value::Na);
    };
    modifiers(&mut t, a, 1);
    Ok(Value::str(&t.encode()))
}

/// `ticker.standard(symbol)`: the plain `PREFIX:TICKER`.
fn standard(a: &[Value]) -> R {
    Ok(match parsed(a, 0)? {
        Some(t) => Value::str(&t.symbol),
        None => Value::Na,
    })
}

/// `syminfo.prefix(symbol)`: the part before the colon.
fn prefix_of(a: &[Value]) -> R {
    Ok(parsed(a, 0)?.map_or(Value::Na, |t| {
        Value::str(t.symbol.split_once(':').map_or("", |(p, _)| p))
    }))
}

/// `syminfo.ticker(symbol)`: the part after the colon.
fn ticker_of(a: &[Value]) -> R {
    Ok(parsed(a, 0)?.map_or(Value::Na, |t| {
        Value::str(t.symbol.split_once(':').map_or(&t.symbol, |(_, t)| t))
    }))
}

/// `ticker.inherit(from_tickerid, symbol)`: `symbol` with the modifiers of
/// `from_tickerid`.
fn inherit(a: &[Value]) -> R {
    let (Some(from), Some(sym)) = (parsed(a, 0)?, parsed(a, 1)?) else {
        return Ok(Value::Na);
    };
    let t = TickerId {
        symbol: sym.symbol,
        ..from
    };
    Ok(Value::str(&t.encode()))
}

/// `ticker.heikinashi(symbol)`.
fn heikinashi(a: &[Value]) -> R {
    let Some(mut t) = parsed(a, 0)? else {
        return Ok(Value::Na);
    };
    t.chart = ChartType::HeikinAshi;
    Ok(Value::str(&t.encode()))
}

/// The ticker id with another chart type (`na` if the id is `na`).
fn with_chart(a: &[Value], chart: Built) -> R {
    let Some(mut t) = parsed(a, 0)? else {
        return Ok(Value::Na);
    };
    t.chart = ChartType::Built(chart);
    Ok(Value::str(&t.encode()))
}

fn num(a: &[Value], i: usize) -> f64 {
    a.get(i).map_or(f64::NAN, Value::f64)
}

/// `ticker.renko(symbol, style, param, request_wicks, source)`.
fn renko(a: &[Value]) -> R {
    let kind = Built::Renko {
        size: size(arg(a, 1).unwrap_or("na"), num(a, 2))?,
        wicks: a.get(3).is_some_and(Value::truthy),
        ohlc: renko_source(arg(a, 4).unwrap_or("na"))?,
    };
    with_chart(a, kind)
}

/// `ticker.linebreak(symbol, number_of_lines)`.
fn linebreak(a: &[Value]) -> R {
    let lines = whole("number_of_lines", num(a, 1))?;
    with_chart(a, Built::LineBreak { lines })
}

/// `ticker.kagi(symbol, reversal)`: a fixed reversal.
fn kagi(a: &[Value]) -> R {
    let reversal = size("Traditional", num(a, 1))?;
    with_chart(a, Built::Kagi { reversal })
}

/// `ticker.kagi(symbol, param, style)`.
fn kagi_style(a: &[Value]) -> R {
    let reversal = size(arg(a, 2).unwrap_or("na"), num(a, 1))?;
    with_chart(a, Built::Kagi { reversal })
}

/// `ticker.pointfigure(symbol, source, style, param, reversal)`.
fn pointfigure(a: &[Value]) -> R {
    let kind = Built::PointFigure {
        high_low: pf_source(arg(a, 1).unwrap_or("na"))?,
        size: size(arg(a, 2).unwrap_or("na"), num(a, 3))?,
        reversal: whole("reversal", num(a, 4))?,
    };
    with_chart(a, kind)
}

/// Registry rows for `ticker.*` (merged by `builtins::build`). Arguments may
/// be `series` (v6); the result is as `simple` as the arguments, so ids built
/// from `simple` strings still work in non-dynamic requests.
pub(crate) fn rows() -> Vec<Row> {
    use Impl::Pure;
    let mods = "string session = na, string adjustment = na, \
                string backadjustment = na, string settlement_as_close = na";
    let new_sig: &'static str =
        Box::leak(format!("string prefix, string ticker, {mods}").into_boxed_str());
    let modify_sig: &'static str = Box::leak(format!("string tickerid, {mods}").into_boxed_str());
    vec![
        ("ticker.new", new_sig, "string", Pure(new)),
        ("ticker.modify", modify_sig, "string", Pure(modify)),
        (
            "ticker.standard",
            "string symbol = syminfo.tickerid",
            "string",
            Pure(standard),
        ),
        ("syminfo.prefix", "string symbol", "string", Pure(prefix_of)),
        ("syminfo.ticker", "string symbol", "string", Pure(ticker_of)),
        (
            "ticker.inherit",
            "string from_tickerid, string symbol",
            "string",
            Pure(inherit),
        ),
        (
            "ticker.heikinashi",
            "string symbol",
            "string",
            Pure(heikinashi),
        ),
        (
            "ticker.renko",
            "string symbol, string style, float param, bool request_wicks = false, \
             string source = \"Close\"",
            "string",
            Pure(renko),
        ),
        (
            "ticker.linebreak",
            "string symbol, int number_of_lines",
            "string",
            Pure(linebreak),
        ),
        (
            "ticker.kagi",
            "string symbol, float reversal",
            "string",
            Pure(kagi),
        ),
        (
            "ticker.kagi",
            "string symbol, float param, string style",
            "string",
            Pure(kagi_style),
        ),
        (
            "ticker.pointfigure",
            "string symbol, string source, string style, float param, int reversal",
            "string",
            Pure(pointfigure),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: &str) -> Value {
        Value::str(x)
    }

    fn text(v: R) -> String {
        match v {
            Ok(Value::Str(s)) => s.to_string(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn plain_and_modified_ids() {
        assert_eq!(text(new(&[s("BINANCE"), s("ETHUSDT")])), "BINANCE:ETHUSDT");
        let ext = text(new(&[
            s("ALPACA"),
            s("AAPL"),
            s("extended"),
            s("dividends"),
        ]));
        assert_eq!(
            ext,
            r#"={"adjustment":"dividends","session":"extended","symbol":"ALPACA:AAPL"}"#
        );
        let t = TickerId::parse(&ext).unwrap();
        assert_eq!(t.symbol, "ALPACA:AAPL");
        assert_eq!(t.session.as_deref(), Some("extended"));
        assert_eq!(text(standard(&[s(&ext)])), "ALPACA:AAPL");
        // Defaults are not encoded.
        assert_eq!(text(new(&[s("A"), s("B"), s("regular"), s("none")])), "A:B");
    }

    #[test]
    fn parts_of_a_symbol() {
        for (id, prefix, ticker) in [("X:A", "X", "A"), ("A", "", "A")] {
            assert_eq!(text(prefix_of(&[s(id)])), prefix);
            assert_eq!(text(ticker_of(&[s(id)])), ticker);
            let ha = text(heikinashi(&[s(id)]));
            assert_eq!(text(ticker_of(&[s(&ha)])), ticker);
        }
        assert!(matches!(ticker_of(&[Value::Na]), Ok(Value::Na)));
    }

    #[test]
    fn heikinashi_and_inherit() {
        let ha = text(heikinashi(&[s("BINANCE:BTCUSDT")]));
        assert_eq!(ha, r#"={"symbol":"BINANCE:BTCUSDT","type":"heikinashi"}"#);
        assert_eq!(TickerId::parse(&ha).unwrap().chart, ChartType::HeikinAshi);
        let inh = text(inherit(&[s(&ha), s("BINANCE:ETHUSDT")]));
        assert_eq!(inh, r#"={"symbol":"BINANCE:ETHUSDT","type":"heikinashi"}"#);
        assert_eq!(
            text(modify(&[s("X:Y"), s("extended")])),
            r#"={"session":"extended","symbol":"X:Y"}"#
        );
    }

    #[test]
    fn chart_types_round_trip() {
        let n = Value::Float;
        for (id, want) in [
            (
                renko(&[
                    s("X:A"),
                    s("ATR"),
                    Value::Int(14),
                    Value::Bool(true),
                    s("OHLC"),
                ]),
                "={\"param\":\"14\",\"source\":\"OHLC\",\"style\":\"ATR\",\"symbol\":\"X:A\",\
                 \"type\":\"renko\",\"wicks\":\"true\"}",
            ),
            (
                linebreak(&[s("X:A"), Value::Int(3)]),
                "={\"lines\":\"3\",\"symbol\":\"X:A\",\"type\":\"linebreak\"}",
            ),
            (
                kagi(&[s("X:A"), n(2.5)]),
                "={\"param\":\"2.5\",\"style\":\"Traditional\",\"symbol\":\"X:A\",\"type\":\"kagi\"}",
            ),
            (
                pointfigure(&[s("X:A"), s("hl"), s("PercentageLTP"), n(0.5), Value::Int(3)]),
                "={\"param\":\"0.5\",\"reversal\":\"3\",\"source\":\"hl\",\
                 \"style\":\"PercentageLTP\",\"symbol\":\"X:A\",\"type\":\"pointfigure\"}",
            ),
        ] {
            let id = text(id);
            assert_eq!(id, want);
            assert_eq!(TickerId::parse(&id).unwrap().encode(), id);
            assert_eq!(text(standard(&[s(&id)])), "X:A");
        }
        assert_eq!(
            text(kagi_style(&[s("X:A"), n(2.5), s("Traditional")])),
            text(kagi(&[s("X:A"), n(2.5)]))
        );
        // Another chart type replaces the first one, settings included.
        let r = text(linebreak(&[s("X:A"), Value::Int(3)]));
        assert_eq!(text(heikinashi(&[s(&r)])), text(heikinashi(&[s("X:A")])));
        assert!(kagi(&[s("X:A"), n(0.0)]).unwrap_err().contains("positive"));
        assert!(linebreak(&[s("X:A"), Value::Na]).is_err());
        let e = kagi_style(&[s("X:A"), n(1.0), s("Box")]).unwrap_err();
        assert!(e.contains("invalid style"));
    }

    #[test]
    fn normalize_and_errors() {
        let mut t = TickerId::plain("ethusdt");
        t.normalize("binance");
        assert_eq!(t.symbol, "BINANCE:ethusdt");
        let mut t = TickerId::plain("yahoo:ES=F");
        t.normalize("BINANCE");
        assert_eq!(t.symbol, "YAHOO:ES=F");
        assert!(TickerId::parse("={nope").is_err());
        assert!(TickerId::parse(r#"={"symbol":"A:B","type":"renko"}"#).is_err());
    }
}
