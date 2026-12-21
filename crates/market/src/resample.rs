//! The shared resampler: builds bars of any timeframe from smaller bars or
//! trades, using `candela_model::BarAligner` for bucket boundaries.

use std::collections::HashMap;
use std::future::Future;

use candela_model::{Bar, BarAligner, Instrument, Symbol, Tick, Timeframe, TimestampMs};
use futures_util::StreamExt;

use crate::{Error, EventStream, HistoryRequest, Result, StreamEvent};

/// Upper bound on source bars one history request may fetch. The server is
/// expected to ask for sensible windows; this guards against runaway loops.
const MAX_SOURCE_BARS: i64 = 500_000;

const DAY_MS: i64 = 86_400_000;

/// Incrementally builds bars of one timeframe.
///
/// Feed it source bars (oldest first) with [`push_bar`](Self::push_bar) or
/// trades with [`push_trade`](Self::push_trade). The most recent source bar
/// may be pushed again with the same `time` to update it in place (a forming
/// bar from a live stream); it is merged for good once a newer one arrives.
/// Source data outside the instrument's session is ignored for intraday
/// targets.
#[derive(Debug, Clone)]
pub struct BarBuilder {
    aligner: BarAligner,
    bucket: Option<TimestampMs>,
    /// Merged, final source data of the current bucket (time = bucket).
    merged: Option<Bar>,
    /// Latest source bar, may still change (keeps its own time).
    pending: Option<Bar>,
}

impl BarBuilder {
    /// Creates a builder for the aligner's timeframe.
    pub fn new(aligner: BarAligner) -> Self {
        Self {
            aligner,
            bucket: None,
            merged: None,
            pending: None,
        }
    }

    /// Adds a source bar. Returns the previous bar when this one starts a new
    /// bucket. Bars older than the current bucket are ignored.
    pub fn push_bar(&mut self, bar: Bar) -> Option<Bar> {
        let bucket = self.aligner.bar_time(bar.time)?;
        let completed = self.roll(bucket)?;
        match self.pending {
            Some(p) if p.time == bar.time => self.pending = Some(bar),
            Some(p) if p.time > bar.time => {}
            Some(p) => {
                self.merged = Some(merge(self.merged, p, bucket));
                self.pending = Some(bar);
            }
            None => self.pending = Some(bar),
        }
        completed
    }

    /// Adds a trade. Returns the previous bar when this trade starts a new
    /// bucket.
    pub fn push_trade(&mut self, tick: Tick) -> Option<Bar> {
        let bucket = self.aligner.bar_time(tick.time)?;
        let completed = self.roll(bucket)?;
        let bar = Bar {
            time: tick.time,
            open: tick.price,
            high: tick.price,
            low: tick.price,
            close: tick.price,
            volume: tick.size,
        };
        self.merged = Some(merge(self.merged, bar, bucket));
        completed
    }

    /// The bar being built, if any.
    pub fn current(&self) -> Option<Bar> {
        let bucket = self.bucket?;
        match (self.merged, self.pending) {
            (m, Some(p)) => Some(merge(m, p, bucket)),
            (Some(m), None) => Some(m),
            (None, None) => None,
        }
    }

    /// Consumes the builder and returns the last (possibly partial) bar.
    pub fn finish(self) -> Option<Bar> {
        self.current()
    }

    /// Moves to `bucket` if it is newer. Outer `None` = stale input (ignore);
    /// inner value = the completed bar, if the bucket changed.
    fn roll(&mut self, bucket: TimestampMs) -> Option<Option<Bar>> {
        match self.bucket {
            Some(b) if bucket < b => None,
            Some(b) if bucket == b => Some(None),
            _ => {
                let completed = self.current();
                self.bucket = Some(bucket);
                self.merged = None;
                self.pending = None;
                Some(completed)
            }
        }
    }
}

/// Merges `next` into `acc` (or starts a bar from it) stamped at `bucket`.
fn merge(acc: Option<Bar>, next: Bar, bucket: TimestampMs) -> Bar {
    match acc {
        None => Bar {
            time: bucket,
            ..next
        },
        Some(a) => Bar {
            time: bucket,
            open: a.open,
            high: a.high.max(next.high),
            low: a.low.min(next.low),
            close: next.close,
            volume: a.volume + next.volume,
        },
    }
}

