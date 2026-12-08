//! Real-time bars of any timeframe, built from one upstream stream per symbol.
//!
//! The gateway subscribes once per symbol to trades and **1-minute** bars and
//! builds every timeframe its clients asked for from those, so a chart on 5m
//! and another on 1D share one upstream subscription.
//!
//! - Minute-based timeframes merge 1-minute bars. Providers differ in when
//!   minute bars arrive (Binance streams the forming minute; Alpaca sends a
//!   minute only after it closed), so trades *newer than the latest minute
//!   bar* are kept as a "tail" that keeps the forming bar live until the
//!   minute bar replaces it.
//! - Second timeframes are built from trades only.
//!
//! A new aggregator is seeded from history so its first update is a whole
//! bar, not just the minutes since the subscription started: intraday
//! timeframes replay the 1-minute bars of the current bucket (exact); daily
//! and longer ones start from the forming bar of that timeframe. In the
//! latter case the volume traded in the rest of the seed's minute is not
//! counted (at most one minute of volume).

use candela_market::BarBuilder;
use candela_model::{Bar, BarAligner, Instrument, Tick, Timeframe, TimestampMs};

const MINUTE: i64 = 60_000;

/// A bar update for subscribers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Update {
    pub bar: Bar,
    /// `true` once the bar is final.
    pub closed: bool,
}

/// History used to start an aggregator mid-bar.
#[derive(Debug, Clone, PartialEq)]
pub enum Seed {
    /// Nothing (history unavailable): the first bar starts with the stream.
    None,
    /// The 1-minute bars of the current bucket, oldest first.
    Minutes(Vec<Bar>),
    /// The forming bar of the target timeframe.
    Forming(Bar),
}

/// Builds one timeframe for one instrument.
#[derive(Debug)]
pub struct LiveBars {
    timeframe: Timeframe,
    mode: Mode,
}

#[derive(Debug)]
enum Mode {
    Trades(BarBuilder),
    Minutes(MinuteBars),
}

impl LiveBars {
    pub fn new(timeframe: Timeframe, instrument: &Instrument) -> Self {
        let aligner = BarAligner::for_instrument(timeframe, instrument);
        let mode = match timeframe {
            Timeframe::Seconds(_) => Mode::Trades(BarBuilder::new(aligner)),
            _ => Mode::Minutes(MinuteBars::new(aligner)),
        };
        Self { timeframe, mode }
    }

    pub fn timeframe(&self) -> Timeframe {
        self.timeframe
    }

    /// Which seed suits this timeframe (see the module docs).
    pub fn seed_kind(timeframe: Timeframe) -> SeedKind {
        match timeframe {
            Timeframe::Seconds(_) | Timeframe::Minutes(1) => SeedKind::None,
            Timeframe::Minutes(_) => SeedKind::Minutes,
            _ => SeedKind::Forming,
        }
    }

    /// Starts from history. Call before pushing live data.
    pub fn seed(&mut self, seed: Seed, now: TimestampMs) {
        let Mode::Minutes(m) = &mut self.mode else {
            return;
        };
        match seed {
            Seed::None => {}
            Seed::Minutes(bars) => {
                for bar in bars {
                    m.push_minute(bar);
                }
            }
            Seed::Forming(bar) => m.seed_forming(bar, now),
        }
    }

    /// A 1-minute bar (forming or closed) from the stream.
    pub fn push_minute(&mut self, bar: Bar) -> Vec<Update> {
        match &mut self.mode {
            Mode::Minutes(m) => m.push_minute(bar),
            Mode::Trades(_) => Vec::new(),
        }
    }

    /// A trade from the stream.
    pub fn push_trade(&mut self, tick: Tick) -> Vec<Update> {
        match &mut self.mode {
            Mode::Minutes(m) => m.push_trade(tick),
            Mode::Trades(builder) => {
                let mut out = Vec::new();
                if let Some(done) = builder.push_trade(tick) {
                    out.push(Update {
                        bar: done,
                        closed: true,
                    });
                }
                if let Some(bar) = builder.current() {
                    out.push(Update { bar, closed: false });
                }
                out
            }
        }
    }
}

/// The history a new aggregator wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeedKind {
    None,
    Minutes,
    Forming,
}

/// Trades newer than every minute bar seen so far.
#[derive(Debug, Clone, Copy)]
struct Tail {
    bucket: TimestampMs,
    /// Minute of the first trade in the tail.
    first_minute: TimestampMs,
    bar: Bar,
}

