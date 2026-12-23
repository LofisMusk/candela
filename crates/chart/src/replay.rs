//! Bar replay: the chart as it was at an earlier time.
//!
//! The replay has a clock, and a bar exists once it has **closed** by that clock. The
//! chart's own bars are split: `source` keeps the known ones, the rest waits in
//! [`Replay`]. So everything that is calculated from the chart's bars (indicators, last
//! price, volume, scales, every chart type) cannot see later ones; there is nothing to
//! filter in each of them. Series that come from elsewhere are cut by the same clock:
//! requested data ([`crate::requests`]) and compared symbols ([`crate::compare`]).
//!
//! * A step closes the next bar: indicators run it as a closed live bar.
//! * A bar of a longer timeframe that is still open at the replay time is not known. For
//!   `request.*` of the chart's own symbol it is built from the chart's bars so far, as it
//!   would have looked; for other symbols the last closed one stays.
//! * Scripts read the replay time as `timenow`.
//! * Live updates go to the waiting bars. The latest one is still forming, so the replay
//!   ends before it.
//! * The clock belongs to the chart, not to a series: it stays when the host sets the bars
//!   of another symbol or timeframe.

use candela_model::{Bar, Timeframe, TimestampMs};
use candela_pine::{SymInfo, bar_close_time, request_key};

use crate::chart::Chart;
use crate::indicator::BarsChange;
use crate::layout::Rect;
use crate::requests::{Cut, RequestUpdate};
use crate::scene::{Layer, Painter};

/// Newer bars are wanted when fewer than this many wait.
const AHEAD_BARS: usize = 200;

/// State of a replay.
#[derive(Debug, Clone)]
pub struct Replay {
    /// The replay time.
    time: TimestampMs,
    /// Loaded bars that are not known yet, oldest first.
    future: Vec<Bar>,
    /// The last of them (or, without any, the last known bar) had its final update.
    last_closed: bool,
    /// Symbol and timeframe of the bars.
    series: (String, String),
}

impl Replay {
    /// Another series is set: the waiting bars belong to the old one.
    pub(crate) fn new_series(&mut self) {
        self.future.clear();
        self.last_closed = false;
    }
}

/// What a host shows about a replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplayState {
    /// The replay time (UTC ms): every closed bar up to it is on the chart.
    pub time: TimestampMs,
    /// Another bar can be shown now.
    pub can_step: bool,
    /// The next bars are not loaded yet: the chart asks for them
    /// ([`Chart::take_newer_request`]).
    pub waiting: bool,
}

/// How many of `bars` had closed by `time`. Without the session and time zone of the symbol
/// (`None`) only bars that are closed wherever it trades count: the full length has passed,
/// for a day or longer the next bar has opened.
pub(crate) fn known_bars(
    bars: &[Bar],
    timeframe: &str,
    info: Option<&SymInfo>,
    time: TimestampMs,
) -> usize {
    if let Some(info) = info {
        return bars.partition_point(|b| {
            b.time < time && bar_close_time(b.time, timeframe, info).is_some_and(|c| c <= time)
        });
    }
    let length = timeframe
        .parse()
        .ok()
        .and_then(|t: Timeframe| t.intraday_ms());
    match length {
        Some(ms) => bars.partition_point(|b| b.time + ms <= time),
        None => bars.partition_point(|b| b.time <= time).saturating_sub(1),
    }
}

/// The bars that had closed by `time`, for data that does not go through a chart (the
/// strategy tester's requested series). `info` is the symbol's own session and time zone,
/// `None` if they are not known.
pub fn bars_known_at<'a>(
    bars: &'a [Bar],
    timeframe: &str,
    info: Option<&SymInfo>,
    time: TimestampMs,
) -> &'a [Bar] {
    &bars[..known_bars(bars, timeframe, info, time)]
}

/// The bar opening at `open` built from the chart's bars so far. `None` if they do not
/// reach back to it.
pub(crate) fn forming_from(bars: &[Bar], open: TimestampMs) -> Option<Bar> {
    if bars.first()?.time > open {
        return None;
    }
    let part = &bars[bars.partition_point(|b| b.time < open)..];
    let mut out = Bar {
        time: open,
        ..*part.first()?
    };
    for b in &part[1..] {
        out.high = out.high.max(b.high);
        out.low = out.low.min(b.low);
        out.close = b.close;
        out.volume += b.volume;
    }
    Some(out)
}

