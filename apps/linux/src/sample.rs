//! Made-up instruments with generated bars, for working without a server.

use candela_model::{Bar, Instrument, Symbol, Timeframe};
use serde_json::json;

/// Ticker, name, kind, price, tick size and session.
const SAMPLES: &[(&str, &str, &str, f64, f64, &str)] = &[
    (
        "AURORA",
        "Aurora Robotics",
        "stock",
        182.4,
        0.01,
        "0930-1600:23456",
    ),
    (
        "BOREAL",
        "Boreal Shipping",
        "stock",
        47.15,
        0.01,
        "0930-1600:23456",
    ),
    ("CINDER", "Cinder Coin", "crypto", 64_210.0, 0.01, "24x7"),
    ("DUNE", "Dune Energy Futures", "futures", 71.3, 0.25, "24x7"),
    ("EMBER", "Ember Token", "crypto", 0.0713, 0.00001, "24x7"),
    (
        "FJORD",
        "Fjord 50 Index",
        "index",
        5_120.0,
        0.1,
        "0930-1600:23456",
    ),
];

/// The instruments.
pub fn instruments() -> Vec<Instrument> {
    SAMPLES
        .iter()
        .filter_map(|&(ticker, name, kind, _, tick_size, session)| {
            serde_json::from_value(json!({
                "symbol": format!("SAMPLE:{ticker}"),
                "name": name,
                "kind": kind,
                "exchange": "SAMPLE",
                "currency": "USD",
                "tick_size": tick_size,
                "timezone": "Etc/UTC",
                "session": session,
            }))
            .ok()
        })
        .collect()
}

/// `n` bars ending at 2025-01-01T00:00Z, the same on every run.
pub fn bars(symbol: &Symbol, timeframe: Timeframe, n: usize) -> Vec<Bar> {
    let sample = SAMPLES.iter().find(|s| s.0 == symbol.ticker());
    let (first, tick) = sample.map_or((100.0, 0.01), |s| (s.3, s.4));
    let step = timeframe.nominal_ms();
    let mut state = symbol
        .ticker()
        .bytes()
        .fold(0x2545_F491_4F6C_DD1Du64 ^ step as u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3)
        });
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    // Longer bars move more.
    let size = 0.012 * (step as f64 / 3_600_000.0).sqrt().clamp(0.2, 5.0);
    let round = |v: f64| ((v / tick).round() * tick).max(tick);
    let end = 1_735_689_600_000 / step * step;
    let mut close = first;
    let mut bars: Vec<Bar> = (0..n)
        .map(|i| {
            // Backwards from the present, so that the last price is the instrument's.
            let open = close * (1.0 - (next() * 2.0 - 1.0) * size);
            let bar = Bar {
                time: end - i as i64 * step,
                open: round(open),
                high: round(open.max(close) * (1.0 + next() * size / 2.0)),
                low: round(open.min(close) * (1.0 - next() * size / 2.0)),
                close: round(close),
                volume: (500.0 + next() * 1500.0).round(),
            };
            close = open;
            bar
        })
        .collect();
    bars.reverse();
    bars
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_are_sound() {
        assert_eq!(instruments().len(), SAMPLES.len());
        for i in instruments() {
            let bars = bars(&i.symbol, Timeframe::Minutes(60), 500);
            assert_eq!(bars.len(), 500);
            assert!(bars.is_sorted_by(|a, b| a.time < b.time));
            for b in bars {
                assert!(b.low > 0.0 && b.low <= b.open.min(b.close), "{b:?}");
                assert!(b.high >= b.open.max(b.close), "{b:?}");
            }
        }
    }
}