#[derive(Debug)]
struct MinuteBars {
    aligner: BarAligner,
    bucket: Option<TimestampMs>,
    /// Finished minutes of the current bucket (and the seed), time = bucket.
    base: Option<Bar>,
    /// Latest minute bar; may still be updated.
    minute: Option<Bar>,
    /// Minute whose volume is partly inside a `Seed::Forming` seed.
    seed_minute: Option<TimestampMs>,
    tail: Option<Tail>,
}

impl MinuteBars {
    fn new(aligner: BarAligner) -> Self {
        Self {
            aligner,
            bucket: None,
            base: None,
            minute: None,
            seed_minute: None,
            tail: None,
        }
    }

    fn seed_forming(&mut self, bar: Bar, now: TimestampMs) {
        let bucket = self.aligner.bar_time(bar.time);
        if self.bucket.is_some() || bucket.is_none() || bucket != self.aligner.bar_time(now) {
            // Already running, or the bar is not the forming one (market closed).
            return;
        }
        self.bucket = bucket;
        self.base = bucket.map(|time| Bar { time, ..bar });
        self.seed_minute = Some(now.div_euclid(MINUTE) * MINUTE);
    }

    fn start(&mut self, bucket: TimestampMs) {
        self.bucket = Some(bucket);
        self.base = None;
        self.minute = None;
        self.seed_minute = None;
        if self.tail.is_some_and(|t| t.bucket < bucket) {
            self.tail = None;
        }
    }

    /// The seed already counted part of its minute's volume.
    fn folded(&self, minute: Bar) -> Bar {
        if self.seed_minute == Some(minute.time) {
            Bar {
                volume: 0.0,
                ..minute
            }
        } else {
            minute
        }
    }

    /// The bucket's bar from minute data only.
    fn source_bar(&self) -> Option<Bar> {
        let bucket = self.bucket?;
        match self.minute {
            Some(m) => Some(merge(self.base, self.folded(m), bucket)),
            None => self.base,
        }
    }

    /// The bucket's bar including the trade tail.
    fn current(&self) -> Option<Bar> {
        let bucket = self.bucket?;
        let source = self.source_bar();
        match self.tail {
            Some(t) if t.bucket == bucket => Some(merge(source, t.bar, bucket)),
            _ => source,
        }
    }

    fn push_minute(&mut self, m: Bar) -> Vec<Update> {
        let mut out = Vec::new();
        let Some(bucket) = self.aligner.bar_time(m.time) else {
            return out;
        };
        if self.seed_minute.is_some_and(|s| m.time < s) {
            return out; // already inside the seed
        }
        match self.bucket {
            Some(cur) if bucket < cur => return out,
            Some(cur) if bucket > cur => {
                if let Some(done) = self.source_bar() {
                    out.push(Update {
                        bar: done,
                        closed: true,
                    });
                }
                self.start(bucket);
            }
            None => self.start(bucket),
            Some(_) => {}
        }
        match self.minute {
            Some(p) if p.time > m.time => return out, // stale
            Some(p) if p.time < m.time => {
                self.base = Some(merge(self.base, self.folded(p), bucket));
                self.minute = Some(m);
            }
            _ => self.minute = Some(m),
        }
        if self.tail.is_some_and(|t| t.first_minute <= m.time) {
            self.tail = None;
        }
        if let Some(bar) = self.current() {
            out.push(Update { bar, closed: false });
        }
        out
    }

    fn push_trade(&mut self, t: Tick) -> Vec<Update> {
        let Some(bucket) = self.aligner.bar_time(t.time) else {
            return Vec::new();
        };
        let covered_until = self
            .minute
            .map(|m| m.time + MINUTE)
            .or(self.seed_minute.map(|s| s + MINUTE));
        if covered_until.is_some_and(|c| t.time < c) || self.bucket.is_some_and(|b| bucket < b) {
            return Vec::new(); // minute bars already contain it
        }
        let tick_bar = Bar {
            time: bucket,
            open: t.price,
            high: t.price,
            low: t.price,
            close: t.price,
            volume: t.size,
        };
        match &mut self.tail {
            Some(tail) if tail.bucket == bucket => {
                tail.bar = merge(Some(tail.bar), tick_bar, bucket)
            }
            Some(tail) if tail.bucket > bucket => return Vec::new(),
            _ => {
                self.tail = Some(Tail {
                    bucket,
                    first_minute: t.time.div_euclid(MINUTE) * MINUTE,
                    bar: tick_bar,
                });
            }
        }
        let bar = if self.bucket == Some(bucket) {
            self.current()
        } else {
            self.tail.map(|t| t.bar)
        };
        bar.map(|bar| Update { bar, closed: false })
            .into_iter()
            .collect()
    }
}