impl Chart {
    fn series_key(&self) -> (String, String) {
        let info = &self.script_host.syminfo;
        (
            format!("{}:{}", info.prefix, info.ticker),
            self.script_host.timeframe.clone(),
        )
    }

    /// Starts a replay at `time` (UTC ms) or moves the running one there, back or forward.
    /// Set the symbol and timeframe first ([`Chart::set_script_context`]): they decide when
    /// a bar closes. The view goes to the latest known bar.
    pub fn start_replay(&mut self, time: TimestampMs) {
        let (loaded, last_closed) = self.take_loaded();
        self.replay = Some(Replay {
            time,
            future: Vec::new(),
            last_closed,
            series: self.series_key(),
        });
        self.picking_replay = false;
        self.show_loaded(loaded, false);
    }

    /// Ends the replay: every loaded bar is back, with the live updates that came
    /// meanwhile. In a window of history the host is asked for the latest bars
    /// ([`Chart::take_latest_request`]).
    pub fn stop_replay(&mut self) {
        let (loaded, last_closed) = self.take_loaded();
        if self.replay.take().is_none() {
            return;
        }
        self.show_loaded(loaded, last_closed);
        self.want_latest();
    }

    /// The running replay, if any.
    pub fn replay(&self) -> Option<ReplayState> {
        let r = self.replay.as_ref()?;
        let can_step = self.next_replay_bar().is_some();
        Some(ReplayState {
            time: r.time,
            can_step,
            waiting: !can_step && self.newer_available(),
        })
    }

    pub(crate) fn replay_time(&self) -> Option<TimestampMs> {
        self.replay.as_ref().map(|r| r.time)
    }

    /// The time at which to start a replay so that the bar at `x` (logical px) is its last
    /// one. `None` without bars.
    pub fn replay_time_at(&self, x: f64) -> Option<TimestampMs> {
        let last = self.bars.len().checked_sub(1)?;
        let i = usize::try_from(self.time.x_to_bar(x))
            .unwrap_or(0)
            .min(last);
        let t = self.bars[i].time;
        // The bar of a type without time began in one of the symbol's bars.
        let j = self.source.partition_point(|b| b.time <= t).max(1) - 1;
        self.close_of(self.source.get(j)?)
    }

    fn close_of(&self, bar: &Bar) -> Option<TimestampMs> {
        bar_close_time(
            bar.time,
            &self.script_host.timeframe,
            &self.script_host.syminfo,
        )
    }

    /// The bar the next step shows and when it closes.
    fn next_replay_bar(&self) -> Option<(Bar, TimestampMs)> {
        let r = self.replay.as_ref()?;
        if r.series != self.series_key() {
            return None;
        }
        // The latest bar is still forming.
        if r.future.len() < 2 && !self.newer_available() && !r.last_closed {
            return None;
        }
        let bar = *r.future.first()?;
        Some((bar, self.close_of(&bar)?))
    }

    /// Shows the next bar. Returns `false` at the end of the loaded or closed bars.
    pub fn step_replay(&mut self) -> bool {
        let Some((bar, close)) = self.next_replay_bar() else {
            return false;
        };
        if let Some(r) = &mut self.replay {
            r.future.remove(0);
            r.time = r.time.max(close);
        }
        self.source.push(bar);
        self.last_closed = true;
        self.script_chart.now = self.replay_time();
        // The other series first, as with live data.
        for u in self.cut_requests() {
            self.feed_request(&u);
        }
        if self.source.len() == 1 {
            self.rebuild();
            self.time.set_bar_count(self.bars.len());
            self.time.scroll_to_latest();
            self.sync_indicators(BarsChange::All);
        } else {
            self.source_updated(true);
        }
        self.relayout();
        true
    }

