//! Ticker ids for `request.*`: `syminfo.tickerid`-style strings and the
//! `ticker.*` functions that build them.
//!
//! A plain ticker id is `PREFIX:TICKER` (`BINANCE:BTCUSDT`). Modifiers
//! (extended session, adjustments, Heikin Ashi) are encoded as `=` followed by
//! a small JSON object with sorted keys, e.g.
//! `={"session":"extended","symbol":"ALPACA:AAPL"}` or
//! `={"symbol":"BINANCE:BTCUSDT","type":"heikinashi"}`. Scripts treat ticker
//! ids as opaque strings, so only `request.*` and `ticker.*` read them.

use crate::builtins::Impl;
use crate::types::Value;

type R = Result<Value, String>;
type Row = (&'static str, &'static str, &'static str, Impl);

/// Chart type of a ticker id (`ticker.heikinashi`, …).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ChartType {
    Standard,
    HeikinAshi,
}

/// A decoded ticker id.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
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
        for (k, v) in pairs {
            match k.as_str() {
                "symbol" => t.symbol = v,
                "session" => t.session = Some(v),
                "adjustment" => t.adjustment = Some(v),
                "backadjustment" => t.backadjustment = Some(v),
                "settlement_as_close" => t.settlement_as_close = Some(v),
                "type" => {
                    t.chart = match v.as_str() {
                        "heikinashi" => ChartType::HeikinAshi,
                        other => {
                            return Err(format!(
                                "unsupported chart type \"{other}\" in a ticker id"
                            ));
                        }
                    }
                }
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
        if self.chart == ChartType::HeikinAshi {
            pairs.push(("type", "heikinashi"));
        }
        pairs.sort_by(|a, b| a.0.cmp(b.0));
        let body: Vec<String> = pairs
            .iter()
            .map(|(k, v)| format!("\"{k}\":\"{}\"", escape(v)))
            .collect();
        format!("={{{}}}", body.join(","))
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
