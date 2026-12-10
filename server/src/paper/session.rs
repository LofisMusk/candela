//! When does a day order expire?
//!
//! A day (`time_in_force: "day"`) order lives until the end of the first
//! regular session of its instrument that ends after the order was placed. An
//! order placed while the market is closed is therefore valid for the next
//! session, as at most brokers. Instruments that trade around the clock
//! (`24x7`) have no session end; their day ends at midnight in the
//! instrument's timezone.

use candela_model::{Instrument, TimestampMs};

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;
/// How far ahead to look for a session end (covers long holiday weekends).
const SEARCH_DAYS: i64 = 10;

/// Expiry time (UTC ms) of a day order of `instrument` placed at `placed_at`,
/// or `None` if no session ends within ten days (the order then stays open).
pub fn day_order_expiry(instrument: &Instrument, placed_at: TimestampMs) -> Option<TimestampMs> {
    let tz = instrument.timezone;
    if instrument.session.is_always() {
        let offset = tz.utc_offset_ms(placed_at);
        let local = placed_at + offset;
        let next_midnight = (local.div_euclid(DAY) + 1) * DAY;
        // The offset at the boundary can differ by a DST change; re-evaluate it there.
        let guess = next_midnight - offset;
        return Some(next_midnight - tz.utc_offset_ms(guess));
    }
    // Sessions start and end on whole minutes: the first minute boundary
    // after `placed_at` where the market goes from open to closed.
    let mut t = (placed_at.div_euclid(MINUTE) + 1) * MINUTE;
    let end = placed_at + SEARCH_DAYS * DAY;
    let mut was_open = instrument.is_open_at(t - MINUTE);
    while t <= end {
        let open = instrument.is_open_at(t);
        if was_open && !open {
            return Some(t);
        }
        was_open = open;
        t += MINUTE;
    }
    None
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use candela_model::{InstrumentKind, Session, Symbol, Timezone};

    use super::*;

    fn instrument(session: &str, tz: &str) -> Instrument {
        Instrument {
            symbol: Symbol::new("ALPACA", "AAPL").unwrap(),
            name: "Apple".into(),
            kind: InstrumentKind::Stock,
            exchange: "NASDAQ".into(),
            currency: "USD".into(),
            base_currency: None,
            tick_size: 0.01,
            timezone: tz.parse::<Timezone>().unwrap(),
            session: session.parse::<Session>().unwrap(),
        }
    }

    /// 2024-01-02 (a Tuesday) 00:00 UTC.
    const TUE: i64 = 1_704_153_600_000;
    const HOUR: i64 = 60 * MINUTE;

    #[test]
    fn regular_session_ends_at_the_close() {
        // New York is UTC-5 in January: 09:30-16:00 local = 14:30-21:00 UTC.
        let nasdaq = instrument("0930-1600:23456", "America/New_York");
        // Placed during the session (15:00 UTC): expires at today's close.
        assert_eq!(
            day_order_expiry(&nasdaq, TUE + 15 * HOUR),
            Some(TUE + 21 * HOUR)
        );
        // Placed one second before the close.
        assert_eq!(
            day_order_expiry(&nasdaq, TUE + 21 * HOUR - 1000),
            Some(TUE + 21 * HOUR)
        );
        // Placed after the close: valid for the next session.
        assert_eq!(
            day_order_expiry(&nasdaq, TUE + 22 * HOUR),
            Some(TUE + DAY + 21 * HOUR)
        );
        // Placed on Friday evening: expires at Monday's close.
        let fri = TUE + 3 * DAY;
        assert_eq!(
            day_order_expiry(&nasdaq, fri + 22 * HOUR),
            Some(fri + 3 * DAY + 21 * HOUR)
        );
    }

    #[test]
    fn around_the_clock_ends_at_local_midnight() {
        let crypto = instrument("24x7", "UTC");
        assert_eq!(day_order_expiry(&crypto, TUE + 5 * HOUR), Some(TUE + DAY));
        assert_eq!(day_order_expiry(&crypto, TUE), Some(TUE + DAY));
        let warsaw = instrument("24x7", "Europe/Warsaw");
        // Midnight in Warsaw (UTC+1 in January) is 23:00 UTC.
        assert_eq!(
            day_order_expiry(&warsaw, TUE + 5 * HOUR),
            Some(TUE + 23 * HOUR)
        );
    }
}