    /// Follows the replay of another chart to a later `time`: shows every bar that had
    /// closed by then, one after the other as steps do, and sets the clock to it. The view
    /// moves only like it does with steps. Without a replay, or for an earlier time, it is
    /// [`Chart::start_replay`].
    pub fn follow_replay(&mut self, time: TimestampMs) {
        if self.replay_time().is_none_or(|now| time < now) {
            return self.start_replay(time);
        }
        while self
            .next_replay_bar()
            .is_some_and(|(_, close)| close <= time)
        {
            self.step_replay();
        }
        if let Some(r) = &mut self.replay {
            r.time = time;
        }
        self.script_chart.now = Some(time);
        for u in self.cut_requests() {
            self.feed_request(&u);
        }
        // A bar whose final update never came has closed by the clock all the same.
        if self.resplit() {
            self.reset_displayed();
        }
        self.relayout();
    }

    /// Takes every loaded bar, and whether the last one had its final update.
    fn take_loaded(&mut self) -> (Vec<Bar>, bool) {
        let mut all = std::mem::take(&mut self.source);
        match &mut self.replay {
            Some(r) => {
                all.append(&mut r.future);
                (all, r.last_closed)
            }
            None => (all, self.last_closed),
        }
    }

    /// Shows the loaded bars again after the replay time changed.
    fn show_loaded(&mut self, loaded: Vec<Bar>, last_closed: bool) {
        self.source = loaded;
        self.last_closed = last_closed;
        self.split_source();
        self.reset_displayed();
        self.followed = None;
        self.time.scroll_to_latest();
        self.auto_scale_all();
        self.relayout();
    }

    /// Moves the bars of `source` that are not known at the replay time to the waiting
    /// ones, in front of those that already wait. Call it with the bars of the current
    /// script context.
    pub(crate) fn split_source(&mut self) {
        self.script_chart.now = self.replay_time();
        let series = self.series_key();
        let Some(r) = &mut self.replay else {
            return;
        };
        let known = known_bars(
            &self.source,
            &self.script_host.timeframe,
            Some(&self.script_host.syminfo),
            r.time,
        );
        let mut later = self.source.split_off(known);
        later.append(&mut r.future);
        r.future = later;
        r.series = series;
        self.last_closed = !self.source.is_empty();
    }

    /// Splits again after the host changed symbol facts. The bars of another symbol or
    /// timeframe stay as they are until its own are set.
    pub(crate) fn resplit(&mut self) -> bool {
        let known = self.source.len();
        let key = self.series_key();
        match &mut self.replay {
            Some(r) if r.series == key => {
                self.source.append(&mut r.future);
            }
            _ => return false,
        }
        self.split_source();
        self.source.len() != known
    }

    /// Bars paged in after the last loaded one.
    pub(crate) fn append_waiting(&mut self, mut bars: Vec<Bar>) {
        if let Some(r) = &mut self.replay {
            r.future.append(&mut bars);
            r.last_closed = false;
        }
        // The replay time can be ahead of the bars that were loaded.
        if self.resplit() {
            self.reset_displayed();
        }
    }

    /// A live update of the chart's symbol during a replay.
    pub(crate) fn update_waiting(&mut self, bar: Bar, closed: bool) -> bool {
        let known = self.source.last().map(|b| b.time);
        let Some(r) = &mut self.replay else {
            return false;
        };
        match r.future.last_mut() {
            Some(last) if last.time == bar.time => {
                if r.last_closed {
                    return false;
                }
                *last = bar;
            }
            Some(last) if last.time > bar.time => return false,
            None if known.is_some_and(|t| t >= bar.time) => return false,
            _ => r.future.push(bar),
        }
        r.last_closed = closed;
        true
    }

    /// Whether newer bars should be loaded for the replay, and the last loaded time.
    pub(crate) fn replay_wants_newer(&self) -> Option<Option<TimestampMs>> {
        let r = self.replay.as_ref()?;
        let last = r.future.last().or(self.source.last()).map(|b| b.time);
        Some(last.filter(|_| r.future.len() < AHEAD_BARS))
    }

    /// Time of the last loaded bar, known or not.
    pub(crate) fn last_loaded(&self) -> Option<TimestampMs> {
        let waiting = self.replay.as_ref().and_then(|r| r.future.last());
        waiting.or(self.source.last()).map(|b| b.time)
    }

