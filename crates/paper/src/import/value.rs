//! Numbers and times as exports write them.

use std::str::FromStr;

use candela_model::{TimestampMs, Timezone};
use rust_decimal::Decimal;

/// Which character separates decimals. Decided once per file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DecimalMark {
    Dot,
    Comma,
}

/// What the numeric cells of a file say about its decimal mark.
#[derive(Debug, Default)]
pub(super) struct NumberEvidence {
    dot: bool,
    comma: bool,
    /// An example that can be read both ways (`1,234`).
    ambiguous: Option<String>,
}

fn is_space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{a0}' | '\u{202f}' | '\u{2009}')
}

impl NumberEvidence {
    /// Looks at one numeric cell.
    pub(super) fn add(&mut self, cell: &str) {
        let cell = strip_unit(cell);
        let dots = cell.matches('.').count();
        let commas = cell.matches(',').count();
        match (dots, commas) {
            (0, 0) => {}
            (1.., 1..) => {
                if cell.rfind('.') > cell.rfind(',') {
                    self.dot = true;
                } else {
                    self.comma = true;
                }
            }
            (2.., 0) => self.comma = true,
            (0, 2..) => self.dot = true,
            _ => {
                let mark = if dots == 1 { '.' } else { ',' };
                let (head, tail) = cell.split_once(mark).unwrap_or((cell, ""));
                let grouped = tail.len() == 3
                    && (1..=3).contains(&head.trim_start_matches(['-', '+']).len())
                    && !head.trim_start_matches(['-', '+']).starts_with('0');
                if grouped {
                    self.ambiguous.get_or_insert_with(|| cell.to_owned());
                } else if mark == '.' {
                    self.dot = true;
                } else {
                    self.comma = true;
                }
            }
        }
    }

    /// The decimal mark, and an example number when the file does not settle it.
    pub(super) fn decide(self, delimiter: char) -> (DecimalMark, Option<String>) {
        match (self.dot, self.comma) {
            (_, false) if self.dot => (DecimalMark::Dot, None),
            (false, true) => (DecimalMark::Comma, None),
            // Contradicting cells: read the file the usual way, the odd cells
            // are then reported line by line.
            (true, true) => (DecimalMark::Dot, None),
            _ if delimiter == ';' => (DecimalMark::Comma, self.ambiguous),
            _ => (DecimalMark::Dot, self.ambiguous),
        }
    }
}

/// Drops a currency code or sign around a number (`1,885.63 USD`, `$12`).
fn strip_unit(cell: &str) -> &str {
    cell.trim_matches(|c: char| !c.is_ascii_digit() && !matches!(c, '-' | '+' | '.' | ',' | '−'))
}

/// The currency code after an amount (`1,885.63 USD` -> `USD`).
pub(super) fn currency_suffix(cell: &str) -> Option<&str> {
    let code = cell.trim().rsplit(is_space).next()?;
    ((3..=5).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_uppercase())).then_some(code)
}

/// Reads an exact number. Spaces and the other mark may group digits by three;
/// anything else (`112'16`, `1,2,3`) is refused, never guessed.
pub(super) fn number(cell: &str, mark: DecimalMark) -> Option<Decimal> {
    let cell = cell.trim().replace('−', "-");
    let (negative, digits) = match cell.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, cell.strip_prefix('+').unwrap_or(&cell)),
    };
    let (point, group) = match mark {
        DecimalMark::Dot => ('.', ','),
        DecimalMark::Comma => (',', '.'),
    };
    if digits.contains(['e', 'E']) {
        // `1e-7`: a plain decimal point, no groups.
        let ok = |c: char| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '-' | '+');
        if !digits.starts_with(|c: char| c.is_ascii_digit()) || !digits.chars().all(ok) {
            return None;
        }
        let value = Decimal::from_scientific(digits).ok()?;
        return Some(if negative { -value } else { value });
    }
    let (whole, fraction) = match digits.split_once(point) {
        Some((w, f)) => (w, Some(f)),
        None => (digits, None),
    };
    let all_digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let groups: Vec<&str> = whole.split(|c| c == group || is_space(c)).collect();
    let grouped =
        groups.len() == 1 || (groups[0].len() <= 3 && groups[1..].iter().all(|g| g.len() == 3));
    if !grouped || !groups.iter().all(|g| all_digits(g)) || !fraction.is_none_or(all_digits) {
        return None;
    }
    let mut plain = groups.concat();
    if let Some(f) = fraction {
        plain.push('.');
        plain.push_str(f);
    }
    let value = Decimal::from_str_exact(&plain).ok()?;
    Some(if negative { -value } else { value })
}

/// Reads an amount that may carry a currency.
pub(super) fn amount(cell: &str, mark: DecimalMark) -> Option<Decimal> {
    number(strip_unit(cell), mark)
}

