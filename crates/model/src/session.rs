//! Exchange timezones and trading sessions.

use std::fmt;
use std::str::FromStr;

use chrono::{
    DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike,
};
use serde::{Deserialize, Serialize};

use crate::{ParseError, TimestampMs};

/// An IANA timezone such as `America/New_York` or `UTC`.
///
/// Serialised as its IANA name. The timezone database is compiled in, so this
/// works on `wasm32` without access to the system's zoneinfo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Timezone(chrono_tz::Tz);

impl Timezone {
    /// Coordinated Universal Time.
    pub const UTC: Self = Self(chrono_tz::Tz::UTC);

    /// The IANA name, e.g. `America/New_York`.
    pub fn name(&self) -> &'static str {
        self.0.name()
    }

    /// The offset from UTC in milliseconds at instant `t` (negative west of
    /// Greenwich). Useful for display: `t + offset` is the local wall time.
    pub fn utc_offset_ms(&self, t: TimestampMs) -> i64 {
        let local = self.to_local(t);
        let utc = DateTime::from_timestamp_millis(t).map_or(local, |d| d.naive_utc());
        (local - utc).num_milliseconds()
    }

    /// Converts a UTC instant to local wall time. Out-of-range instants clamp
    /// to the Unix epoch (they cannot occur for real market data).
    pub(crate) fn to_local(self, t: TimestampMs) -> NaiveDateTime {
        DateTime::from_timestamp_millis(t)
            .unwrap_or_default()
            .with_timezone(&self.0)
            .naive_local()
    }

    /// Converts local wall time to a UTC instant. Ambiguous times (DST fall
    /// back) resolve to the earlier instant; non-existent times (DST spring
    /// forward) move forward by the size of the gap, at most two hours.
    pub(crate) fn to_utc(self, local: NaiveDateTime) -> TimestampMs {
        let mut probe = local;
        for _ in 0..=8 {
            if let Some(dt) = self.0.from_local_datetime(&probe).earliest() {
                return dt.timestamp_millis();
            }
            probe += Duration::minutes(15);
        }
        // Unreachable for real tz data; treat the wall time as UTC.
        local.and_utc().timestamp_millis()
    }
}

impl Default for Timezone {
    fn default() -> Self {
        Self::UTC
    }
}

impl fmt::Display for Timezone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Timezone {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        s.trim()
            .parse::<chrono_tz::Tz>()
            .map(Self)
            .map_err(|_| ParseError::Timezone(s.to_owned()))
    }
}

impl TryFrom<String> for Timezone {
    type Error = ParseError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<Timezone> for String {
    fn from(value: Timezone) -> Self {
        value.name().to_owned()
    }
}

/// One trading window of a [`Session`], in exchange-local time.
///
/// If `end <= start` the window is *overnight*: it opens at `start` on the day
/// before the trading date and closes at `end` on the trading date (e.g. CME
/// Globex `1700-1600`). The special window `0000-0000` is a full calendar day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionWindow {
    start: u16,
    end: u16,
    /// Bit `n` set = trades on Pine weekday `n + 1` (1 = Sunday … 7 = Saturday).
    days: u8,
}

const ALL_DAYS: u8 = 0b111_1111;

impl SessionWindow {
    /// Opening time in minutes after local midnight.
    pub fn start_minute(&self) -> u16 {
        self.start
    }

    /// Closing time in minutes after local midnight (exclusive).
    pub fn end_minute(&self) -> u16 {
        self.end
    }

    /// Whether the window applies to trading dates falling on `pine_day`
    /// (Pine numbering: 1 = Sunday … 7 = Saturday).
    pub fn trades_on(&self, pine_day: u8) -> bool {
        (1..=7).contains(&pine_day) && self.days & (1 << (pine_day - 1)) != 0
    }

    fn is_full_day(&self) -> bool {
        self.start == 0 && self.end == 0
    }

    fn is_overnight(&self) -> bool {
        !self.is_full_day() && self.end <= self.start
    }

    /// If local time `local` lies in this window, returns the trading date and
    /// the local time the window opened.
    fn locate(&self, local: NaiveDateTime) -> Option<(NaiveDate, NaiveDateTime)> {
        let date = local.date();
        let minute = (local.hour() * 60 + local.minute()) as u16;
        let at = |d: NaiveDate, m: u16| {
            d.and_time(
                NaiveTime::from_hms_opt(u32::from(m / 60), u32::from(m % 60), 0)
                    .unwrap_or_default(),
            )
        };
        let (trading_date, opened) = if self.is_full_day() {
            (date, at(date, 0))
        } else if !self.is_overnight() {
            if minute < self.start || minute >= self.end {
                return None;
            }
            (date, at(date, self.start))
        } else if minute >= self.start {
            (date.succ_opt()?, at(date, self.start))
        } else if minute < self.end {
            (date, at(date.pred_opt()?, self.start))
        } else {
            return None;
        };
        self.trades_on(pine_weekday(trading_date))
            .then_some((trading_date, opened))
    }
}

