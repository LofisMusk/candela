//! Bar alignment: which bar an instant belongs to.

use chrono::{Datelike, NaiveDate};

use crate::{Instrument, Session, Timeframe, TimestampMs, Timezone};

/// Maps instants to the open time of the bar that contains them, for one
/// timeframe and exchange calendar.
///
/// Conventions (they are part of the wire format of `Bar::time`):
/// - **Intraday** bars are aligned to the opening of the session window they
///   belong to: a 60-minute bar of a `0930-1600` stock opens at 09:30, 10:30…
///   For 24x7 instruments that is local midnight. Instants outside the session
///   have no bar.
/// - **Daily** bars are stamped at 00:00 exchange time of the trading date.
///   For overnight sessions the trading date is the day the session closes.
///   Instants outside the session fall back to their calendar date.
/// - `nD` bars group days counted from 1970-01-01; `nW` bars start on Monday
///   (weeks counted from Monday 1970-01-05); `nM` bars start on the first of
///   the month (months counted from year 0).
#[derive(Debug, Clone)]
pub struct BarAligner {
    timeframe: Timeframe,
    timezone: Timezone,
    session: Session,
}

impl BarAligner {
    /// Creates an aligner for a timeframe and exchange calendar.
    pub fn new(timeframe: Timeframe, timezone: Timezone, session: Session) -> Self {
        Self {
            timeframe,
            timezone,
            session,
        }
    }

    /// Creates an aligner using an instrument's timezone and session.
    pub fn for_instrument(timeframe: Timeframe, instrument: &Instrument) -> Self {
        Self::new(timeframe, instrument.timezone, instrument.session.clone())
    }

    /// The timeframe this aligner produces.
    pub fn timeframe(&self) -> Timeframe {
        self.timeframe
    }

    /// Open time of the bar containing `t`, or `None` for an intraday
    /// timeframe when `t` is outside the trading session.
    pub fn bar_time(&self, t: TimestampMs) -> Option<TimestampMs> {
        let local = self.timezone.to_local(t);
        let located = self.session.locate(local);
        if let Some(step) = self.timeframe.intraday_ms() {
            let (_, opened) = located?;
            let open = self.timezone.to_utc(opened);
            return Some(open + (t - open).div_euclid(step) * step);
        }
        let date = located.map_or(local.date(), |(d, _)| d);
        let start = match self.timeframe {
            Timeframe::Days(n) => {
                let day = epoch_days(date);
                from_epoch_days(day - day.rem_euclid(i64::from(n)))
            }
            Timeframe::Weeks(n) => {
                let week = (epoch_days(date) - FIRST_MONDAY).div_euclid(7);
                from_epoch_days(FIRST_MONDAY + (week - week.rem_euclid(i64::from(n))) * 7)
            }
            Timeframe::Months(n) => {
                let month = i64::from(date.year()) * 12 + i64::from(date.month0());
                let bucket = month - month.rem_euclid(i64::from(n));
                NaiveDate::from_ymd_opt(
                    i32::try_from(bucket.div_euclid(12)).ok()?,
                    u32::try_from(bucket.rem_euclid(12)).ok()? + 1,
                    1,
                )
            }
            Timeframe::Seconds(_) | Timeframe::Minutes(_) => None,
        }?;
        Some(self.timezone.to_utc(start.and_hms_opt(0, 0, 0)?))
    }
}

/// Epoch day of Monday 1970-01-05.
const FIRST_MONDAY: i64 = 4;

fn epoch_days(date: NaiveDate) -> i64 {
    i64::from(date.num_days_from_ce()) - i64::from(EPOCH_CE_DAYS)
}

fn from_epoch_days(days: i64) -> Option<NaiveDate> {
    NaiveDate::from_num_days_from_ce_opt(i32::try_from(days + i64::from(EPOCH_CE_DAYS)).ok()?)
}