/// Reads a leverage: `20:1`, `1:20`, `20x` or `20`.
pub(super) fn leverage(cell: &str, mark: DecimalMark) -> Option<Decimal> {
    let cell = cell.trim();
    let value = match cell.split_once(':') {
        Some((a, b)) => {
            let (a, b) = (number(a, mark)?, number(b, mark)?);
            let (high, low) = (a.max(b), a.min(b));
            if low <= Decimal::ZERO {
                return None;
            }
            high.checked_div(low)?
        }
        None => number(cell.trim_end_matches(['x', 'X']), mark)?,
    };
    (value >= Decimal::ONE).then_some(value)
}

/// Order of day and month in dates such as `03/04/2026`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DateOrder {
    MonthFirst,
    DayFirst,
}

/// What the slash dates of a file say about their order.
#[derive(Debug, Default)]
pub(super) struct DateEvidence {
    month_first: bool,
    day_first: bool,
    ambiguous: Option<String>,
}

impl DateEvidence {
    /// Looks at one time cell.
    pub(super) fn add(&mut self, cell: &str) {
        let date = cell.trim().split([' ', 'T', ',']).next().unwrap_or("");
        let parts: Vec<&str> = date.split('/').collect();
        let [a, b, year] = parts[..] else { return };
        let (Ok(a), Ok(b), 4) = (u32::from_str(a), u32::from_str(b), year.len()) else {
            return;
        };
        if a > 12 {
            self.day_first = true;
        } else if b > 12 {
            self.month_first = true;
        } else if a != b {
            self.ambiguous.get_or_insert_with(|| date.to_owned());
        }
    }

    /// The order, and an example date when the file does not settle it.
    pub(super) fn decide(self) -> (DateOrder, Option<String>) {
        match (self.month_first, self.day_first) {
            (false, true) => (DateOrder::DayFirst, None),
            (true, _) => (DateOrder::MonthFirst, None),
            (false, false) => (DateOrder::MonthFirst, self.ambiguous),
        }
    }
}

/// A time cell: the wall clock as written and the instant it means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct When {
    /// The written date and time, as if it were UTC. Does not depend on the
    /// time zone the file is read in.
    pub wall: TimestampMs,
    pub utc: TimestampMs,
}

const DAY_MS: i64 = 86_400_000;

/// Days since 1970-01-01 of a proleptic Gregorian date; `None` when the date
/// does not exist.
fn days(year: i64, month: i64, day: i64) -> Option<i64> {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let last = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    if !(1970..=2200).contains(&year) || !(1..=last).contains(&day) {
        return None;
    }
    let before = |y: i64| y * 365 + y / 4 - y / 100 + y / 400;
    let months = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let month_days = months[usize::try_from(month - 1).ok()?] + i64::from(leap && month > 2);
    Some(before(year - 1) - before(1969) + month_days + day - 1)
}

