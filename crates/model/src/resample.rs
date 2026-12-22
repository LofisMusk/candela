//! Builds bars of any timeframe from smaller bars or trades, using [`BarAligner`] for
//! bucket boundaries. Shared by the server's market gateway and the clients, which
//! preview a timeframe from bars they already have.

use crate::{Bar, BarAligner, Instrument, Tick, Timeframe, TimestampMs};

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

/// Builds `target` bars from bars of a smaller timeframe `base` that a client already
/// holds, so it can show them before the server answers. The first bar is dropped: the
/// source usually starts in the middle of it. `None` if `target` cannot be built from
/// `base`.
pub fn preview_timeframe(
    bars: &[Bar],
    instrument: &Instrument,
    base: Timeframe,
    target: Timeframe,
) -> Option<Vec<Bar>> {
    if base == target || !target.can_resample_from(base) {
        return None;
    }
    let mut out = if base.is_intraday() {
        resample_session(bars, instrument, target)
    } else {
        resample(bars, &BarAligner::for_instrument(target, instrument))
    };
    if !out.is_empty() {
        out.remove(0);
    }
    Some(out)
}