/// `NaiveDate::from_ymd(1970, 1, 1).num_days_from_ce()`.
const EPOCH_CE_DAYS: i32 = 719_163;

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    fn ms(s: &str) -> TimestampMs {
        DateTime::parse_from_rfc3339(s).unwrap().timestamp_millis()
    }

    fn aligner(tf: &str, tz: &str, session: &str) -> BarAligner {
        BarAligner::new(
            tf.parse().unwrap(),
            tz.parse().unwrap(),
            session.parse().unwrap(),
        )
    }

    #[test]
    fn epoch_constant() {
        let epoch = NaiveDate::from_ymd_opt(1970, 1, 1).unwrap();
        assert_eq!(epoch.num_days_from_ce(), EPOCH_CE_DAYS);
        assert_eq!(epoch_days(epoch), 0);
    }

    #[test]
    fn crypto_intraday_aligns_to_utc_midnight() {
        let a = aligner("240", "UTC", "24x7");
        assert_eq!(
            a.bar_time(ms("2025-12-01T05:59:59Z")),
            Some(ms("2025-12-01T04:00:00Z"))
        );
        let a = aligner("7", "UTC", "24x7");
        // 7-minute bars restart at midnight: 23:55 is the last full-day bucket.
        assert_eq!(
            a.bar_time(ms("2025-12-01T23:58:00Z")),
            Some(ms("2025-12-01T23:55:00Z"))
        );
        assert_eq!(
            a.bar_time(ms("2025-12-02T00:03:00Z")),
            Some(ms("2025-12-02T00:00:00Z"))
        );
        let a = aligner("15S", "UTC", "24x7");
        assert_eq!(
            a.bar_time(ms("2025-12-01T00:00:29Z")),
            Some(ms("2025-12-01T00:00:15Z"))
        );
    }

    #[test]
    fn stock_hourly_aligns_to_session_open() {
        let a = aligner("60", "America/New_York", "0930-1600:23456");
        assert_eq!(
            a.bar_time(ms("2025-12-01T14:30:00Z")),
            Some(ms("2025-12-01T14:30:00Z"))
        );
        assert_eq!(
            a.bar_time(ms("2025-12-01T15:29:00Z")),
            Some(ms("2025-12-01T14:30:00Z"))
        );
        assert_eq!(
            a.bar_time(ms("2025-12-01T20:45:00Z")),
            Some(ms("2025-12-01T20:30:00Z"))
        );
        // Pre-market has no intraday bar.
        assert_eq!(a.bar_time(ms("2025-12-01T13:00:00Z")), None);
    }

    #[test]
    fn stock_daily_is_local_midnight_even_outside_session() {
        let a = aligner("1D", "America/New_York", "0930-1600:23456");
        // Alpaca stamps daily bars at 00:00 New York (05:00Z in winter).
        assert_eq!(
            a.bar_time(ms("2025-12-01T05:00:00Z")),
            Some(ms("2025-12-01T05:00:00Z"))
        );
        assert_eq!(
            a.bar_time(ms("2025-12-01T20:59:00Z")),
            Some(ms("2025-12-01T05:00:00Z"))
        );
        // Summer time: midnight is 04:00Z.
        assert_eq!(
            a.bar_time(ms("2025-07-01T15:00:00Z")),
            Some(ms("2025-07-01T04:00:00Z"))
        );
    }

    #[test]
    fn futures_daily_uses_trading_date() {
        let a = aligner("D", "America/Chicago", "1700-1600:23456");
        // Sunday 18:00 CST trades for Monday 2025-12-01 (00:00 CST = 06:00Z).
        assert_eq!(
            a.bar_time(ms("2025-12-01T00:00:00Z")),
            Some(ms("2025-12-01T06:00:00Z"))
        );
        // Yahoo stamps ES daily bars at 00:00 New York = 23:00 CST previous day.
        assert_eq!(
            a.bar_time(ms("2025-12-01T05:00:00Z")),
            Some(ms("2025-12-01T06:00:00Z"))
        );
        // Monday 15:59 CST.
        assert_eq!(
            a.bar_time(ms("2025-12-01T21:59:00Z")),
            Some(ms("2025-12-01T06:00:00Z"))
        );
        // Hourly bars open at 17:00, 18:00 … local.
        let h = aligner("60", "America/Chicago", "1700-1600:23456");
        assert_eq!(
            h.bar_time(ms("2025-12-01T00:30:00Z")),
            Some(ms("2025-12-01T00:00:00Z"))
        );
    }

    #[test]
    fn weeks_months_and_multi_day() {
        let w = aligner("W", "UTC", "24x7");
        // Wednesday 2025-12-03 -> Monday 2025-12-01.
        assert_eq!(
            w.bar_time(ms("2025-12-03T10:00:00Z")),
            Some(ms("2025-12-01T00:00:00Z"))
        );
        assert_eq!(
            w.bar_time(ms("2025-11-30T23:59:59Z")),
            Some(ms("2025-11-24T00:00:00Z"))
        );
        let m = aligner("3M", "UTC", "24x7");
        assert_eq!(
            m.bar_time(ms("2025-12-15T00:00:00Z")),
            Some(ms("2025-10-01T00:00:00Z"))
        );
        let m = aligner("12M", "America/New_York", "0930-1600:23456");
        assert_eq!(
            m.bar_time(ms("2025-06-15T15:00:00Z")),
            Some(ms("2025-01-01T05:00:00Z"))
        );
        let d = aligner("2D", "UTC", "24x7");
        // Epoch day 20423 = 2025-12-01 (odd) -> bucket starts 2025-11-30.
        assert_eq!(
            d.bar_time(ms("2025-12-01T12:00:00Z")),
            Some(ms("2025-11-30T00:00:00Z"))
        );
    }
}
