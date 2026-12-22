//! Tick generation and label formatting for both axes.

use candela_model::{Bar, TimestampMs};
use chrono::{DateTime, Datelike, Timelike, Utc};

use crate::time_scale::TimeScale;

/// The smallest "nice" step (1, 2, 2.5 or 5 times a power of ten) that is `>= raw`.
pub fn nice_step(raw: f64) -> f64 {
    if !raw.is_finite() || raw <= 0.0 {
        return f64::NAN;
    }
    let mag = 10f64.powf(raw.log10().floor());
    let norm = raw / mag;
    let nice = [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .find(|&n| n >= norm - 1e-9)
        .unwrap_or(10.0);
    nice * mag
}

/// Number of decimals needed to print multiples of `step` exactly (at most 10).
pub fn decimals_for_step(step: f64) -> usize {
    let step = step.abs();
    if !step.is_finite() || step == 0.0 {
        return 0;
    }
    (0..=10)
        .find(|&d| {
            let scaled = step * 10f64.powi(d as i32);
            (scaled - scaled.round()).abs() < 1e-6 * scaled.max(1.0)
        })
        .unwrap_or(10)
}

/// Decimals for showing a single price when no instrument precision is known: 2 for prices
/// of 1 and above, otherwise enough for four significant digits (at most 10).
pub fn auto_decimals(price: f64) -> usize {
    let p = price.abs();
    if !p.is_finite() || p >= 1.0 || p == 0.0 {
        2
    } else {
        ((-p.log10()).ceil() as usize + 3).min(10)
    }
}

/// Thousands separator in price labels: a thin space (U+2009), as in the web app's lists.
pub const THOUSANDS_SEPARATOR: char = '\u{2009}';

/// Formats `v` with exactly `decimals` decimals, without a negative zero, grouping the
/// integer part in thousands with [`THOUSANDS_SEPARATOR`] (`83321.81` -> `83 321.81`).
pub fn format_fixed(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    let s = if s.starts_with('-') && s[1..].chars().all(|c| c == '0' || c == '.') {
        &s[1..]
    } else {
        &s[..]
    };
    let (sign, rest) = s.strip_prefix('-').map_or(("", s), |r| ("-", r));
    let (int, frac) = rest.find('.').map_or((rest, ""), |i| rest.split_at(i));
    // `inf`/`NaN` and short numbers stay as they are
    if !int.bytes().all(|b| b.is_ascii_digit()) || int.len() <= 3 {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + int.len() / 3 * 3);
    out.push_str(sign);
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(THOUSANDS_SEPARATOR);
        }
        out.push(c);
    }
    out.push_str(frac);
    out
}

/// One labelled tick on the time axis.
#[derive(Debug, Clone, PartialEq)]
pub struct TimeTick {
    /// Bar index of the tick.
    pub index: usize,
    /// X coordinate (logical px, relative to the pane) of the bar centre.
    pub x: f64,
    /// Formatted label.
    pub label: String,
    /// How significant the boundary is (year > month > day > intraday).
    pub weight: u8,
}

const WEIGHT_YEAR: u8 = 70;
const WEIGHT_MONTH: u8 = 60;
const WEIGHT_DAY: u8 = 50;

fn utc(t: TimestampMs) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp_millis(t)
}

/// How significant the time boundary between `prev` and `cur` is.
fn boundary_weight(prev: Option<TimestampMs>, cur: TimestampMs) -> u8 {
    let Some(c) = utc(cur) else { return 0 };
    let Some(prev) = prev else {
        // The very first bar: label it with its day.
        return WEIGHT_DAY;
    };
    if let Some(p) = utc(prev) {
        if p.year() != c.year() {
            return WEIGHT_YEAR;
        }
        if p.month() != c.month() {
            return WEIGHT_MONTH;
        }
        if p.day() != c.day() {
            return WEIGHT_DAY;
        }
    }
    let minute = c.hour() * 60 + c.minute();
    match minute {
        m if m % 360 == 0 => 40,
        m if m % 60 == 0 => 30,
        m if m % 30 == 0 => 25,
        m if m % 15 == 0 => 20,
        m if m % 5 == 0 => 10,
        _ => 1,
    }
}

fn tick_label(t: TimestampMs, weight: u8) -> String {
    let Some(d) = utc(t) else {
        return String::new();
    };
    match weight {
        WEIGHT_YEAR => d.format("%Y").to_string(),
        WEIGHT_MONTH => d.format("%b").to_string(),
        WEIGHT_DAY => d.format("%-d").to_string(),
        _ => d.format("%H:%M").to_string(),
    }
}

/// Picks labelled ticks for the visible bars: more significant boundaries (new year, month,
/// day, round hours) win, and no two labels are closer than `min_spacing` pixels.
pub fn time_ticks(bars: &[Bar], scale: &TimeScale, min_spacing: f64) -> Vec<TimeTick> {
    let Some((from, to)) = scale.visible_range() else {
        return Vec::new();
    };
    let mut candidates: Vec<(u8, usize)> = (from..=to)
        .filter_map(|i| {
            let prev = i.checked_sub(1).map(|p| bars[p].time);
            // Bricks that one bar made share its time: only the first one has a boundary.
            (prev != Some(bars[i].time)).then(|| (boundary_weight(prev, bars[i].time), i))
        })
        .collect();
    candidates.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));

    let mut placed: Vec<f64> = Vec::new(); // sorted x positions
    let mut ticks = Vec::new();
    // Odd minutes only get a label when round 5-minute marks are far apart.
    let min_weight = if scale.bar_spacing() * 5.0 <= min_spacing * 2.0 {
        10
    } else {
        0
    };
    for (weight, index) in candidates {
        let x = scale.index_to_x(index as f64);
        if weight < min_weight || x < 0.0 || x > scale.width() {
            continue;
        }
        let pos = placed.partition_point(|&p| p < x);
        let left_ok = pos == 0 || x - placed[pos - 1] >= min_spacing;
        let right_ok = pos == placed.len() || placed[pos] - x >= min_spacing;
        if left_ok && right_ok {
            placed.insert(pos, x);
            ticks.push(TimeTick {
                index,
                x,
                label: tick_label(bars[index].time, weight),
                weight,
            });
        }
    }
    ticks.sort_by_key(|t| t.index);
    ticks
}