fn int(s: &str) -> Option<i64> {
    (!s.is_empty() && s.len() <= 9 && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

fn date(s: &str, order: DateOrder) -> Option<i64> {
    let split = |mark| {
        let parts: Vec<Option<i64>> = s.split(mark).map(int).collect();
        match parts[..] {
            [Some(a), Some(b), Some(c)] => Some((a, b, c)),
            _ => None,
        }
    };
    let year_first = s.find(|c: char| !c.is_ascii_digit()) == Some(4);
    if year_first {
        let (y, m, d) = split('-').or_else(|| split('/')).or_else(|| split('.'))?;
        return days(y, m, d);
    }
    if let Some((d, m, y)) = split('.').or_else(|| split('-')) {
        return days(y, m, d);
    }
    let (a, b, y) = split('/')?;
    match order {
        DateOrder::MonthFirst => days(y, a, b),
        DateOrder::DayFirst => days(y, b, a),
    }
}

fn clock(s: &str) -> Option<i64> {
    let upper = s.trim().to_ascii_uppercase();
    let (time, half) = if let Some(t) = upper.strip_suffix("AM") {
        (t.trim_end(), Some(0))
    } else if let Some(t) = upper.strip_suffix("PM") {
        (t.trim_end(), Some(12))
    } else {
        (upper.as_str(), None)
    };
    let parts: Vec<&str> = time.split(':').collect();
    let (h, m, s) = match parts[..] {
        [h, m] => (h, m, "0"),
        [h, m, s] => (h, m, s),
        _ => return None,
    };
    let (s, fraction) = s.split_once('.').unwrap_or((s, "0"));
    let (mut h, m, s) = (int(h)?, int(m)?, int(s)?);
    let ms = int(&format!("{:0<3}", fraction)
        .chars()
        .take(3)
        .collect::<String>())?;
    if let Some(shift) = half {
        if !(1..=12).contains(&h) {
            return None;
        }
        h = h % 12 + shift;
    }
    if h > 23 || m > 59 || s > 59 {
        return None;
    }
    Some(((h * 60 + m) * 60 + s) * 1000 + ms)
}

/// `Z`, `+02:00` or `-0500` at the end of a time: the rest and the offset.
fn offset(s: &str) -> Option<(&str, i64)> {
    if let Some(rest) = s.strip_suffix(['Z', 'z']).or_else(|| s.strip_suffix("UTC")) {
        return Some((rest, 0));
    }
    let at = s.rfind(['+', '-'])?;
    let digits = s[at + 1..].replace(':', "");
    if digits.len() != 4 {
        return None;
    }
    let value = int(&digits)?;
    let ms = (value / 100 * 60 + value % 100) * 60_000;
    Some((&s[..at], if s[at..].starts_with('-') { -ms } else { ms }))
}

/// The instant of a wall-clock time. A time that happens twice (clocks go
/// back) is the first one; a time that never happens (clocks go forward) is
/// moved forward by the gap.
fn to_utc(wall: TimestampMs, timezone: &Timezone) -> TimestampMs {
    let before = timezone.utc_offset_ms(wall - DAY_MS);
    let after = timezone.utc_offset_ms(wall + DAY_MS);
    [before, after]
        .into_iter()
        .map(|o| (wall - o, o))
        .filter(|(t, o)| timezone.utc_offset_ms(*t) == *o)
        .map(|(t, _)| t)
        .min()
        .unwrap_or(wall - before)
}

/// Reads a date with a time. Without an offset of its own it is a wall-clock
/// time in `timezone`. Epoch seconds and milliseconds work too.
pub(super) fn when(cell: &str, order: DateOrder, timezone: &Timezone) -> Option<When> {
    let cell = cell.trim();
    if matches!(cell.len(), 10 | 13) && cell.bytes().all(|b| b.is_ascii_digit()) {
        let value: i64 = cell.parse().ok()?;
        let utc = if cell.len() == 10 {
            value * 1000
        } else {
            value
        };
        return Some(When { wall: utc, utc });
    }
    let (day, rest) = cell.split_once(|c: char| c == 'T' || is_space(c))?;
    let day = date(day.trim_end_matches(','), order)?;
    let rest = rest.trim();
    let (time, fixed) = match offset(rest) {
        Some((time, ms)) => (time, Some(ms)),
        None => (rest, None),
    };
    let wall = day * DAY_MS + clock(time)?;
    let utc = match fixed {
        Some(ms) => wall - ms,
        None => to_utc(wall, timezone),
    };
    Some(When { wall, utc })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn numbers_are_exact_in_both_styles() {
        use DecimalMark::{Comma, Dot};
        for (cell, mark, value) in [
            ("2 426.85", Dot, dec!(2426.85)),
            ("30\u{a0}130.50", Dot, dec!(30130.50)),
            ("30\u{202f}130.50", Dot, dec!(30130.50)),
            ("1,234,567.891", Dot, dec!(1234567.891)),
            ("1,234", Dot, dec!(1234)),
            ("0.1", Dot, dec!(0.1)),
            ("-3.5", Dot, dec!(-3.5)),
            ("−3.5", Dot, dec!(-3.5)),
            ("1e-7", Dot, dec!(0.0000001)),
            ("2.426,85", Comma, dec!(2426.85)),
            ("30 130,5", Comma, dec!(30130.5)),
            ("1.234", Comma, dec!(1234)),
        ] {
            assert_eq!(number(cell, mark), Some(value), "{cell}");
        }
        for cell in [
            "",
            "abc",
            "1,23.4",
            "1,2,3",
            "112'16",
            "112'160",
            "1.2.3",
            "1234,567",
            "NaN",
            "1-2",
            "0x10",
            ".5",
            "1e",
            "1e999",
            // More digits than a decimal holds: refused, not rounded.
            "1.00000000000000000000000000001",
        ] {
            assert_eq!(number(cell, Dot), None, "{cell}");
        }
    }

    #[test]
    fn amounts_currencies_and_leverage() {
        let dot = DecimalMark::Dot;
        assert_eq!(amount("1,885.63 USD", dot), Some(dec!(1885.63)));
        assert_eq!(amount("$12.50", dot), Some(dec!(12.50)));
        assert_eq!(currency_suffix("1,885.63 USD"), Some("USD"));
        assert_eq!(currency_suffix("0.5 USDT"), Some("USDT"));
        assert_eq!(currency_suffix("1885.63"), None);
        assert_eq!(leverage("20:1", dot), Some(dec!(20)));
        assert_eq!(leverage("1:50", dot), Some(dec!(50)));
        assert_eq!(leverage("10x", dot), Some(dec!(10)));
        assert_eq!(leverage("0:1", dot), None);
    }

    fn style(cells: &[&str], delimiter: char) -> (DecimalMark, Option<String>) {
        let mut e = NumberEvidence::default();
        cells.iter().for_each(|c| e.add(c));
        e.decide(delimiter)
    }

    #[test]
    fn the_file_decides_the_decimal_mark() {
        assert_eq!(style(&["1,234", "0.5"], ','), (DecimalMark::Dot, None));
        assert_eq!(style(&["1.234", "0,5"], ';'), (DecimalMark::Comma, None));
        assert_eq!(style(&["1.234,5"], ','), (DecimalMark::Comma, None));
        assert_eq!(style(&["0,125"], ','), (DecimalMark::Comma, None));
        assert_eq!(style(&["1", "20"], ','), (DecimalMark::Dot, None));
        assert_eq!(
            style(&["1,234"], ','),
            (DecimalMark::Dot, Some("1,234".into()))
        );
        assert_eq!(
            style(&["1.234"], ';'),
            (DecimalMark::Comma, Some("1.234".into()))
        );
    }

    fn at(cell: &str, order: DateOrder, zone: &str) -> Option<i64> {
        when(cell, order, &zone.parse().unwrap()).map(|w| w.utc)
    }

    #[test]
    fn times_in_every_supported_form() {
        use DateOrder::{DayFirst, MonthFirst};
        // 2026-07-01 23:57:27 UTC
        let t = 1_782_950_247_000;
        for (cell, order, zone) in [
            ("2026-07-01 23:57:27", MonthFirst, "UTC"),
            ("2026-07-01T23:57:27.000Z", MonthFirst, "Asia/Tokyo"),
            ("2026-07-02T01:57:27+02:00", MonthFirst, "UTC"),
            ("2026-07-01 18:57:27-0500", MonthFirst, "UTC"),
            ("2026-07-02 01:57:27", MonthFirst, "Europe/Warsaw"),
            ("2026-07-01 19:57:27", MonthFirst, "America/New_York"),
            ("01.07.2026 23:57:27", MonthFirst, "UTC"),
            ("07/01/2026 23:57:27", MonthFirst, "UTC"),
            ("01/07/2026, 11:57:27 PM", DayFirst, "UTC"),
            ("2026/07/01 23:57:27", DayFirst, "UTC"),
            ("1782950247", MonthFirst, "Asia/Tokyo"),
            ("1782950247000", MonthFirst, "Asia/Tokyo"),
        ] {
            assert_eq!(at(cell, order, zone), Some(t), "{cell} {zone}");
        }
        for cell in [
            "",
            "2026-07-01",
            "2026-13-01 10:00",
            "2025-02-29 10:00",
            "2026-07-01 24:00",
            "2026-07-01 13:00 PM",
            "yesterday 10:00",
            "2026-07-01 10",
        ] {
            assert_eq!(at(cell, MonthFirst, "UTC"), None, "{cell}");
        }
        assert_eq!(
            at("2024-02-29 00:00", MonthFirst, "UTC"),
            Some(1_709_164_800_000)
        );
        assert_eq!(at("1970-01-01 00:00", MonthFirst, "UTC"), Some(0));
    }

    #[test]
    fn clock_changes_have_a_defined_result() {
        let m = DateOrder::MonthFirst;
        // Warsaw, 2026-10-25: 02:30 happens twice; the first is UTC+2.
        assert_eq!(
            at("2026-10-25 02:30", m, "Europe/Warsaw"),
            at("2026-10-25 00:30", m, "UTC")
        );
        // Warsaw, 2026-03-29: 02:30 never happens; it becomes 03:30 (UTC+2).
        assert_eq!(
            at("2026-03-29 02:30", m, "Europe/Warsaw"),
            at("2026-03-29 01:30", m, "UTC")
        );
        assert_eq!(
            at("2026-03-29 03:30", m, "Europe/Warsaw"),
            at("2026-03-29 01:30", m, "UTC")
        );
    }

    #[test]
    fn slash_dates_are_read_the_way_the_file_shows() {
        let decide = |cells: &[&str]| {
            let mut e = DateEvidence::default();
            cells.iter().for_each(|c| e.add(c));
            e.decide()
        };
        assert_eq!(
            decide(&["03/04/2026 10:00", "25/04/2026 10:00"]),
            (DateOrder::DayFirst, None)
        );
        assert_eq!(decide(&["04/25/2026 10:00"]), (DateOrder::MonthFirst, None));
        assert_eq!(
            decide(&["03/04/2026 10:00"]),
            (DateOrder::MonthFirst, Some("03/04/2026".into()))
        );
        assert_eq!(decide(&["2026-04-03 10:00"]), (DateOrder::MonthFirst, None));
    }
}