/// Pine weekday of a date: 1 = Sunday … 7 = Saturday.
pub(crate) fn pine_weekday(date: NaiveDate) -> u8 {
    date.weekday().num_days_from_sunday() as u8 + 1
}

/// The regular trading hours of an instrument, in exchange-local time.
///
/// Wire format is a Pine-style session string: comma-separated windows
/// `HHMM-HHMM[:days]`, where `days` lists Pine weekdays (1 = Sunday …
/// 7 = Saturday) of the **trading date**. A window without days takes the days
/// of the next window that has them, or all days. `24x7` means always open.
///
/// Examples: US stocks `0930-1600:23456`; CME Globex `1700-1600:23456`
/// (Sunday 17:00 to Monday 16:00 is Monday's session); crypto `24x7`.
/// Exchange holidays are not modelled.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Session {
    windows: Vec<SessionWindow>,
}

impl Session {
    /// Open around the clock, every day (crypto).
    pub fn always() -> Self {
        Self {
            windows: vec![SessionWindow {
                start: 0,
                end: 0,
                days: ALL_DAYS,
            }],
        }
    }

    /// Whether this session never closes.
    pub fn is_always(&self) -> bool {
        self.windows
            .iter()
            .any(|w| w.is_full_day() && w.days == ALL_DAYS)
    }

    /// The trading windows.
    pub fn windows(&self) -> &[SessionWindow] {
        &self.windows
    }

    /// Whether instant `t` lies inside the session in timezone `tz`.
    pub fn contains(&self, tz: Timezone, t: TimestampMs) -> bool {
        self.locate(tz.to_local(t)).is_some()
    }

    /// The trading date and opening local time of the window containing
    /// `local`, if any. The first matching window wins.
    pub(crate) fn locate(&self, local: NaiveDateTime) -> Option<(NaiveDate, NaiveDateTime)> {
        self.windows.iter().find_map(|w| w.locate(local))
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::always()
    }
}

fn fmt_hhmm(m: u16) -> String {
    format!("{:02}{:02}", m / 60, m % 60)
}

impl fmt::Display for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.windows.len() == 1 && self.is_always() {
            return f.write_str("24x7");
        }
        for (i, w) in self.windows.iter().enumerate() {
            if i > 0 {
                f.write_str(",")?;
            }
            write!(f, "{}-{}:", fmt_hhmm(w.start), fmt_hhmm(w.end))?;
            for d in 1..=7u8 {
                if w.trades_on(d) {
                    write!(f, "{d}")?;
                }
            }
        }
        Ok(())
    }
}

impl FromStr for Session {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || ParseError::Session(s.to_owned());
        let s = s.trim();
        if s.eq_ignore_ascii_case("24x7") {
            return Ok(Self::always());
        }
        let parse_hhmm = |t: &str| -> Result<u16, ParseError> {
            if t.len() != 4 || !t.bytes().all(|b| b.is_ascii_digit()) {
                return Err(err());
            }
            let h: u16 = t[..2].parse().map_err(|_| err())?;
            let m: u16 = t[2..].parse().map_err(|_| err())?;
            if h > 24 || m > 59 || (h == 24 && m != 0) {
                return Err(err());
            }
            Ok((h * 60 + m) % 1440)
        };
        let mut windows: Vec<SessionWindow> = Vec::new();
        let mut pending = 0; // windows waiting for a later `:days`
        for part in s.split(',') {
            let (range, days) = match part.split_once(':') {
                Some((r, d)) => (r, Some(d)),
                None => (part, None),
            };
            let (a, b) = range.trim().split_once('-').ok_or_else(err)?;
            let mut w = SessionWindow {
                start: parse_hhmm(a)?,
                end: parse_hhmm(b)?,
                days: ALL_DAYS,
            };
            match days {
                Some(d) => {
                    let mut mask = 0u8;
                    for c in d.trim().chars() {
                        let n = c
                            .to_digit(10)
                            .filter(|n| (1..=7).contains(n))
                            .ok_or_else(err)?;
                        mask |= 1 << (n - 1);
                    }
                    if mask == 0 {
                        return Err(err());
                    }
                    w.days = mask;
                    let len = windows.len();
                    for prev in &mut windows[len - pending..] {
                        prev.days = mask;
                    }
                    pending = 0;
                }
                None => pending += 1,
            }
            windows.push(w);
        }
        if windows.is_empty() {
            return Err(err());
        }
        Ok(Self { windows })
    }
}

