//! When a bar closes, for aligning requested bars with chart bars.
//!
//! A bar of a 24x7 symbol closes when the next one opens. For symbols with
//! trading sessions the close is clipped to the end of the session: the last
//! hourly bar of a `0930-1600` stock (15:30) closes at 16:00, and so does its
//! daily bar, so a daily value requested from an hourly chart appears on the
//! day's last hourly bar, as in Pine. Holidays are not modelled (a weekly bar
//! whose last weekday is a holiday closes at that weekday's session end).

use chrono::{Datelike, Duration, NaiveDate, NaiveTime, Timelike};

use candela_model::Session;

use crate::hostfns::{Tf, Tz};
use crate::output::SymInfo;

/// Close time (UTC ms) of the bar of `tf` opening at `open`, for a symbol
/// with `info`'s session and time zone.
pub(crate) fn bar_close(open: i64, tf: Tf, info: &SymInfo) -> i64 {
    let tz = Tz::or_utc(&info.timezone);
    let calendar = matches!(tf.unit, 'D' | 'W' | 'M');
    let nominal = if calendar {
        tf.next_start(tf.bar_start(open, tz), tz)
    } else {
        tf.next_start(open, tz)
    };
    let Ok(sess) = info.session.parse::<Session>() else {
        return nominal;
    };
    if sess.is_always() {
        return nominal;
    }
    let end = if calendar {
        period_end(&sess, tz, tf.bar_start(open, tz), nominal)
    } else {
        window_end(&sess, tz, open)
    };
    end.map_or(nominal, |e| e.min(nominal))
}

/// Pine day number (1 = Sunday … 7 = Saturday).
fn pine_day(d: NaiveDate) -> u8 {
    d.weekday().num_days_from_sunday() as u8 + 1
}

fn at(tz: Tz, d: NaiveDate, minute: u16) -> i64 {
    let t = d.and_time(NaiveTime::MIN) + Duration::minutes(i64::from(minute));
    tz.to_utc(t)
}

/// End of the session window that contains the instant `t`.
fn window_end(sess: &Session, tz: Tz, t: i64) -> Option<i64> {
    let local = tz.local(t);
    let d = local.date();
    let m = (local.hour() * 60 + local.minute()) as u16;
    for w in sess.windows() {
        let (s, e) = (w.start_minute(), w.end_minute());
        if s < e {
            if w.trades_on(pine_day(d)) && m >= s && m < e {
                return Some(at(tz, d, e));
            }
        } else {
            // Overnight: the window belongs to the trading date it closes on.
            let next = d.succ_opt()?;
            if m >= s && w.trades_on(pine_day(next)) {
                return Some(at(tz, next, e));
            }
            if m < e && w.trades_on(pine_day(d)) {
                return Some(at(tz, d, e));
            }
        }
    }
    None
}

/// Session end of the last trading date in `[start, nominal)`.
fn period_end(sess: &Session, tz: Tz, start: i64, nominal: i64) -> Option<i64> {
    let first = tz.local(start).date();
    let mut d = tz.local(nominal - 1).date();
    for _ in 0..400 {
        if d < first {
            return None;
        }
        let end = sess
            .windows()
            .iter()
            .filter(|w| w.trades_on(pine_day(d)))
            .map(|w| w.end_minute())
            .max();
        if let Some(e) = end {
            return Some(at(tz, d, e));
        }
        d = d.pred_opt()?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    fn ms(s: &str) -> i64 {
        DateTime::parse_from_rfc3339(s).unwrap().timestamp_millis()
    }

    fn info(tz: &str, session: &str) -> SymInfo {
        SymInfo {
            timezone: tz.to_owned(),
            session: session.to_owned(),
            ..SymInfo::default()
        }
    }

    fn tf(s: &str) -> Tf {
        Tf::parse(s).unwrap()
    }

    #[test]
    fn crypto_bars_close_when_the_next_opens() {
        let i = info("Etc/UTC", "24x7");
        assert_eq!(
            bar_close(ms("2025-12-01T05:00:00Z"), tf("60"), &i),
            ms("2025-12-01T06:00:00Z")
        );
        assert_eq!(
            bar_close(ms("2025-12-01T00:00:00Z"), tf("D"), &i),
            ms("2025-12-02T00:00:00Z")
        );
        // Weekly bars start on Monday.
        assert_eq!(
            bar_close(ms("2025-12-01T00:00:00Z"), tf("W"), &i),
            ms("2025-12-08T00:00:00Z")
        );
        assert_eq!(
            bar_close(ms("2025-12-01T00:00:00Z"), tf("M"), &i),
            ms("2026-01-01T00:00:00Z")
        );
    }

    #[test]
    fn stock_bars_close_at_the_session_end() {
        let i = info("America/New_York", "0930-1600:23456");
        // 15:30 ET hourly bar closes at 16:00 ET.
        assert_eq!(
            bar_close(ms("2025-12-01T20:30:00Z"), tf("60"), &i),
            ms("2025-12-01T21:00:00Z")
        );
        assert_eq!(
            bar_close(ms("2025-12-01T14:30:00Z"), tf("60"), &i),
            ms("2025-12-01T15:30:00Z")
        );
        // Daily bar stamped at 00:00 ET closes at 16:00 ET.
        assert_eq!(
            bar_close(ms("2025-12-01T05:00:00Z"), tf("D"), &i),
            ms("2025-12-01T21:00:00Z")
        );
        // Weekly bar: Friday 16:00 ET.
        assert_eq!(
            bar_close(ms("2025-12-01T05:00:00Z"), tf("W"), &i),
            ms("2025-12-05T21:00:00Z")
        );
    }

    #[test]
    fn overnight_futures_session() {
        let i = info("America/Chicago", "1700-1600:23456");
        // Sunday 18:00 CST hourly bar belongs to Monday's session, ends 16:00 Monday.
        assert_eq!(
            bar_close(ms("2025-12-01T00:00:00Z"), tf("60"), &i),
            ms("2025-12-01T01:00:00Z")
        );
        assert_eq!(
            bar_close(ms("2025-12-01T21:30:00Z"), tf("60"), &i),
            ms("2025-12-01T22:00:00Z")
        );
        assert_eq!(
            bar_close(ms("2025-12-01T06:00:00Z"), tf("D"), &i),
            ms("2025-12-01T22:00:00Z")
        );
    }
}
