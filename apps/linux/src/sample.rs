//! Generated bars, until the app talks to a server.

use candela_chart::Bar;

const HOUR: i64 = 3_600_000;

/// `n` hourly bars ending at 2025-01-01T00:00Z, the same on every run.
pub fn bars(n: usize) -> Vec<Bar> {
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    let start = 1_735_689_600_000 - n as i64 * HOUR;
    let mut price = 100.0f64;
    (0..n)
        .map(|i| {
            let open = price;
            let close = (open * (1.0 + (next() * 2.0 - 1.0) * 0.012)).max(0.01);
            let high = open.max(close) * (1.0 + next() * 0.006);
            let low = open.min(close) * (1.0 - next() * 0.006);
            price = close;
            Bar {
                time: start + i as i64 * HOUR,
                open,
                high,
                low,
                close,
                volume: 500.0 + next() * 1500.0,
            }
        })
        .collect()
}