/// Full date (and time, for intraday series) shown in the crosshair's time label.
pub fn format_crosshair_time(t: TimestampMs, intraday: bool) -> String {
    let Some(d) = utc(t) else {
        return String::new();
    };
    if intraday {
        d.format("%a %d %b '%y %H:%M").to_string()
    } else {
        d.format("%a %d %b '%y").to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;
    const DAY: i64 = 86_400_000;

    fn bars(start: i64, step: i64, n: usize) -> Vec<Bar> {
        (0..n)
            .map(|i| Bar {
                time: start + step * i as i64,
                open: 1.0,
                high: 1.0,
                low: 1.0,
                close: 1.0,
                volume: 0.0,
            })
            .collect()
    }

    #[test]
    fn nice_steps() {
        assert_eq!(nice_step(0.7), 1.0);
        assert_eq!(nice_step(1.0), 1.0);
        assert_eq!(nice_step(1.3), 2.0);
        assert_eq!(nice_step(2.2), 2.5);
        assert_eq!(nice_step(3.0), 5.0);
        assert_eq!(nice_step(7.0), 10.0);
        assert!((nice_step(0.0013) - 0.002).abs() < 1e-15);
        assert_eq!(nice_step(1234.0), 2000.0);
        assert!(nice_step(0.0).is_nan());
    }

    #[test]
    fn decimals() {
        assert_eq!(decimals_for_step(20.0), 0);
        assert_eq!(decimals_for_step(0.5), 1);
        assert_eq!(decimals_for_step(0.25), 2);
        assert_eq!(decimals_for_step(0.0001), 4);
        assert_eq!(auto_decimals(64_000.0), 2);
        assert_eq!(auto_decimals(0.5), 4);
        assert_eq!(auto_decimals(0.001234), 6);
        assert_eq!(format_fixed(-0.0001, 2), "0.00");
        assert_eq!(format_fixed(-1.5, 1), "-1.5");
    }

    #[test]
    fn thousands_are_grouped_with_a_thin_space() {
        assert_eq!(format_fixed(1234.5678, 2), "1\u{2009}234.57");
        assert_eq!(format_fixed(83_321.81, 2), "83\u{2009}321.81");
        assert_eq!(format_fixed(50_000.0, 0), "50\u{2009}000");
        assert_eq!(format_fixed(1_234_567.0, 0), "1\u{2009}234\u{2009}567");
        assert_eq!(format_fixed(-12_345.5, 1), "-12\u{2009}345.5");
        assert_eq!(format_fixed(999.99, 2), "999.99");
        assert_eq!(format_fixed(-999.0, 0), "-999");
        assert_eq!(format_fixed(0.03036, 5), "0.03036");
        assert_eq!(format_fixed(f64::INFINITY, 2), "inf");
        assert_eq!(format_fixed(f64::NAN, 2), "NaN");
    }

    #[test]
    fn daily_ticks_prefer_month_and_year_boundaries() {
        // 2025-11-01 .. ~2026-02, daily bars.
        let start = 1_761_955_200_000; // 2025-11-01T00:00Z
        let b = bars(start, DAY, 100);
        let mut scale = TimeScale::new(600.0);
        scale.set_bar_count(b.len());
        scale.fit();
        let ticks = time_ticks(&b, &scale, 80.0);
        let labels: Vec<_> = ticks.iter().map(|t| t.label.as_str()).collect();
        assert!(labels.contains(&"Dec"), "{labels:?}");
        assert!(labels.contains(&"2026"), "{labels:?}");
        for w in ticks.windows(2) {
            assert!(w[1].x - w[0].x >= 80.0);
        }
    }

    #[test]
    fn intraday_ticks_use_round_times() {
        let start = 1_765_152_000_000; // 2025-12-08T00:00Z
        let b = bars(start + 7 * MIN, MIN, 500);
        let mut scale = TimeScale::new(800.0);
        scale.set_bar_count(b.len());
        let ticks = time_ticks(&b, &scale, 70.0);
        assert!(!ticks.is_empty());
        assert!(ticks.iter().all(|t| t.weight >= 10), "{ticks:?}");
        assert!(ticks.iter().all(|t| t.label.len() == 5));
    }

    #[test]
    fn bars_with_the_same_time_get_one_label() {
        let start = 1_765_152_000_000; // 2025-12-08T00:00Z
        let mut b = bars(start, DAY, 60);
        for (i, bar) in b.iter_mut().enumerate() {
            bar.time = start + i as i64 / 20 * DAY;
        }
        let mut scale = TimeScale::new(800.0);
        scale.set_bar_count(b.len());
        scale.fit();
        let ticks = time_ticks(&b, &scale, 70.0);
        let got: Vec<_> = ticks.iter().map(|t| (t.index, t.label.as_str())).collect();
        assert_eq!(got, [(0, "8"), (20, "9"), (40, "10")]);
    }

    #[test]
    fn crosshair_time_format() {
        let t = 1_765_203_000_000; // 2025-12-08T14:10Z, a Monday
        assert_eq!(format_crosshair_time(t, true), "Mon 08 Dec '25 14:10");
        assert_eq!(format_crosshair_time(t, false), "Mon 08 Dec '25");
    }
}