    /// Cuts the requested series at the replay time and returns what became known.
    pub(crate) fn cut_requests(&mut self) -> Vec<RequestUpdate> {
        let info = &self.script_host.syminfo;
        let cut = self.replay.as_ref().and_then(|r| {
            let symbol = format!("{}:{}", info.prefix, info.ticker);
            let (symbol, timeframe) = request_key(&symbol, &self.script_host.timeframe)?;
            Some(Cut {
                time: r.time,
                symbol,
                timeframe,
                info,
                bars: &self.source,
            })
        });
        self.requests.set_cut(cut.as_ref())
    }

    /// Shows where a replay would start: the bars right of the crosshair are dimmed. The
    /// host asks for the bar when the user clicks ([`Chart::replay_time_at`]).
    pub fn set_picking_replay(&mut self, picking: bool) {
        self.picking_replay = picking;
        self.dirty = true;
    }

    /// Whether the user is picking the start of a replay.
    pub fn picking_replay(&self) -> bool {
        self.picking_replay
    }

    pub(crate) fn draw_replay_pick(&self, p: &Painter, layer: &mut Layer) {
        let (true, Some(ch)) = (self.picking_replay, &self.crosshair) else {
            return;
        };
        let last = self.bars.len() as i64 - 1;
        if last < 0 {
            return;
        }
        let i = ch.bar_index.clamp(0, last);
        let x = self.time.index_to_x(i as f64 + 0.5);
        let (w, h) = (self.layout.pane.w, self.layout.time_axis.y);
        let clip = p.clip(&Rect::new(0.0, 0.0, w, h));
        let veil = self.theme.bg_chart.with_alpha(0.65);
        p.rect(layer, &clip, Rect::new(x, 0.0, (w - x).max(0.0), h), veil);
        p.vline(layer, &clip, x, 0.0, h, self.theme.accent, 0.0);
    }
}

