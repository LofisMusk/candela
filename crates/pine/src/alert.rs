//! Alert primitives: `alertcondition()` metadata, `alert()` events and the
//! placeholder formatting of alert messages.
//!
//! The runtime only *reports* alerts; delivering them (and the frequency the
//! user picked for an `alertcondition` alert) is the host's job. See
//! `docs/pine.md#alerts` for the semantics.

use candela_model::Bar;
use serde::{Deserialize, Serialize};

use crate::Span;

/// The `freq` argument of `alert()`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertFreq {
    /// `alert.freq_all`: every call, on every update (confirmed or not).
    All,
    /// `alert.freq_once_per_bar` (the default): the first call of this
    /// `alert()` during a bar, on whichever update it happens. Tracked per
    /// call instance: an `alert()` inside a user function counts separately
    /// for each call site of the function.
    #[default]
    OncePerBar,
    /// `alert.freq_once_per_bar_close`: only calls made while the bar is
    /// confirmed (its closing update).
    OncePerBarClose,
}

impl AlertFreq {
    /// The Pine constant's string value (`"all"`, `"once_per_bar"`, `"once_per_bar_close"`).
    pub fn as_str(self) -> &'static str {
        match self {
            AlertFreq::All => "all",
            AlertFreq::OncePerBar => "once_per_bar",
            AlertFreq::OncePerBarClose => "once_per_bar_close",
        }
    }

    /// Parses the string value of an `alert.freq_*` constant.
    pub fn parse(s: &str) -> Option<AlertFreq> {
        Some(match s {
            "all" => AlertFreq::All,
            "once_per_bar" => AlertFreq::OncePerBar,
            "once_per_bar_close" => AlertFreq::OncePerBarClose,
            _ => return None,
        })
    }
}

/// One `alertcondition()` of the script (compile-time metadata).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertConditionInfo {
    /// Index into [`crate::ScriptOutput::alert_conditions`]; conditions are
    /// numbered in source order, so the id is stable for a given source.
    pub id: u32,
    /// `title` (empty if not given).
    pub title: String,
    /// `message` template (empty if not given); expand it with
    /// [`format_alert_message`].
    pub message: String,
    /// Where the call is in the source.
    pub span: Span,
}

/// One `alert()` call that triggered on a bar update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertEvent {
    /// The evaluated `message` (`na` becomes an empty string). Delivered as
    /// is: placeholders are not expanded in `alert()` messages.
    pub message: String,
    /// The call's frequency (already applied by the runtime).
    pub freq: AlertFreq,
    /// The `alert()` call in the source. A function that calls `alert()`
    /// reports the same span from each of its call sites (they are still
    /// separate alerts for `alert.freq_once_per_bar`).
    pub span: Span,
}

/// A plot value for the `{{plot_N}}` / `{{plot("title")}}` placeholders.
#[derive(Clone, Debug, PartialEq)]
pub struct AlertPlotValue {
    /// The output's `title`.
    pub title: String,
    /// Its value on the bar (`NaN` = `na`).
    pub value: f64,
}

/// Values for the placeholders of an alert message. Build one with
/// [`crate::Runtime::alert_placeholders`] or fill it in yourself.
#[derive(Clone, Debug, PartialEq)]
pub struct AlertPlaceholders {
    /// `{{ticker}}`: `syminfo.ticker`.
    pub ticker: String,
    /// `{{exchange}}`: `syminfo.prefix`.
    pub exchange: String,
    /// `{{interval}}`: the chart timeframe in Pine notation (`"60"`, `"D"`, …).
    pub interval: String,
    /// `{{open}}` … `{{volume}}` and `{{time}}` (bar open time).
    pub bar: Bar,
    /// `{{timenow}}`: when the alert fired (UTC ms, injected by the host).
    pub timenow: i64,
    /// `{{plot_N}}` is `plots[N]`; `{{plot("title")}}` the first entry with that title.
    pub plots: Vec<AlertPlotValue>,
}

