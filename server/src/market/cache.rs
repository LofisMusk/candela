//! PostgreSQL bar cache.
//!
//! `bars_cache` holds closed bars; `bars_cache_ranges` records which time
//! ranges are *complete*, because a range without bars is normal (weekends,
//! holidays, before listing) and must not be fetched again and again.
//!
//! Only bars that are certainly closed are stored: a bar opening at `t` is
//! closed once `t + max_bar_len(timeframe) + grace <= now`, where `grace`
//! covers providers that publish late (delayed feeds). Everything newer is
//! fetched from the provider on every request.

use candela_market::Realtime;
use candela_model::{Bar, Timeframe, TimestampMs};
use sqlx::PgPool;

const MINUTE: i64 = 60_000;
const DAY: i64 = 86_400_000;

/// Rows per `INSERT … UNNEST` statement.
const INSERT_CHUNK: usize = 5_000;

/// A half-open time range `[from, to)` in UTC ms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub from: TimestampMs,
    pub to: TimestampMs,
}

impl Span {
    pub fn new(from: TimestampMs, to: TimestampMs) -> Self {
        Self { from, to }
    }

    pub fn is_empty(self) -> bool {
        self.from >= self.to
    }
}

/// Upper bound of how long one bar of `tf` lasts, so that a bar opening at
/// `t` is over by `t + max_bar_len(tf)`.
///
/// Intraday bars are exact. A daily bar is stamped at 00:00 exchange time of
/// its trading date and ends by the end of that date (overnight sessions end
/// on the trading date). Multi-day bars may span weekends and holidays, so
/// they get generous slack; months count as 31 days.
pub fn max_bar_len(tf: Timeframe) -> i64 {
    match tf {
        Timeframe::Seconds(_) | Timeframe::Minutes(_) => tf.nominal_ms(),
        Timeframe::Days(1) => DAY,
        Timeframe::Days(n) => (2 * i64::from(n) + 3) * DAY,
        Timeframe::Weeks(n) => 7 * i64::from(n) * DAY,
        Timeframe::Months(n) => 31 * i64::from(n) * DAY,
    }
}

/// How long after a bar's end the provider may still change it.
pub fn grace(realtime: Realtime) -> i64 {
    match realtime {
        Realtime::Live => 2 * MINUTE,
        Realtime::Delayed { minutes } => (i64::from(minutes) + 2) * MINUTE,
    }
}

/// Bars opening before this instant are closed and may be cached.
pub fn cacheable_end(tf: Timeframe, now: TimestampMs, grace: i64) -> TimestampMs {
    now - grace - max_bar_len(tf)
}

/// Parts of `want` not covered by `covered` (sorted by `from`, disjoint).
pub fn missing(covered: &[Span], want: Span) -> Vec<Span> {
    let mut gaps = Vec::new();
    let mut cursor = want.from;
    for c in covered {
        if c.to <= cursor {
            continue;
        }
        if c.from >= want.to {
            break;
        }
        if c.from > cursor {
            gaps.push(Span::new(cursor, c.from));
        }
        cursor = cursor.max(c.to);
        if cursor >= want.to {
            break;
        }
    }
    if cursor < want.to {
        gaps.push(Span::new(cursor, want.to));
    }
    gaps
}

/// Limits the number of provider round trips: with more than `max` gaps,
/// fetch one span from the first gap's start to the last gap's end.
pub fn coalesce(gaps: Vec<Span>, max: usize) -> Vec<Span> {
    match (gaps.first(), gaps.last()) {
        (Some(first), Some(last)) if gaps.len() > max => vec![Span::new(first.from, last.to)],
        _ => gaps,
    }
}

/// The union of `new` with every range in `existing` it overlaps or touches.
/// Returns the merged range and the `from` keys of the rows it replaces.
pub fn merge(existing: &[Span], new: Span) -> (Span, Vec<TimestampMs>) {
    let mut merged = new;
    let mut replaced = Vec::new();
    for e in existing {
        if e.from <= merged.to && e.to >= merged.from {
            merged = Span::new(merged.from.min(e.from), merged.to.max(e.to));
            replaced.push(e.from);
        }
    }
    (merged, replaced)
}

/// Complete ranges of `(symbol, timeframe)` that overlap `want`, sorted.
pub async fn covered(
    db: &PgPool,
    symbol: &str,
    timeframe: &str,
    want: Span,
) -> sqlx::Result<Vec<Span>> {
    let rows = sqlx::query!(
        "SELECT from_ms, to_ms FROM bars_cache_ranges
         WHERE symbol = $1 AND timeframe = $2 AND from_ms < $4 AND to_ms > $3
         ORDER BY from_ms",
        symbol,
        timeframe,
        want.from,
        want.to,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Span::new(r.from_ms, r.to_ms))
        .collect())
}

/// Cached bars opening in `span`, oldest first.
pub async fn load(
    db: &PgPool,
    symbol: &str,
    timeframe: &str,
    span: Span,
) -> sqlx::Result<Vec<Bar>> {
    let rows = sqlx::query!(
        "SELECT time, open, high, low, close, volume FROM bars_cache
         WHERE symbol = $1 AND timeframe = $2 AND time >= $3 AND time < $4
         ORDER BY time",
        symbol,
        timeframe,
        span.from,
        span.to,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Bar {
            time: r.time,
            open: r.open,
            high: r.high,
            low: r.low,
            close: r.close,
            volume: r.volume,
        })
        .collect())
}

