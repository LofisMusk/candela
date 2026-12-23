//! Symbols, timeframes and numbers as text, by the rules of the web app
//! (`apps/web/src/market/format.ts`).

use candela_model::{Symbol, Timeframe};

/// Toolbar label of a timeframe: `60` is `1h`, `1D` is `D`.
pub fn timeframe_label(tf: Timeframe) -> String {
    let one = |n: u32, unit: &str| match n {
        1 => unit.to_owned(),
        _ => format!("{n}{unit}"),
    };
    match tf {
        Timeframe::Seconds(n) => format!("{n}s"),
        Timeframe::Minutes(n) if n % 60 == 0 => format!("{}h", n / 60),
        Timeframe::Minutes(n) => format!("{n}m"),
        Timeframe::Days(n) => one(n, "D"),
        Timeframe::Weeks(n) => one(n, "W"),
        Timeframe::Months(n) => one(n, "M"),
    }
}

/// What people type on the chart: `5`, `1h`, `4H`, `d`, `2w`, `30s`. `m` is minutes and `M`
/// months.
pub fn parse_timeframe(input: &str) -> Option<Timeframe> {
    let input = input.trim();
    let digits = input.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let n = match digits {
        "" => 1,
        _ => digits.parse().ok().filter(|&n| n > 0)?,
    };
    match &input[digits.len()..] {
        "" if !digits.is_empty() && n <= 1440 => Some(Timeframe::Minutes(n)),
        "m" if n <= 1440 => Some(Timeframe::Minutes(n)),
        "h" | "H" if n <= 24 => Some(Timeframe::Minutes(n * 60)),
        "s" | "S" if n < 60 => Some(Timeframe::Seconds(n)),
        "d" | "D" => Some(Timeframe::Days(n)),
        "w" | "W" => Some(Timeframe::Weeks(n)),
        "M" => Some(Timeframe::Months(n)),
        _ => None,
    }
}

/// Decimals needed to show prices at `tick` (0.01: 2, 0.25: 2).
pub fn decimals_for_tick(tick: f64) -> usize {
    if !tick.is_finite() || tick <= 0.0 {
        return 2;
    }
    (0..=10)
        .find(|&d| {
            let scaled = tick * 10f64.powi(d);
            (scaled - scaled.round()).abs() < 1e-9 * scaled.max(1.0)
        })
        .map_or(10, |d| d as usize)
}

/// A price with thin spaces between thousands: `97 412.30`.
pub fn price(value: f64, decimals: usize) -> String {
    let text = format!("{:.decimals$}", value.abs());
    let (whole, fraction) = text.split_at(text.find('.').unwrap_or(text.len()));
    let mut out = String::new();
    if value < 0.0 && text.bytes().any(|b| (b'1'..=b'9').contains(&b)) {
        out.push('−');
    }
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push('\u{2009}');
        }
        out.push(c);
    }
    out + fraction
}

fn sign(value: f64) -> &'static str {
    match value {
        v if v > 0.0 => "+",
        v if v < 0.0 => "−",
        _ => "",
    }
}

/// A change with its sign: `+1.24`.
pub fn change(value: f64, decimals: usize) -> String {
    sign(value).to_owned() + &price(value.abs(), decimals)
}

/// A percentage with its sign: `−0.50%`.
pub fn percent(value: f64) -> String {
    format!("{}{:.2}%", sign(value), value.abs())
}

/// The chart's title: `BTCUSDT · 1h · Renko · BINANCE`.
pub fn title(symbol: &Symbol, tf: Timeframe, chart_type: Option<&str>, exchange: &str) -> String {
    let venue = match exchange {
        "" => symbol.provider(),
        exchange => exchange,
    };
    let mut parts = vec![symbol.ticker().to_owned(), timeframe_label(tf)];
    parts.extend(chart_type.map(str::to_owned));
    parts.push(venue.to_owned());
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn timeframes() {
        for (typed, tf, label) in [
            ("5", "5", "5m"),
            ("60", "60", "1h"),
            ("90", "90", "90m"),
            ("4H", "240", "4h"),
            ("d", "1D", "D"),
            ("2w", "2W", "2W"),
            ("3m", "3", "3m"),
            ("3M", "3M", "3M"),
            ("30s", "30S", "30s"),
        ] {
            let parsed = parse_timeframe(typed).unwrap();
            assert_eq!(parsed.to_string(), tf, "{typed}");
            assert_eq!(timeframe_label(parsed), label, "{typed}");
        }
        for typed in [
            "",
            "0",
            "x",
            "5x",
            "h5",
            "25h",
            "60s",
            "1441",
            "99999999999",
            "1.5h",
            "ż",
        ] {
            assert_eq!(parse_timeframe(typed), None, "{typed}");
        }
    }

    #[test]
    fn numbers() {
        assert_eq!(price(97_412.3, 2), "97\u{2009}412.30");
        assert_eq!(price(1_234_567.0, 0), "1\u{2009}234\u{2009}567");
        assert_eq!(price(-0.5, 1), "−0.5");
        assert_eq!(price(-0.001, 2), "0.00");
        assert_eq!(change(1.24, 2), "+1.24");
        assert_eq!(change(0.0, 2), "0.00");
        assert_eq!(percent(-0.5), "−0.50%");
        for (tick, decimals) in [(0.01, 2), (0.25, 2), (1.0, 0), (0.00001, 5), (0.0, 2)] {
            assert_eq!(decimals_for_tick(tick), decimals, "{tick}");
        }
    }

    #[test]
    fn titles() {
        let symbol: Symbol = "YAHOO:AAPL".parse().unwrap();
        let day = Timeframe::Days(1);
        assert_eq!(title(&symbol, day, None, "NASDAQ"), "AAPL · D · NASDAQ");
        assert_eq!(
            title(&symbol, day, Some("Renko"), ""),
            "AAPL · D · Renko · YAHOO"
        );
    }
}