impl TryFrom<String> for Session {
    type Error = ParseError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<Session> for String {
    fn from(value: Session) -> Self {
        value.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(s: &str) -> TimestampMs {
        DateTime::parse_from_rfc3339(s).unwrap().timestamp_millis()
    }

    #[test]
    fn parse_and_display() {
        for (input, canonical) in [
            ("24x7", "24x7"),
            ("0930-1600:23456", "0930-1600:23456"),
            ("1700-1600:65432", "1700-1600:23456"),
            (
                "0930-1200,1300-1600:23456",
                "0930-1200:23456,1300-1600:23456",
            ),
            ("0000-2400", "24x7"),
            ("0000-0000:23456", "0000-0000:23456"),
        ] {
            let s: Session = input.parse().unwrap();
            assert_eq!(s.to_string(), canonical, "{input}");
        }
        assert!("0000-0000:1234567".parse::<Session>().unwrap().is_always());
        for bad in [
            "",
            "930-1600",
            "0930-1660",
            "0930-1600:8",
            "0930-1600:",
            "2500-0100",
        ] {
            assert!(bad.parse::<Session>().is_err(), "{bad}");
        }
    }

    #[test]
    fn serde_is_string() {
        let s: Session = serde_json::from_str("\"0930-1600:23456\"").unwrap();
        assert_eq!(serde_json::to_string(&s).unwrap(), "\"0930-1600:23456\"");
        let tz: Timezone = serde_json::from_str("\"America/Chicago\"").unwrap();
        assert_eq!(serde_json::to_string(&tz).unwrap(), "\"America/Chicago\"");
        assert!(serde_json::from_str::<Timezone>("\"Mars/Olympus\"").is_err());
    }

    #[test]
    fn us_stock_session_contains() {
        let tz: Timezone = "America/New_York".parse().unwrap();
        let s: Session = "0930-1600:23456".parse().unwrap();
        // Monday 2025-12-01, EST (UTC-5).
        assert!(!s.contains(tz, ms("2025-12-01T14:29:00Z")));
        assert!(s.contains(tz, ms("2025-12-01T14:30:00Z")));
        assert!(s.contains(tz, ms("2025-12-01T20:59:59Z")));
        assert!(!s.contains(tz, ms("2025-12-01T21:00:00Z")));
        // Saturday.
        assert!(!s.contains(tz, ms("2025-12-06T15:00:00Z")));
    }

    #[test]
    fn overnight_session_trading_date() {
        let tz: Timezone = "America/Chicago".parse().unwrap();
        let s: Session = "1700-1600:23456".parse().unwrap();
        // Sunday 2025-11-30 17:30 CST belongs to Monday's session.
        let (date, opened) = s.locate(tz.to_local(ms("2025-11-30T23:30:00Z"))).unwrap();
        assert_eq!(date, NaiveDate::from_ymd_opt(2025, 12, 1).unwrap());
        assert_eq!(tz.to_utc(opened), ms("2025-11-30T23:00:00Z"));
        // Daily maintenance break 16:00-17:00.
        assert!(!s.contains(tz, ms("2025-12-01T22:30:00Z")));
        // Friday 17:00 would open Saturday's session, which does not exist.
        assert!(!s.contains(tz, ms("2025-12-05T23:30:00Z")));
    }

    #[test]
    fn utc_offset() {
        let tz: Timezone = "America/New_York".parse().unwrap();
        assert_eq!(tz.utc_offset_ms(ms("2025-12-01T12:00:00Z")), -5 * 3_600_000);
        assert_eq!(tz.utc_offset_ms(ms("2025-07-01T12:00:00Z")), -4 * 3_600_000);
        assert_eq!(Timezone::UTC.utc_offset_ms(0), 0);
    }

    #[test]
    fn dst_gap_moves_forward() {
        let tz: Timezone = "America/New_York".parse().unwrap();
        // 2025-03-09 02:30 does not exist in New York; 03:00 EDT = 07:00Z.
        let local = NaiveDate::from_ymd_opt(2025, 3, 9)
            .unwrap()
            .and_hms_opt(2, 30, 0)
            .unwrap();
        assert_eq!(tz.to_utc(local), ms("2025-03-09T07:00:00Z"));
    }
}