/// Expands the placeholders of an alert message template.
///
/// Supported (case-sensitive, spaces inside the braces are ignored):
/// `{{ticker}}`, `{{exchange}}`, `{{interval}}`, `{{open}}`, `{{high}}`,
/// `{{low}}`, `{{close}}`, `{{volume}}`, `{{time}}`, `{{timenow}}`,
/// `{{plot_N}}` and `{{plot("title")}}` (also with single quotes). Numbers
/// use the shortest representation that round-trips (`100.7`, `1961`), `na`
/// is `NaN`; times are ISO 8601 UTC (`2024-01-01T00:00:00Z`). Anything else,
/// including unknown placeholders and plot numbers or titles that do not
/// exist, is left verbatim.
///
/// ```
/// use candela_model::Bar;
/// use candela_pine::{AlertPlaceholders, AlertPlotValue, format_alert_message};
/// let p = AlertPlaceholders {
///     ticker: "BTCUSDT".into(), exchange: "BINANCE".into(), interval: "60".into(),
///     bar: Bar { time: 1_704_067_200_000, open: 1.0, high: 2.0, low: 0.5, close: 1.5, volume: 10.0 },
///     timenow: 1_704_067_260_000,
///     plots: vec![AlertPlotValue { title: "RSI".into(), value: 71.25 }],
/// };
/// assert_eq!(
///     format_alert_message("{{exchange}}:{{ticker}} RSI {{plot(\"RSI\")}} at {{close}} {{time}} {{strategy.order.action}}", &p),
///     "BINANCE:BTCUSDT RSI 71.25 at 1.5 2024-01-01T00:00:00Z {{strategy.order.action}}",
/// );
/// ```
pub fn format_alert_message(template: &str, p: &AlertPlaceholders) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let raw = &after[..end];
        match placeholder(raw.trim(), p) {
            Some(v) => out.push_str(&v),
            None => {
                out.push_str("{{");
                out.push_str(raw);
                out.push_str("}}");
            }
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

fn placeholder(name: &str, p: &AlertPlaceholders) -> Option<String> {
    let b = &p.bar;
    Some(match name {
        "ticker" => p.ticker.clone(),
        "exchange" => p.exchange.clone(),
        "interval" => p.interval.clone(),
        "open" => number(b.open),
        "high" => number(b.high),
        "low" => number(b.low),
        "close" => number(b.close),
        "volume" => number(b.volume),
        "time" => iso8601(b.time),
        "timenow" => iso8601(p.timenow),
        _ => {
            if let Some(n) = name.strip_prefix("plot_") {
                if n.is_empty() || !n.bytes().all(|c| c.is_ascii_digit()) {
                    return None;
                }
                let i: usize = n.parse().ok()?;
                return p.plots.get(i).map(|v| number(v.value));
            }
            let arg = name.strip_prefix("plot(")?.strip_suffix(')')?.trim();
            let title = arg
                .strip_prefix('"')
                .and_then(|a| a.strip_suffix('"'))
                .or_else(|| arg.strip_prefix('\'').and_then(|a| a.strip_suffix('\'')))?;
            return p
                .plots
                .iter()
                .find(|v| v.title == title)
                .map(|v| number(v.value));
        }
    })
}

/// Shortest round-trip decimal form, `NaN` for `na`.
fn number(x: f64) -> String {
    if x.is_nan() {
        "NaN".to_owned()
    } else if x == 0.0 {
        "0".to_owned()
    } else {
        format!("{x}")
    }
}

/// `YYYY-MM-DDTHH:MM:SSZ` for UTC milliseconds (seconds truncated toward the
/// past). Uses the days-to-civil algorithm for the proleptic Gregorian
/// calendar, so it needs no time zone database.
pub(crate) fn iso8601(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        sod / 3600,
        sod % 3600 / 60,
        sod % 60
    )
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn ctx() -> AlertPlaceholders {
        AlertPlaceholders {
            ticker: "AAPL".into(),
            exchange: "NASDAQ".into(),
            interval: "D".into(),
            bar: Bar {
                time: 1_709_164_800_000, // 2024-02-29 00:00:00 UTC
                open: 180.5,
                high: 182.25,
                low: 179.0,
                close: 181.0,
                volume: 1_234_567.0,
            },
            timenow: 1_709_251_199_999, // 2024-02-29 23:59:59.999 UTC
            plots: vec![
                AlertPlotValue {
                    title: "Fast".into(),
                    value: 1.0 / 3.0,
                },
                AlertPlotValue {
                    title: "Slow".into(),
                    value: f64::NAN,
                },
                AlertPlotValue {
                    title: "Fast".into(),
                    value: 9.0,
                },
            ],
        }
    }

    #[test]
    fn bar_and_symbol_placeholders() {
        let p = ctx();
        assert_eq!(
            format_alert_message(
                "{{exchange}}:{{ticker}} {{interval}} o={{open}} h={{high}} l={{low}} c={{close}} v={{volume}}",
                &p
            ),
            "NASDAQ:AAPL D o=180.5 h=182.25 l=179 c=181 v=1234567"
        );
        assert_eq!(
            format_alert_message("{{time}} / {{timenow}}", &p),
            "2024-02-29T00:00:00Z / 2024-02-29T23:59:59Z"
        );
    }

    #[test]
    fn plot_placeholders() {
        let p = ctx();
        assert_eq!(
            format_alert_message("{{plot_0}} {{plot_1}} {{plot_2}}", &p),
            "0.3333333333333333 NaN 9"
        );
        // by title: the first match wins; both quote styles; spaces are ignored
        assert_eq!(
            format_alert_message("{{plot(\"Fast\")}} {{ plot('Slow') }}", &p),
            "0.3333333333333333 NaN"
        );
    }

    #[test]
    fn unsupported_placeholders_stay_verbatim() {
        let p = ctx();
        for t in [
            "{{plot_3}}",
            "{{plot_}}",
            "{{plot_x}}",
            "{{plot_-1}}",
            "{{plot(\"Missing\")}}",
            "{{plot(Fast)}}",
            "{{Ticker}}",
            "{{strategy.order.action}}",
            "{{syminfo.currency}}",
            "{{}}",
            "{{ticker",
            "close}}",
            "{ticker}",
        ] {
            assert_eq!(format_alert_message(t, &p), t, "{t}");
        }
        assert_eq!(
            format_alert_message("{{ticker}} {{unknown}} {{ticker}}", &p),
            "AAPL {{unknown}} AAPL"
        );
        assert_eq!(format_alert_message("", &p), "");
        assert_eq!(format_alert_message("ünï {{ticker}}ç", &p), "ünï AAPLç");
    }

    #[test]
    fn negative_zero_and_tiny_numbers() {
        assert_eq!(number(-0.0), "0");
        assert_eq!(number(-2.5), "-2.5");
        assert_eq!(number(1e-7), "0.0000001");
        assert_eq!(number(f64::NAN), "NaN");
    }

    #[test]
    fn iso_dates() {
        assert_eq!(iso8601(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso8601(-1), "1969-12-31T23:59:59Z");
        assert_eq!(iso8601(951_782_400_000), "2000-02-29T00:00:00Z");
        assert_eq!(iso8601(4_102_444_799_000), "2099-12-31T23:59:59Z");
        assert_eq!(iso8601(1_704_067_200_000), "2024-01-01T00:00:00Z");
    }

    #[test]
    fn freq_names_round_trip() {
        for f in [
            AlertFreq::All,
            AlertFreq::OncePerBar,
            AlertFreq::OncePerBarClose,
        ] {
            assert_eq!(AlertFreq::parse(f.as_str()), Some(f));
        }
        assert_eq!(AlertFreq::parse("once"), None);
        assert_eq!(AlertFreq::default(), AlertFreq::OncePerBar);
    }
}