/// Resamples bars (sorted oldest first) to the aligner's timeframe. Also
/// normalises stamps when source and target timeframe are the same.
pub fn resample(bars: &[Bar], aligner: &BarAligner) -> Vec<Bar> {
    let mut builder = BarBuilder::new(aligner.clone());
    let mut out: Vec<Bar> = bars.iter().filter_map(|b| builder.push_bar(*b)).collect();
    out.extend(builder.finish());
    out
}

/// Resamples 1-minute bars (sorted oldest first) of one instrument to
/// `target`, keeping only minutes inside the instrument's regular session.
///
/// [`resample`] already drops out-of-session bars for intraday targets; for
/// daily and longer ones the aligner falls back to the calendar date, which
/// would fold pre- and post-market trading into a stock's daily bar. Daily
/// bars built here therefore match the exchange's session: the regular
/// 09:30–16:00 session for US equities, the 17:00 CT roll for CME Globex.
pub fn resample_session(minutes: &[Bar], instrument: &Instrument, target: Timeframe) -> Vec<Bar> {
    let in_session: Vec<Bar> = minutes
        .iter()
        .filter(|b| instrument.is_open_at(b.time))
        .copied()
        .collect();
    resample(&in_session, &BarAligner::for_instrument(target, instrument))
}

/// Picks the largest of a provider's `natives` from which `target` can be
/// built for `instrument` (exact match preferred).
///
/// Providers align native intraday bars to the UTC clock, so an intraday
/// source also has to divide every session opening time and the timezone's
/// UTC offset at `at` (e.g. a `0930` stock open rules out 60-minute sources).
pub fn source_timeframe(
    target: Timeframe,
    natives: &[Timeframe],
    instrument: &Instrument,
    at: TimestampMs,
) -> Option<Timeframe> {
    if natives.contains(&target) && grid_ok(target, instrument, at) {
        return Some(target);
    }
    natives
        .iter()
        .copied()
        .filter(|&n| target.can_resample_from(n) && grid_ok(n, instrument, at))
        .max_by_key(|n| n.nominal_ms())
}

fn grid_ok(source: Timeframe, instrument: &Instrument, at: TimestampMs) -> bool {
    let Some(step) = source.intraday_ms() else {
        return true;
    };
    let offset_ok = instrument.timezone.utc_offset_ms(at) % step == 0;
    let windows_ok = instrument
        .session
        .windows()
        .iter()
        .all(|w| (i64::from(w.start_minute()) * 60_000) % step == 0);
    offset_ok && windows_ok
}

/// Runs a history request: chooses the source timeframe, lets `fetch` load
/// source bars for a window, then sorts, de-duplicates, resamples and trims.
pub(crate) async fn history_with<F, Fut>(
    req: &HistoryRequest,
    natives: &[Timeframe],
    instrument: &Instrument,
    fetch: F,
) -> Result<Vec<Bar>>
where
    F: FnOnce(Timeframe, TimestampMs, TimestampMs) -> Fut,
    Fut: Future<Output = Result<Vec<Bar>>>,
{
    if req.to <= req.from {
        return Ok(Vec::new());
    }
    let source =
        source_timeframe(req.timeframe, natives, instrument, req.from).ok_or_else(|| {
            Error::Unsupported(format!(
                "timeframe {} for {}",
                req.timeframe, instrument.symbol
            ))
        })?;
    if (req.to - req.from) / source.nominal_ms() > MAX_SOURCE_BARS {
        return Err(Error::Unsupported(format!(
            "range too large for {source} source bars; request a smaller window"
        )));
    }
    let aligner = BarAligner::for_instrument(req.timeframe, instrument);
    let start = aligner.bar_time(req.from).unwrap_or(req.from).min(req.from);
    // Overnight sessions open the day before their trading date.
    let fetch_from = if req.timeframe.is_intraday() {
        start
    } else {
        start - DAY_MS
    };
    let mut bars = fetch(source, fetch_from, req.to).await?;
    bars.sort_by_key(|b| b.time);
    bars.dedup_by_key(|b| b.time);
    let mut out = resample(&bars, &aligner);
    out.retain(|b| b.time >= start && b.time < req.to);
    Ok(out)
}

