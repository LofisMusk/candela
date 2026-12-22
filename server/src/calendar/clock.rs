//! Dates and wall times of the sources: US agencies publish Eastern Time.

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use chrono_tz::America::New_York;

/// Eastern wall time to UTC milliseconds, daylight saving included. `None` for
/// a time that does not exist (the hour skipped in March).
pub fn eastern_to_utc(date: NaiveDate, time: NaiveTime) -> Option<i64> {
    New_York
        .from_local_datetime(&NaiveDateTime::new(date, time))
        .earliest()
        .map(|t| t.timestamp_millis())
}

/// The date in New York at a UTC instant.
pub fn eastern_date(utc: DateTime<Utc>) -> NaiveDate {
    utc.with_timezone(&New_York).date_naive()
}

/// `2:00 p.m.`, as the Fed writes it.
pub fn parse_clock(text: &str) -> Option<NaiveTime> {
    let (clock, half) = text.trim().split_once(char::is_whitespace)?;
    let (hour, minute) = clock.split_once(':')?;
    let (hour, minute): (u32, u32) = (hour.parse().ok()?, minute.parse().ok()?);
    if !(1..=12).contains(&hour) {
        return None;
    }
    let half = half.trim().to_ascii_lowercase().replace('.', "");
    let hour = match half.as_str() {
        "am" => hour % 12,
        "pm" => hour % 12 + 12,
        _ => return None,
    };
    NaiveTime::from_hms_opt(hour, minute, 0)
}

/// `2027-01-13`.
pub fn parse_date(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text.trim(), "%Y-%m-%d").ok()
}

pub fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn utc(date: &str, clock: &str) -> Option<String> {
        let ms = eastern_to_utc(parse_date(date)?, parse_clock(clock)?)?;
        Some(
            DateTime::from_timestamp_millis(ms)?
                .format("%Y-%m-%dT%H:%M")
                .to_string(),
        )
    }

    #[test]
    fn eastern_time_follows_daylight_saving() {
        let cases = [
            // In 2027 clocks change on 14 March and 7 November.
            ("2027-03-12", "8:30 a.m.", "2027-03-12T13:30"),
            ("2027-03-15", "8:30 a.m.", "2027-03-15T12:30"),
            ("2027-11-05", "8:30 a.m.", "2027-11-05T12:30"),
            ("2027-11-08", "8:30 a.m.", "2027-11-08T13:30"),
            ("2027-01-27", "2:00 p.m.", "2027-01-27T19:00"),
            ("2027-07-28", "2:00 p.m.", "2027-07-28T18:00"),
            // Late in the evening it is already tomorrow in UTC.
            ("2027-01-27", "10:00 p.m.", "2027-01-28T03:00"),
            // 1:30 happens twice on the November change: the first one.
            ("2027-11-07", "1:30 a.m.", "2027-11-07T05:30"),
        ];
        for (date, clock, expected) in cases {
            assert_eq!(
                utc(date, clock).as_deref(),
                Some(expected),
                "{date} {clock}"
            );
        }
        // Skipped by the March change.
        assert_eq!(utc("2027-03-14", "2:30 a.m."), None);
    }

    #[test]
    fn clock_texts() {
        let t = |h, m| NaiveTime::from_hms_opt(h, m, 0);
        assert_eq!(parse_clock("12:00 p.m."), t(12, 0));
        assert_eq!(parse_clock("12:15 a.m."), t(0, 15));
        assert_eq!(parse_clock(" 9:15 AM "), t(9, 15));
        for bad in [
            "",
            "TBA",
            "14:00",
            "14:00 p.m.",
            "2 p.m.",
            "2:75 p.m.",
            "2:00 x",
        ] {
            assert_eq!(parse_clock(bad), None, "{bad}");
        }
    }

    #[test]
    fn dates_in_new_york() {
        let at = |s: &str| eastern_date(s.parse::<DateTime<Utc>>().unwrap()).to_string();
        assert_eq!(at("2027-01-28T03:00:00Z"), "2027-01-27");
        assert_eq!(at("2027-01-28T13:30:00Z"), "2027-01-28");
    }
}