/// `b` appended to `a` (if any), stamped `time`.
fn merge(a: Option<Bar>, b: Bar, time: TimestampMs) -> Bar {
    match a {
        None => Bar { time, ..b },
        Some(a) => Bar {
            time,
            open: a.open,
            high: a.high.max(b.high),
            low: a.low.min(b.low),
            close: b.close,
            volume: a.volume + b.volume,
        },
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use candela_model::{InstrumentKind, Session, Timezone};

    use super::*;

    fn crypto() -> Instrument {
        Instrument {
            symbol: "TEST:BTCUSDT".parse().unwrap(),
            name: "BTC".into(),
            kind: InstrumentKind::Crypto,
            exchange: "TEST".into(),
            currency: "USDT".into(),
            base_currency: Some("BTC".into()),
            tick_size: 0.01,
            timezone: Timezone::UTC,
            session: Session::always(),
        }
    }

    fn bar(time: i64, o: f64, h: f64, l: f64, c: f64, v: f64) -> Bar {
        Bar {
            time,
            open: o,
            high: h,
            low: l,
            close: c,
            volume: v,
        }
    }

    fn tick(time: i64, price: f64, size: f64) -> Tick {
        Tick { time, price, size }
    }

    const M: i64 = MINUTE;

    #[test]
    fn merges_forming_minutes_and_closes_on_next_bucket() {
        let mut live = LiveBars::new(Timeframe::Minutes(5), &crypto());
        // Forming minute 0, updated in place.
        live.push_minute(bar(0, 10.0, 11.0, 9.0, 10.5, 1.0));
        let u = live.push_minute(bar(0, 10.0, 12.0, 9.0, 11.0, 2.0));
        assert_eq!(
            u,
            vec![Update {
                bar: bar(0, 10.0, 12.0, 9.0, 11.0, 2.0),
                closed: false
            }]
        );
        // Minute 1 folds minute 0 into the base.
        let u = live.push_minute(bar(M, 11.0, 11.5, 8.0, 9.0, 3.0));
        assert_eq!(u[0].bar, bar(0, 10.0, 12.0, 8.0, 9.0, 5.0));
        // A stale update of minute 0 is ignored.
        assert!(
            live.push_minute(bar(0, 1.0, 99.0, 1.0, 1.0, 9.0))
                .is_empty()
        );
        // Minute 5 starts the next bucket and closes the first.
        let u = live.push_minute(bar(5 * M, 9.0, 9.5, 8.5, 9.2, 1.0));
        assert_eq!(
            u,
            vec![
                Update {
                    bar: bar(0, 10.0, 12.0, 8.0, 9.0, 5.0),
                    closed: true
                },
                Update {
                    bar: bar(5 * M, 9.0, 9.5, 8.5, 9.2, 1.0),
                    closed: false
                },
            ]
        );
        // Older buckets are ignored.
        assert!(
            live.push_minute(bar(4 * M, 1.0, 1.0, 1.0, 1.0, 1.0))
                .is_empty()
        );
    }

    #[test]
    fn trades_extend_the_bar_until_the_minute_bar_arrives() {
        // Alpaca-style: minute bars arrive only after the minute closed.
        let mut live = LiveBars::new(Timeframe::Minutes(5), &crypto());
        live.push_minute(bar(0, 10.0, 11.0, 9.0, 10.0, 1.0));
        // Trades in minute 0 are already in its bar.
        assert!(live.push_trade(tick(30_000, 50.0, 1.0)).is_empty());
        // Trades in minute 1 form the tail.
        let u = live.push_trade(tick(M + 1_000, 12.0, 2.0));
        assert_eq!(u[0].bar, bar(0, 10.0, 12.0, 9.0, 12.0, 3.0));
        let u = live.push_trade(tick(M + 2_000, 8.0, 1.0));
        assert_eq!(u[0].bar, bar(0, 10.0, 12.0, 8.0, 8.0, 4.0));
        // The closed minute 1 bar replaces the tail (no double counting).
        let u = live.push_minute(bar(M, 12.0, 12.0, 8.0, 8.0, 3.0));
        assert_eq!(u[0].bar, bar(0, 10.0, 12.0, 8.0, 8.0, 4.0));
        // A trade in the next bucket shows that bar before any minute bar.
        let u = live.push_trade(tick(5 * M + 10, 7.0, 1.0));
        assert_eq!(
            u,
            vec![Update {
                bar: bar(5 * M, 7.0, 7.0, 7.0, 7.0, 1.0),
                closed: false
            }]
        );
        // The late minute 4 still lands in the first bucket, then minute 5
        // closes it and keeps the tail of bucket 2 until its own bar.
        let u = live.push_minute(bar(4 * M, 8.0, 8.5, 7.5, 8.2, 1.0));
        assert_eq!(u[0].bar, bar(0, 10.0, 12.0, 7.5, 8.2, 5.0));
        let u = live.push_minute(bar(5 * M, 7.0, 7.0, 7.0, 7.0, 1.0));
        assert_eq!(
            u[0],
            Update {
                bar: bar(0, 10.0, 12.0, 7.5, 8.2, 5.0),
                closed: true
            }
        );
        assert_eq!(u[1].bar, bar(5 * M, 7.0, 7.0, 7.0, 7.0, 1.0));
    }

    #[test]
    fn minute_seed_replays_the_bucket() {
        let mut live = LiveBars::new(Timeframe::Minutes(5), &crypto());
        assert_eq!(
            LiveBars::seed_kind(Timeframe::Minutes(5)),
            SeedKind::Minutes
        );
        live.seed(
            Seed::Minutes(vec![
                bar(0, 10.0, 11.0, 9.0, 10.0, 1.0),
                bar(M, 10.0, 13.0, 10.0, 12.0, 1.0),
            ]),
            M + 30_000,
        );
        // The stream continues the forming minute 1.
        let u = live.push_minute(bar(M, 10.0, 13.0, 10.0, 12.5, 2.0));
        assert_eq!(u[0].bar, bar(0, 10.0, 13.0, 9.0, 12.5, 3.0));
    }

    #[test]
    fn forming_seed_skips_older_minutes() {
        let day = 86_400_000;
        let mut live = LiveBars::new(Timeframe::Days(1), &crypto());
        assert_eq!(LiveBars::seed_kind(Timeframe::Days(1)), SeedKind::Forming);
        let now = day + 10 * M + 30_000;
        live.seed(
            Seed::Forming(bar(day, 100.0, 110.0, 90.0, 105.0, 50.0)),
            now,
        );
        // Minutes before the seed's minute are already counted.
        assert!(
            live.push_minute(bar(day + 9 * M, 1.0, 999.0, 1.0, 1.0, 9.0))
                .is_empty()
        );
        // The seed's own minute adds prices but no volume.
        let u = live.push_minute(bar(day + 10 * M, 105.0, 111.0, 104.0, 106.0, 4.0));
        assert_eq!(u[0].bar, bar(day, 100.0, 111.0, 90.0, 106.0, 50.0));
        // Later minutes count fully.
        let u = live.push_minute(bar(day + 11 * M, 106.0, 107.0, 89.0, 107.0, 2.0));
        assert_eq!(u[0].bar, bar(day, 100.0, 111.0, 89.0, 107.0, 52.0));
    }

    #[test]
    fn forming_seed_ignores_a_closed_bar() {
        let day = 86_400_000;
        let mut live = LiveBars::new(Timeframe::Days(1), &crypto());
        live.seed(Seed::Forming(bar(0, 1.0, 1.0, 1.0, 1.0, 1.0)), day + 5);
        let u = live.push_minute(bar(day, 2.0, 2.0, 2.0, 2.0, 1.0));
        assert_eq!(
            u,
            vec![Update {
                bar: bar(day, 2.0, 2.0, 2.0, 2.0, 1.0),
                closed: false
            }]
        );
    }

    #[test]
    fn seconds_are_built_from_trades() {
        let mut live = LiveBars::new(Timeframe::Seconds(5), &crypto());
        assert_eq!(LiveBars::seed_kind(Timeframe::Seconds(5)), SeedKind::None);
        assert!(live.push_minute(bar(0, 1.0, 1.0, 1.0, 1.0, 1.0)).is_empty());
        live.push_trade(tick(1_000, 10.0, 1.0));
        let u = live.push_trade(tick(2_000, 11.0, 2.0));
        assert_eq!(
            u,
            vec![Update {
                bar: bar(0, 10.0, 11.0, 10.0, 11.0, 3.0),
                closed: false
            }]
        );
        let u = live.push_trade(tick(5_000, 9.0, 1.0));
        assert_eq!(
            u[0],
            Update {
                bar: bar(0, 10.0, 11.0, 10.0, 11.0, 3.0),
                closed: true
            }
        );
        assert_eq!(u[1].bar, bar(5_000, 9.0, 9.0, 9.0, 9.0, 1.0));
    }
}