/// Stores closed `bars` and marks `span` as complete, merging it with
/// neighbouring ranges. Concurrent writers of the same series are serialised
/// with a transaction-scoped advisory lock.
pub async fn store(
    db: &PgPool,
    symbol: &str,
    timeframe: &str,
    span: Span,
    bars: &[Bar],
) -> sqlx::Result<()> {
    if span.is_empty() {
        return Ok(());
    }
    let mut tx = db.begin().await?;
    let lock_key = format!("bars_cache:{symbol}:{timeframe}");
    sqlx::query!("SELECT pg_advisory_xact_lock(hashtext($1))", lock_key)
        .fetch_one(&mut *tx)
        .await?;

    for chunk in bars.chunks(INSERT_CHUNK) {
        let time: Vec<i64> = chunk.iter().map(|b| b.time).collect();
        let open: Vec<f64> = chunk.iter().map(|b| b.open).collect();
        let high: Vec<f64> = chunk.iter().map(|b| b.high).collect();
        let low: Vec<f64> = chunk.iter().map(|b| b.low).collect();
        let close: Vec<f64> = chunk.iter().map(|b| b.close).collect();
        let volume: Vec<f64> = chunk.iter().map(|b| b.volume).collect();
        sqlx::query!(
            "INSERT INTO bars_cache (symbol, timeframe, time, open, high, low, close, volume)
             SELECT $1, $2, * FROM UNNEST($3::bigint[], $4::float8[], $5::float8[],
                                          $6::float8[], $7::float8[], $8::float8[])
             ON CONFLICT (symbol, timeframe, time) DO UPDATE SET
                 open = EXCLUDED.open, high = EXCLUDED.high, low = EXCLUDED.low,
                 close = EXCLUDED.close, volume = EXCLUDED.volume",
            symbol,
            timeframe,
            &time,
            &open,
            &high,
            &low,
            &close,
            &volume,
        )
        .execute(&mut *tx)
        .await?;
    }

    // Ranges that overlap or touch the new one.
    let neighbours: Vec<Span> = sqlx::query!(
        "SELECT from_ms, to_ms FROM bars_cache_ranges
         WHERE symbol = $1 AND timeframe = $2 AND from_ms <= $4 AND to_ms >= $3",
        symbol,
        timeframe,
        span.from,
        span.to,
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|r| Span::new(r.from_ms, r.to_ms))
    .collect();
    let (merged, replaced) = merge(&neighbours, span);
    sqlx::query!(
        "DELETE FROM bars_cache_ranges WHERE symbol = $1 AND timeframe = $2 AND from_ms = ANY($3)",
        symbol,
        timeframe,
        &replaced,
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT INTO bars_cache_ranges (symbol, timeframe, from_ms, to_ms) VALUES ($1, $2, $3, $4)",
        symbol,
        timeframe,
        merged.from,
        merged.to,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(from: i64, to: i64) -> Span {
        Span::new(from, to)
    }

    #[test]
    fn missing_finds_every_gap() {
        assert_eq!(missing(&[], s(0, 10)), vec![s(0, 10)]);
        assert_eq!(missing(&[s(0, 10)], s(2, 8)), vec![]);
        assert_eq!(missing(&[s(3, 5)], s(0, 10)), vec![s(0, 3), s(5, 10)]);
        assert_eq!(
            missing(&[s(-5, 2), s(4, 6), s(8, 20)], s(0, 10)),
            vec![s(2, 4), s(6, 8)]
        );
        // Ranges entirely outside the request are ignored.
        assert_eq!(missing(&[s(-10, -5), s(20, 30)], s(0, 10)), vec![s(0, 10)]);
        // Touching ranges leave no gap.
        assert_eq!(missing(&[s(0, 5), s(5, 10)], s(0, 10)), vec![]);
    }

    #[test]
    fn coalesce_caps_round_trips() {
        let gaps = vec![s(0, 1), s(2, 3), s(4, 5)];
        assert_eq!(coalesce(gaps.clone(), 3), gaps);
        assert_eq!(coalesce(gaps, 2), vec![s(0, 5)]);
        assert_eq!(coalesce(vec![], 2), vec![]);
    }

    #[test]
    fn merge_joins_overlapping_and_touching_ranges() {
        let existing = [s(0, 5), s(10, 20), s(30, 40)];
        assert_eq!(merge(&existing, s(5, 10)), (s(0, 20), vec![0, 10]));
        assert_eq!(merge(&existing, s(22, 25)), (s(22, 25), vec![]));
        assert_eq!(merge(&existing, s(15, 35)), (s(10, 40), vec![10, 30]));
        assert_eq!(merge(&[], s(1, 2)), (s(1, 2), vec![]));
    }

    #[test]
    fn bar_length_bounds() {
        assert_eq!(max_bar_len(Timeframe::Minutes(5)), 5 * MINUTE);
        assert_eq!(max_bar_len(Timeframe::Seconds(30)), 30_000);
        assert_eq!(max_bar_len(Timeframe::Days(1)), DAY);
        assert_eq!(max_bar_len(Timeframe::Days(2)), 7 * DAY);
        assert_eq!(max_bar_len(Timeframe::Weeks(1)), 7 * DAY);
        assert_eq!(max_bar_len(Timeframe::Months(1)), 31 * DAY);
        assert_eq!(max_bar_len(Timeframe::Months(3)), 93 * DAY);
    }

    #[test]
    fn only_closed_bars_are_cacheable() {
        let now = 1_000 * DAY;
        let g = grace(Realtime::Live);
        assert_eq!(g, 2 * MINUTE);
        // A 1-minute bar that opened 3 minutes ago is closed (1 min + 2 min grace).
        let end = cacheable_end(Timeframe::Minutes(1), now, g);
        assert_eq!(end, now - 3 * MINUTE);
        // Delayed feeds wait for the delay too.
        let delayed = grace(Realtime::Delayed { minutes: 15 });
        assert_eq!(
            cacheable_end(Timeframe::Days(1), now, delayed),
            now - DAY - 17 * MINUTE
        );
    }
}