/// Converts `Bar` events of a native stream timeframe into `target` bars
/// for each instrument. Other events pass through. A target bar is reported
/// `closed` when the first source bar of the next bucket arrives.
pub(crate) fn aggregate_stream(
    stream: EventStream,
    target: Timeframe,
    instruments: Vec<Instrument>,
) -> EventStream {
    let builders: HashMap<Symbol, BarBuilder> = instruments
        .iter()
        .map(|i| {
            (
                i.symbol.clone(),
                BarBuilder::new(BarAligner::for_instrument(target, i)),
            )
        })
        .collect();
    stream
        .scan(builders, move |builders, item| {
            let out: Vec<Result<StreamEvent>> = match item {
                Ok(StreamEvent::Bar { symbol, bar, .. }) => match builders.get_mut(&symbol) {
                    Some(b) => {
                        let mut events = Vec::new();
                        if let Some(done) = b.push_bar(bar) {
                            events.push(Ok(StreamEvent::Bar {
                                symbol: symbol.clone(),
                                timeframe: target,
                                bar: done,
                                closed: true,
                            }));
                        }
                        if let Some(cur) = b.current() {
                            events.push(Ok(StreamEvent::Bar {
                                symbol,
                                timeframe: target,
                                bar: cur,
                                closed: false,
                            }));
                        }
                        events
                    }
                    None => Vec::new(),
                },
                other => vec![other],
            };
            futures_util::future::ready(Some(futures_util::stream::iter(out)))
        })
        .flatten()
        .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_model::InstrumentKind;

    const MIN: i64 = 60_000;

    fn instrument(tz: &str, session: &str) -> Instrument {
        Instrument {
            symbol: "TEST:X".parse().unwrap(),
            name: "X".into(),
            kind: InstrumentKind::Stock,
            exchange: "TEST".into(),
            currency: "USD".into(),
            base_currency: None,
            tick_size: 0.01,
            timezone: tz.parse().unwrap(),
            session: session.parse().unwrap(),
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

    fn tf(s: &str) -> Timeframe {
        s.parse().unwrap()
    }

    #[test]
    fn resample_1m_to_3m_exact_values() {
        let crypto = instrument("UTC", "24x7");
        let src = [
            bar(0, 10.0, 12.0, 9.0, 11.0, 1.0),
            bar(MIN, 11.0, 15.0, 10.5, 14.0, 2.0),
            bar(2 * MIN, 14.0, 14.5, 8.0, 9.0, 3.5),
            bar(3 * MIN, 9.0, 9.5, 8.5, 9.25, 0.5),
            // gap at 4m
            bar(5 * MIN, 9.25, 10.0, 9.0, 9.75, 4.0),
        ];
        let out = resample(&src, &BarAligner::for_instrument(tf("3"), &crypto));
        assert_eq!(
            out,
            vec![
                bar(0, 10.0, 15.0, 8.0, 9.0, 6.5),
                bar(3 * MIN, 9.0, 10.0, 8.5, 9.75, 4.5),
            ]
        );
    }

    #[test]
    fn resample_drops_extended_hours_and_aligns_to_open() {
        let aapl = instrument("America/New_York", "0930-1600:23456");
        // 2025-12-01 14:00Z = 09:00 EST (pre-market), then 30-minute bars from the open.
        let t0 = 1_764_597_600_000;
        let src = [
            bar(t0, 1.0, 1.0, 1.0, 1.0, 100.0),
            bar(t0 + 30 * MIN, 2.0, 3.0, 2.0, 3.0, 1.0),
            bar(t0 + 60 * MIN, 3.0, 4.0, 2.5, 3.5, 2.0),
            bar(t0 + 90 * MIN, 3.5, 3.6, 3.4, 3.4, 3.0),
        ];
        let out = resample(&src, &BarAligner::for_instrument(tf("60"), &aapl));
        assert_eq!(
            out,
            vec![
                bar(t0 + 30 * MIN, 2.0, 4.0, 2.0, 3.5, 3.0),
                bar(t0 + 90 * MIN, 3.5, 3.6, 3.4, 3.4, 3.0),
            ]
        );
    }

    #[test]
    fn builder_updates_pending_bar_in_place() {
        let crypto = instrument("UTC", "24x7");
        let mut b = BarBuilder::new(BarAligner::for_instrument(tf("5"), &crypto));
        assert_eq!(b.push_bar(bar(0, 1.0, 2.0, 1.0, 2.0, 1.0)), None);
        // Same source bar updated: replaces, does not double count.
        assert_eq!(b.push_bar(bar(0, 1.0, 3.0, 0.5, 2.5, 4.0)), None);
        assert_eq!(b.push_bar(bar(MIN, 2.5, 2.6, 2.4, 2.4, 1.0)), None);
        assert_eq!(b.current(), Some(bar(0, 1.0, 3.0, 0.5, 2.4, 5.0)));
        // Stale bar ignored.
        assert_eq!(b.push_bar(bar(0, 9.0, 9.0, 9.0, 9.0, 9.0)), None);
        let done = b.push_bar(bar(5 * MIN, 2.4, 2.4, 2.4, 2.4, 1.0));
        assert_eq!(done, Some(bar(0, 1.0, 3.0, 0.5, 2.4, 5.0)));
        assert_eq!(b.finish(), Some(bar(5 * MIN, 2.4, 2.4, 2.4, 2.4, 1.0)));
    }

    #[test]
    fn builder_from_trades() {
        let crypto = instrument("UTC", "24x7");
        let mut b = BarBuilder::new(BarAligner::for_instrument(tf("1"), &crypto));
        let t = |time, price, size| Tick { time, price, size };
        assert_eq!(b.push_trade(t(1_000, 100.0, 0.5)), None);
        assert_eq!(b.push_trade(t(20_000, 101.5, 0.25)), None);
        assert_eq!(b.push_trade(t(59_999, 99.0, 1.0)), None);
        let done = b.push_trade(t(60_000, 99.5, 2.0));
        assert_eq!(done, Some(bar(0, 100.0, 101.5, 99.0, 99.0, 1.75)));
    }

    #[test]
    fn weekly_from_daily_futures() {
        let es = instrument("America/Chicago", "1700-1600:23456");
        // Daily bars stamped at 00:00 CST (06:00Z), Mon 2025-12-01 .. Mon 2025-12-08.
        let d0 = 1_764_568_800_000;
        let src: Vec<Bar> = (0..8)
            .map(|i| {
                let p = 100.0 + f64::from(i);
                bar(
                    d0 + i64::from(i) * DAY_MS,
                    p,
                    p + 1.0,
                    p - 1.0,
                    p + 0.5,
                    10.0,
                )
            })
            .collect();
        let out = resample(&src, &BarAligner::for_instrument(tf("W"), &es));
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], bar(d0, 100.0, 107.0, 99.0, 106.5, 70.0));
        assert_eq!(
            out[1],
            bar(d0 + 7 * DAY_MS, 107.0, 108.0, 106.0, 107.5, 10.0)
        );
    }

    #[test]
    fn cme_daily_rolls_at_1700_central() {
        let es = instrument("America/Chicago", "1700-1600:23456");
        let utc_mon = 1_764_547_200_000; // 2025-12-01T00:00Z
        let h = 60 * MIN;
        let src = [
            // Sunday 17:00 CT: first minute of Monday's session.
            bar(utc_mon - h, 6800.0, 6801.0, 6799.0, 6800.5, 100.0),
            // Monday 15:59 CT: last minute of Monday's session.
            bar(
                utc_mon + 21 * h + 59 * MIN,
                6810.0,
                6812.25,
                6795.5,
                6811.0,
                50.0,
            ),
            // Monday 16:30 CT: maintenance break, not in any session.
            bar(utc_mon + 22 * h + 30 * MIN, 1.0, 9999.0, 0.25, 1.0, 7.0),
            // Monday 17:00 CT: Tuesday's session.
            bar(utc_mon + 23 * h, 6812.0, 6815.0, 6811.75, 6814.0, 20.0),
        ];
        let out = resample_session(&src, &es, tf("1D"));
        // Daily bars are stamped 00:00 CT of the trading date (06:00Z).
        let mon_ct = utc_mon + 6 * h;
        assert_eq!(
            out,
            vec![
                bar(mon_ct, 6800.0, 6812.25, 6795.5, 6811.0, 150.0),
                bar(mon_ct + DAY_MS, 6812.0, 6815.0, 6811.75, 6814.0, 20.0),
            ]
        );
        // The same minutes as a 4-hour series: Monday's session opens a bucket
        // at 17:00 CT Sunday, the break minute is dropped.
        let four = resample_session(&src, &es, tf("240"));
        assert_eq!(four.len(), 3);
        assert_eq!(four[0].time, utc_mon - h);
        assert_eq!(four[2].time, utc_mon + 23 * h);
    }

    #[test]
    fn us_daily_uses_the_regular_session_only() {
        let aapl = instrument("America/New_York", "0930-1600:23456");
        let t0900 = 1_764_597_600_000; // 2025-12-01 09:00 EST
        let src = [
            bar(t0900, 280.0, 290.0, 270.0, 285.0, 1000.0), // pre-market
            bar(t0900 + 30 * MIN, 281.0, 282.5, 280.5, 282.0, 300.0), // 09:30
            bar(t0900 + 419 * MIN, 283.0, 284.0, 279.75, 283.5, 200.0), // 15:59
            bar(t0900 + 420 * MIN, 284.0, 299.0, 260.0, 286.0, 900.0), // 16:00 post-market
        ];
        let out = resample_session(&src, &aapl, tf("1D"));
        // Stamped 00:00 ET (05:00Z) of the trading date.
        assert_eq!(
            out,
            vec![bar(1_764_565_200_000, 281.0, 284.0, 279.75, 283.5, 500.0)]
        );
        // Weekly from the same minutes: Monday 00:00 ET.
        let week = resample_session(&src, &aapl, tf("1W"));
        assert_eq!(week, out);
    }

    #[test]
    fn source_selection_respects_session_grid() {
        let natives = [
            tf("1"),
            tf("5"),
            tf("15"),
            tf("30"),
            tf("60"),
            tf("240"),
            tf("1D"),
        ];
        let aapl = instrument("America/New_York", "0930-1600:23456");
        let crypto = instrument("UTC", "24x7");
        let now = 1_764_597_600_000;
        assert_eq!(
            source_timeframe(tf("60"), &natives, &aapl, now),
            Some(tf("30"))
        );
        assert_eq!(
            source_timeframe(tf("120"), &natives, &aapl, now),
            Some(tf("30"))
        );
        assert_eq!(
            source_timeframe(tf("60"), &natives, &crypto, now),
            Some(tf("60"))
        );
        assert_eq!(
            source_timeframe(tf("120"), &natives, &crypto, now),
            Some(tf("60"))
        );
        assert_eq!(
            source_timeframe(tf("3"), &natives, &crypto, now),
            Some(tf("1"))
        );
        assert_eq!(
            source_timeframe(tf("1W"), &natives, &aapl, now),
            Some(tf("1D"))
        );
        assert_eq!(
            source_timeframe(tf("2D"), &natives, &crypto, now),
            Some(tf("1D"))
        );
        assert_eq!(source_timeframe(tf("30S"), &natives, &crypto, now), None);
        // India is UTC+05:30: hourly UTC-clock bars do not line up.
        let nse = instrument("Asia/Kolkata", "0915-1530:23456");
        assert_eq!(
            source_timeframe(tf("60"), &natives, &nse, now),
            Some(tf("15"))
        );
    }

    #[tokio::test]
    async fn history_with_trims_to_window() {
        let crypto = instrument("UTC", "24x7");
        let req = HistoryRequest {
            ticker: "X".into(),
            timeframe: tf("3"),
            from: 4 * MIN,
            to: 9 * MIN,
        };
        let out = history_with(&req, &[tf("1")], &crypto, |source, from, to| async move {
            assert_eq!(source, tf("1"));
            // Starts at the bucket containing `from`.
            assert_eq!((from, to), (3 * MIN, 9 * MIN));
            Ok((3..10)
                .rev()
                .map(|i| bar(i * MIN, 1.0, 1.0, 1.0, 1.0, 1.0))
                .collect())
        })
        .await
        .unwrap();
        let times: Vec<i64> = out.iter().map(|b| b.time).collect();
        assert_eq!(times, vec![3 * MIN, 6 * MIN]);
        assert_eq!(out[0].volume, 3.0);
    }
}