/// Whether `a` is longer than `b`.
pub(crate) fn is_higher(a: &str, b: &str) -> bool {
    match (a.parse::<Timeframe>(), b.parse::<Timeframe>()) {
        (Ok(a), Ok(b)) => a.nominal_ms() > b.nominal_ms(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::tests::{HOUR, T0};
    use crate::chart_type::{BoxSize, ChartType};
    use crate::compare::{CompareScale, CompareStyle};
    use crate::theme::Color;
    use std::collections::BTreeMap;

    const DAY: i64 = 24 * HOUR;
    /// Prices from here on must never be seen before their time.
    const HOURS: i64 = 24 * 10;

    /// The price is the hour, so every value says when it is from.
    fn bar(open: i64, length: i64) -> Bar {
        let hour = |t: i64| ((t - T0) / HOUR) as f64;
        Bar {
            time: open,
            open: hour(open),
            high: hour(open + length),
            low: hour(open),
            close: hour(open + length),
            volume: hour(open + length),
        }
    }

    fn series(from: i64, to: i64, length: i64) -> Vec<Bar> {
        (0..(to - from) / length)
            .map(|i| bar(from + i * length, length))
            .collect()
    }

    fn info(ticker: &str) -> SymInfo {
        SymInfo {
            ticker: ticker.into(),
            prefix: "X".into(),
            timezone: "UTC".into(),
            ..SymInfo::default()
        }
    }

    fn hourly() -> Chart {
        let mut c = Chart::new(800.0, 600.0, 1.0);
        c.set_script_context(info("TEST"), "60");
        c.set_bars(series(T0, T0 + HOURS * HOUR, HOUR));
        c
    }

    fn at(hour: i64) -> TimestampMs {
        T0 + hour * HOUR
    }

    /// Every number the chart shows or hands out is from `hour` or before.
    fn assert_nothing_after(c: &Chart, hour: f64) {
        let ok = |v: f64, what: &str| assert!(v.is_nan() || v <= hour, "{what}: {v} > {hour}");
        for b in c.bars().iter().chain(c.source_bars()) {
            ok(b.high, "bar");
            ok(b.volume, "volume");
        }
        ok(c.last_price().unwrap().price, "last price");
        ok(c.visible_volume_max(), "volume scale");
        ok(c.status_bar().unwrap().close, "status line");
        for ind in c.indicators() {
            assert_eq!(ind.error(), None);
            assert_eq!(ind.len(), c.bars().len());
            for d in ind.data() {
                for v in d.values.iter().flatten() {
                    ok(*v, "indicator");
                }
            }
        }
        for x in c.compared() {
            for i in 0..c.bars().len() {
                ok(c.compared_value(x.id(), i), "compared");
            }
        }
    }

    /// The first indicator's values; `None` = `na`, so that they can be compared.
    fn values(c: &Chart) -> Vec<Vec<Option<f64>>> {
        let plain = |v: &f64| (!v.is_nan()).then_some(*v);
        let data = c.indicators()[0].data().iter();
        data.flat_map(|d| d.values.iter().map(|v| v.iter().map(plain).collect()))
            .collect()
    }

    #[test]
    fn only_closed_bars_are_known() {
        let mut c = hourly();
        c.start_replay(at(100) + HOUR / 2);
        assert_eq!(c.bars().len(), 100);
        assert_eq!(c.last_price().unwrap().price, 100.0);
        assert_nothing_after(&c, 100.0);
        assert!(c.step_replay());
        assert_eq!(c.replay().unwrap().time, at(101));
        assert_eq!(c.bars().len(), 101);
        // Back and forward.
        c.start_replay(at(50));
        assert_nothing_after(&c, 50.0);
        assert_eq!(c.bars().len(), 50);
        c.start_replay(at(70));
        assert_eq!(c.bars().len(), 70);
        c.stop_replay();
        assert_eq!(c.bars().len(), HOURS as usize);
        assert_eq!(c.replay(), None);
        assert!(!c.step_replay());
    }

    #[test]
    fn it_ends_before_the_forming_bar_and_live_bars_wait() {
        let mut c = hourly();
        c.start_replay(at(HOURS - 2));
        let live = |h: i64| bar(at(h), HOUR);
        // Live: the last bar moves, closes, and a new one opens.
        let mut moved = live(HOURS - 1);
        moved.close = 999.0;
        assert!(c.update_bar(moved, false));
        assert_eq!(c.bars().len(), HOURS as usize - 2);
        assert_nothing_after(&c, (HOURS - 2) as f64);
        assert!(c.step_replay(), "the closed bar before it");
        assert!(!c.replay().unwrap().can_step);
        assert!(!c.step_replay(), "still forming");
        assert!(c.update_bar(live(HOURS - 1), true));
        assert!(!c.update_bar(moved, false), "already closed");
        assert!(c.step_replay(), "closed now");
        assert!(c.update_bar(live(HOURS), false));
        assert!(!c.step_replay());
        c.stop_replay();
        assert_eq!(c.bars().len(), HOURS as usize + 1);
        assert_eq!(c.last_price().unwrap().price, (HOURS + 1) as f64);
        // Live again.
        assert!(c.update_bar(live(HOURS), true));
    }

    #[test]
    fn stepping_and_jumping_calculate_the_same() {
        let src = "//@version=6\nindicator(\"I\")\nvar n = 0\nn := n + 1\nplot(ta.ema(close, 5))\nplot(n)\nplot(ta.cum(volume))\n";
        for t in [
            ChartType::Candles,
            ChartType::HeikinAshi,
            ChartType::Renko {
                size: BoxSize::Fixed { value: 3.0 },
                wicks: true,
            },
        ] {
            let mut a = hourly();
            a.set_chart_type(t);
            a.add_indicator(src, BTreeMap::new()).unwrap();
            let mut b = hourly();
            b.set_chart_type(t);
            b.add_indicator(src, BTreeMap::new()).unwrap();
            a.start_replay(at(60));
            for _ in 0..40 {
                assert!(a.step_replay());
            }
            b.start_replay(at(100));
            assert_eq!(a.bars(), b.bars());
            assert_eq!(values(&a), values(&b));
            // The same as a chart that never had later bars.
            let mut then = hourly();
            then.set_chart_type(t);
            then.add_indicator(src, BTreeMap::new()).unwrap();
            then.set_bars(series(T0, at(100), HOUR));
            then.update_bar(bar(at(99), HOUR), true);
            assert_eq!(a.bars(), then.bars());
            assert_eq!(values(&a), values(&then));
            assert_eq!(a.last_price(), then.last_price());
            a.stop_replay();
            let mut plain = hourly();
            plain.set_chart_type(t);
            plain.add_indicator(src, BTreeMap::new()).unwrap();
            assert_eq!(a.bars(), plain.bars());
            assert_eq!(values(&a), values(&plain));
        }
    }

    #[test]
    fn following_shows_what_steps_show_and_nothing_later() {
        let src = "//@version=6\nindicator(\"F\")\n\
            plot(ta.ema(close, 5))\n\
            plot(request.security(\"X:TEST\", \"D\", close))\n\
            plot(request.security(\"X:OTHER\", \"D\", close))\n\
            plot(request.security(\"X:OTHER\", \"60\", close))\n";
        let set_up = || {
            let mut c = hourly();
            c.add_indicator(src, BTreeMap::new()).unwrap();
            let end = T0 + HOURS * HOUR;
            assert!(c.set_request_bars("X:TEST", "D", series(T0, end, DAY), true));
            assert!(c.set_request_bars("X:OTHER", "D", series(T0, end, DAY), true));
            assert!(c.set_request_bars("X:OTHER", "60", series(T0, end, HOUR), true));
            c
        };
        let mut c = set_up();
        c.start_replay(at(100));
        // The other chart steps by 15 minutes, then by three hours.
        let quarters = (1..=9).map(|q| at(100) + q * HOUR / 4);
        for time in quarters.chain([at(105), at(121), at(124)]) {
            c.follow_replay(time);
            let hour = (time - T0) as f64 / HOUR as f64;
            assert_eq!(
                c.replay().unwrap().time,
                time,
                "the clock is the other chart's"
            );
            assert_eq!(c.bars().len(), hour.floor() as usize);
            assert_nothing_after(&c, hour);
            // Stepping there one bar at a time.
            let mut stepped = set_up();
            stepped.start_replay(at(100));
            while stepped.bars().len() < c.bars().len() {
                assert!(stepped.step_replay());
            }
            assert_eq!(values(&c), values(&stepped), "at {hour}");
        }
        // Back.
        c.follow_replay(at(50));
        assert_eq!(c.bars().len(), 50);
        assert_nothing_after(&c, 50.0);
        // From the present.
        c.stop_replay();
        c.follow_replay(at(70));
        assert_eq!(c.bars().len(), 70);
    }

    #[test]
    fn following_ahead_of_the_loaded_bars_catches_up() {
        let mut c = hourly();
        c.set_bars(series(T0, at(60), HOUR));
        c.set_newer_available(true);
        c.start_replay(at(50));
        c.follow_replay(at(80));
        assert_eq!(c.bars().len(), 60);
        assert!(c.replay().unwrap().waiting);
        c.append_bars(series(at(60), at(120), HOUR), false);
        assert_eq!(c.bars().len(), 80, "what had closed by the clock, not more");
        assert_nothing_after(&c, 80.0);
    }

    /// Requested series: the same symbol, another one, look-ahead and intrabars.
    #[test]
    fn requested_data_does_not_show_the_future() {
        let src = "//@version=6\nindicator(\"R\")\n\
            plot(request.security(\"X:TEST\", \"D\", close))\n\
            plot(request.security(\"X:TEST\", \"D\", high, lookahead = barmerge.lookahead_on))\n\
            plot(request.security(\"X:OTHER\", \"D\", close))\n\
            plot(request.security(\"X:OTHER\", \"D\", close, lookahead = barmerge.lookahead_on))\n\
            plot(request.security(\"X:OTHER\", \"60\", close))\n\
            plot(array.max(request.security_lower_tf(\"X:TEST\", \"30\", close)))\n\
            plot((timenow - 1765152000000) / 3600000)\n";
        let mut c = hourly();
        c.add_indicator(src, BTreeMap::new()).unwrap();
        c.start_replay(at(100));
        let end = T0 + HOURS * HOUR;
        assert!(c.set_request_bars("X:TEST", "D", series(T0, end, DAY), true));
        assert!(c.set_request_bars("X:OTHER", "D", series(T0, end, DAY), true));
        assert!(c.set_request_bars("X:OTHER", "60", series(T0, end, HOUR), true));
        assert!(c.set_request_bars("X:TEST", "30", series(T0, end, HOUR / 2), true));
        assert!(c.pending_requests().is_empty());
        let last = |c: &Chart, k: usize| {
            let d = &c.indicators()[0].data()[k];
            d.value(0, c.bars().len() - 1)
        };
        assert_nothing_after(&c, 100.0);
        // Day 4 (hours 96 to 120) is open: the chart's own symbol shows it so far, the
        // other one its last closed day.
        assert_eq!(last(&c, 0), 100.0);
        assert_eq!(last(&c, 2), 96.0);
        for hour in 101..=130 {
            // Live updates of the present come in meanwhile.
            let now = bar(end - DAY, DAY);
            assert!(!c.update_request_bar("X:OTHER", "D", now, false));
            assert!(c.step_replay());
            assert_eq!(c.replay().unwrap().time, at(hour));
            assert_nothing_after(&c, hour as f64);
            assert_eq!(last(&c, 0), hour as f64);
            assert_eq!(last(&c, 2), (hour / 24 * 24) as f64);
            assert_eq!(last(&c, 4), hour as f64);
            assert_eq!(last(&c, 6), hour as f64);
        }
        c.stop_replay();
        assert_eq!(last(&c, 2), HOURS as f64);
    }

    /// A coin's day ends at another time than a stock's. Read with the stock's time zone, its
    /// bar of today would have closed yesterday.
    #[test]
    fn a_session_that_is_not_known_shows_nothing_early() {
        let src = "//@version=6\nindicator(\"R\")\n\
            plot(request.security(\"X:COIN\", \"D\", close))\n\
            plot(request.security(\"X:COIN\", \"60\", close))\n";
        let mut stock = info("S");
        stock.timezone = "America/New_York".into();
        stock.session = "0930-1600".into();
        let mut c = hourly();
        c.set_script_context(stock, "60");
        c.add_indicator(src, BTreeMap::new()).unwrap();
        let id = c.add_compared(
            CompareStyle {
                title: "C".into(),
                color: Color::hex(0xFF9800),
                scale: CompareScale::Price,
                visible: true,
                precision: None,
            },
            None,
        );
        c.start_replay(at(110));
        let end = T0 + HOURS * HOUR;
        assert!(c.set_request_bars("X:COIN", "D", series(T0, end, DAY), true));
        assert!(c.set_request_bars("X:COIN", "60", series(T0, end, HOUR), true));
        c.merge_compared_bars(id, series(T0, end, HOUR));
        for _ in 0..30 {
            let hour = (c.replay().unwrap().time - T0) / HOUR;
            assert_nothing_after(&c, hour as f64);
            assert!(c.step_replay());
        }
        let d = &c.indicators()[0].data()[0];
        assert!(
            d.value(0, c.bars().len() - 1) >= 96.0,
            "closed days are shown"
        );
        // Today's bar is kept apart from the closed ones; that it has opened means that
        // yesterday's has closed.
        c.start_replay(at(HOURS - 10));
        assert_nothing_after(&c, (HOURS - 10) as f64);
        let d = &c.indicators()[0].data()[0];
        assert_eq!(d.value(0, c.bars().len() - 1), (HOURS - 24) as f64);
        // The same for a daily chart's compared symbol.
        let days = series(T0, end, DAY);
        for (hour, n) in [(95, 3), (96, 4), (119, 4), (120, 5)] {
            assert_eq!(bars_known_at(&days, "1D", None, at(hour)).len(), n);
            assert_eq!(
                bars_known_at(&days, "1D", Some(&info("C")), at(hour)).len(),
                n
            );
        }
    }

    #[test]
    fn compared_symbols_are_cut_too() {
        let mut c = hourly();
        let style = CompareStyle {
            title: "O".into(),
            color: Color::hex(0xFF9800),
            scale: CompareScale::Pane,
            visible: true,
            precision: None,
        };
        let id = c.add_compared(style, Some(info("O")));
        c.start_replay(at(100));
        c.merge_compared_bars(id, series(T0, T0 + HOURS * HOUR, HOUR));
        c.update_compared_bar(id, bar(at(HOURS), HOUR));
        assert_nothing_after(&c, 100.0);
        assert_eq!(c.compared_value(id, 99), 100.0);
        assert_eq!(c.compared_axis_labels()[0].label, "100.00");
        assert!(c.step_replay());
        assert_eq!(c.compared_value(id, 100), 101.0);
        assert_nothing_after(&c, 101.0);
        // Bars that open at half past: the one that closes at 101:30 is not known.
        c.clear_compared_bars(id);
        c.merge_compared_bars(id, series(T0 + HOUR / 2, T0 + HOURS * HOUR, HOUR));
        assert_nothing_after(&c, 101.0);
    }

    #[test]
    fn the_clock_stays_when_symbol_and_timeframe_change() {
        let mut c = hourly();
        c.start_replay(at(100));
        // The context comes first: the hourly bars must not be read as daily ones, or the
        // other way round.
        c.set_script_context(info("TEST"), "1D");
        assert_nothing_after(&c, 100.0);
        assert!(!c.step_replay(), "bars of the old timeframe");
        c.set_bars(series(T0, T0 + HOURS * HOUR, DAY));
        assert_eq!(c.replay().unwrap().time, at(100));
        assert_eq!(c.bars().len(), 4, "the fifth day is open");
        assert_nothing_after(&c, 96.0);
        c.set_script_context(info("TEST"), "60");
        assert_eq!(c.bars().len(), 4, "today's bar must not appear");
        c.set_bars(series(T0, T0 + HOURS * HOUR, HOUR));
        assert_eq!(c.bars().len(), 100);
        c.set_script_context(info("TEST"), "1D");
        c.set_bars(series(T0, T0 + HOURS * HOUR, DAY));
        assert!(c.step_replay());
        assert_eq!(c.replay().unwrap().time, at(120));
        // Another symbol, whose session is known only later: its day ends at 21:00Z.
        let mut stock = info("S");
        c.set_script_context(stock.clone(), "1D");
        c.start_replay(at(117));
        c.set_bars(series(T0 + 5 * HOUR, T0 + HOURS * HOUR + 5 * HOUR, DAY));
        assert_eq!(c.bars().len(), 4);
        stock.timezone = "America/New_York".into();
        stock.session = "0930-1600".into();
        c.set_script_context(stock, "1D");
        assert_eq!(c.bars().len(), 5);
    }

    #[test]
    fn windows_of_history_load_more_bars() {
        let mut c = hourly();
        c.set_bars(series(T0, at(150), HOUR));
        c.set_newer_available(true);
        c.start_replay(at(100));
        assert!(c.last_price().is_some(), "the replay has a present");
        assert_eq!(c.take_newer_request(), Some(at(149)));
        assert_eq!(c.take_newer_request(), None, "once");
        // The replay time is ahead of the loaded bars.
        c.start_replay(at(155));
        assert_eq!(c.bars().len(), 150);
        let r = c.replay().unwrap();
        assert!(!r.can_step && r.waiting);
        assert_eq!(c.append_bars(series(at(150), at(160), HOUR), false), 10);
        assert_eq!(c.bars().len(), 155);
        assert_nothing_after(&c, 155.0);
        assert!(c.replay().unwrap().can_step);
        c.reset_view();
        assert!(!c.take_latest_request());
        // Older pages still come in.
        assert_eq!(c.prepend_bars(series(at(-5), at(0), HOUR)), 5);
        assert_eq!(c.bars().len(), 160);
        c.stop_replay();
        assert!(c.take_latest_request(), "the present has to be loaded");
    }

    #[test]
    fn picking_the_start() {
        let mut c = hourly();
        c.set_picking_replay(true);
        let x = c.time_scale().index_to_x(200.0);
        c.set_crosshair(x, 100.0);
        assert!(c.scene().layers[crate::scene::LAYER_CROSSHAIR].rects.len() > 2);
        let t = c.replay_time_at(x).unwrap();
        c.start_replay(t);
        assert_eq!(c.bars().len(), 201, "the clicked bar is the last one");
        assert!(!c.picking_replay());
        assert_eq!(c.replay_time_at(5_000.0), Some(at(201)));
    }
}
