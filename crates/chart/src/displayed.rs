//! From the symbol's bars to the bars on the chart.
//!
//! [`Chart`] keeps two series: `source`, the symbol's bars as the host set them, and
//! `bars`, the ones on the chart. Drawing, the crosshair, the status line, volume and
//! indicators use `bars`; paging, live updates, the last price and everything that is a
//! real market price use `source`. The two are equal except for:
//!
//! * **Heikin Ashi:** one displayed bar per source bar, same times.
//! * **Types without time** (Renko, line break, Kagi, point & figure): the bars finished
//!   by the *closed* source bars, then always exactly one *unfinished* bar
//!   ([`Builder::unfinished`]). Its slot is always there, so ticks never add or remove
//!   bars; indicators run on it unconfirmed, like on any forming bar. When a source bar
//!   closes, the unfinished bar becomes the first of the bars it made (if any) and a new
//!   one follows.
//!
//! A displayed bar has, like any bar, the time at which it began: that of the source bar
//! that finished the one before it (plus 0, 1, 2, … ms when that made several). So times
//! ascend, and the time of the unfinished bar does not change while it forms. Everything
//! addressed by time (go to date, drawings, markers, requested data) maps to the bar that
//! was forming at that time; drawings are interpolated between bars. The unfinished bar
//! lasts until the latest source bar, after that times go on in steps of the symbol's
//! timeframe. `ticker.*` contexts stamp a bar with the time it was finished instead,
//! because a request may only see finished ones.
//!
//! **Older history** changes how the first bars of a type without time come out: the
//! first price sets the grid and the first line, and an ATR needs history to settle. The
//! user should not see bricks move, so older bars are built on their own and joined to
//! the ones that are there ([`Chart::source_prepended`]):
//!
//! * Where both make the same bar, everything after it is the same too. Only the bars
//!   before that point, the oldest few, are replaced. Fixed sizes, line break and Kagi
//!   lines meet like this after a few bars.
//! * Renko and point & figure boxes sized by the ATR have no fixed grid, so they do not
//!   meet. The bars on the chart are kept, and the older ones end where they begin; the
//!   two can be up to a box apart there. Loading the chart again, a new setting or a new
//!   tick size builds everything from the first bar.
//!
//! If the bars never meet, the chart is built again from the new first bar and the bar at
//! the right edge is found by its time.

use candela_model::{Bar, TimestampMs};
use candela_ta::charttypes::{Builder, Built, Size, heikin_ashi};

use crate::chart::Chart;
use crate::chart_type::{ChartType, Transform};
use crate::indicator::BarsChange;
use crate::time_scale::{index_to_time, time_to_index};

/// More bars than this on the chart means that the box size is far too small.
const MAX_BUILT_BARS: usize = 50_000;
/// Pages of older history the chart asks for in a row to fill the view while the user
/// does not move it. A page can make very few bricks.
const MAX_AUTO_PAGES: usize = 10;

/// State of the types without time.
#[derive(Debug, Default)]
pub(crate) struct Displayed {
    builder: Option<Builder>,
    /// Number of source bars the builder has seen.
    fed: usize,
    /// Number of source bars it needed before it had a price to start from.
    start: usize,
    /// When the bar after the finished ones began.
    began: TimestampMs,
    /// Box size per bar (point & figure).
    pub(crate) box_sizes: Vec<f64>,
    /// Why there are no bars.
    pub(crate) error: Option<String>,
    /// View (spacing, right offset) at the last history request, and how many requests
    /// were made with it.
    paged: Option<((f64, f64), usize)>,
}

/// Older bars to join to the ones on the chart.
struct Older {
    made: Vec<Bar>,
    sizes: Vec<f64>,
    /// Number of `made`.
    count: usize,
    /// How many of the first bars on the chart they replace.
    replaces: usize,
    /// [`Displayed::start`] from now on.
    start: usize,
    /// When the bar after them began.
    began: TimestampMs,
}

/// The place of the view, to find it again after the displayed bars changed.
enum Anchor {
    /// The latest bar is on screen: keep the distance to it.
    Latest,
    /// Index at the right edge = the last bar at or before the time + the distance.
    Bar(TimestampMs, f64),
}

/// Turns the times at which bars were finished into those at which they began; `began` is
/// that of the first one and then of the next one to come.
fn stamp(made: &mut [Bar], began: &mut TimestampMs) {
    for b in made {
        let finished = b.time.max(*began + 1);
        b.time = std::mem::replace(began, finished);
    }
}

/// The previous Heikin Ashi (open, close), if usable.
fn previous(bar: Option<&Bar>) -> Option<(f64, f64)> {
    bar.map(|b| (b.open, b.close))
        .filter(|(o, c)| o.is_finite() && c.is_finite())
}

impl Chart {
    /// The chart type.
    pub fn chart_type(&self) -> ChartType {
        self.chart_type
    }

    /// Changes the chart type, keeping the bar spacing and the time at the right edge.
    /// Indicators are recalculated when the bars on the chart change.
    pub fn set_chart_type(&mut self, chart_type: ChartType) {
        let chart_type = chart_type.sanitized();
        if chart_type == self.chart_type {
            return;
        }
        let same_bars = chart_type.transform() == self.chart_type.transform();
        let end = self.view_end();
        self.chart_type = chart_type;
        if !same_bars {
            self.rebuild();
            self.time.set_bar_count(self.bars.len());
            match end {
                Some(e) if !e.live => self.time.align_right(self.bar_at_time(e.time)),
                _ => {}
            }
            self.sync_indicators(BarsChange::All);
        }
        self.relayout();
    }

    /// Why the chart type cannot be shown (a box size far too small for the symbol).
    pub fn chart_type_error(&self) -> Option<&str> {
        self.displayed.error.as_deref()
    }

    /// The symbol's own bars, oldest first ([`Chart::bars`] are the ones on the chart).
    pub fn source_bars(&self) -> &[Bar] {
        &self.source
    }

    /// Calculates `bars` from all of `source`. The last source bar counts as forming
    /// unless its close was reported.
    pub(crate) fn rebuild(&mut self) {
        self.displayed = Displayed {
            paged: self.displayed.paged,
            ..Displayed::default()
        };
        match self.chart_type.transform() {
            Transform::Plain => self.bars.clone_from(&self.source),
            Transform::HeikinAshi => {
                self.bars.clear();
                for b in &self.source {
                    let ha = heikin_ashi(b, previous(self.bars.last()));
                    self.bars.push(ha);
                }
            }
            Transform::Built(kind) => {
                self.bars.clear();
                self.displayed.builder = Some(Builder::new(kind, self.script_host.syminfo.mintick));
                self.displayed.began = self.source.first().map_or(0, |b| b.time);
                let n = self.confirmed_source();
                while self.displayed.fed < n {
                    let made = self.feed();
                    if self.displayed.error.is_some() {
                        return;
                    }
                    self.displayed
                        .box_sizes
                        .extend(self.box_sizes_of(made.len()));
                    self.bars.extend(made);
                }
                if let Some(tail) = self.unfinished() {
                    self.displayed.box_sizes.extend(self.box_sizes_of(1));
                    self.bars.push(tail);
                }
            }
        }
    }

    /// Number of source bars that are closed.
    fn confirmed_source(&self) -> usize {
        if self.last_closed {
            self.source.len()
        } else {
            self.source.len().saturating_sub(1)
        }
    }

    /// Feeds the next source bar to the builder and returns the bars it finished.
    fn feed(&mut self) -> Vec<Bar> {
        let d = &mut self.displayed;
        let (Some(builder), Some(src)) = (d.builder.as_mut(), self.source.get(d.fed)) else {
            return Vec::new();
        };
        d.fed += 1;
        let made = builder.push(src).and_then(|made| {
            if self.bars.len() + made.len() > MAX_BUILT_BARS {
                Err(format!(
                    "more than {MAX_BUILT_BARS} boxes; use a larger box size"
                ))
            } else {
                Ok(made)
            }
        });
        match made {
            Ok(mut made) => {
                if builder.unfinished(None).is_none() {
                    d.start = d.fed;
                }
                stamp(&mut made, &mut d.began);
                made
            }
            Err(e) => {
                d.error = Some(e);
                d.box_sizes.clear();
                self.bars.clear();
                Vec::new()
            }
        }
    }

    /// `n` times the box size at the last source bar fed.
    fn box_sizes_of(&self, n: usize) -> std::iter::RepeatN<f64> {
        let size = self.displayed.builder.as_ref().and_then(Builder::size);
        std::iter::repeat_n(size.unwrap_or(f64::NAN), n)
    }

    /// The unfinished bar, with its time.
    fn unfinished(&self) -> Option<Bar> {
        let d = &self.displayed;
        let bar = d.builder.as_ref()?.unfinished(self.source.get(d.fed))?;
        Some(Bar {
            time: d.began,
            ..bar
        })
    }

    /// Follows a live update of the last source bar (`appended`: a new one).
    pub(crate) fn source_updated(&mut self, appended: bool) {
        let closed = self.last_closed;
        let change = if appended {
            BarsChange::Appended { closed }
        } else {
            BarsChange::Last { closed }
        };
        match self.chart_type.transform() {
            Transform::Plain | Transform::HeikinAshi => {
                let Some(&src) = self.source.last() else {
                    return;
                };
                if !appended {
                    self.bars.pop();
                }
                let bar = if self.chart_type == ChartType::HeikinAshi {
                    heikin_ashi(&src, previous(self.bars.last()))
                } else {
                    src
                };
                self.bars.push(bar);
                if appended {
                    self.time.bar_appended();
                }
                self.sync_indicators(change);
            }
            Transform::Built(_) => self.source_updated_built(),
        }
    }

    fn source_updated_built(&mut self) {
        if self.displayed.error.is_some() {
            return;
        }
        let had_bars = !self.bars.is_empty();
        // The unfinished bar gives its place to the first new one.
        let mut free = had_bars;
        if had_bars {
            self.bars.pop();
            self.displayed.box_sizes.pop();
        }
        while self.displayed.fed < self.confirmed_source() {
            let made = self.feed();
            if self.displayed.error.is_some() {
                self.time.set_bar_count(0);
                self.sync_indicators(BarsChange::All);
                return;
            }
            for bar in made {
                self.place(bar, std::mem::take(&mut free), true, had_bars);
            }
        }
        if let Some(tail) = self.unfinished() {
            self.place(tail, free, false, had_bars);
        }
        if !had_bars && !self.bars.is_empty() {
            self.time.set_bar_count(self.bars.len());
            self.time.scroll_to_latest();
            self.sync_indicators(BarsChange::All);
        }
    }

    /// Adds the bars made by source bars appended while the view shows history; the
    /// visible bars stay where they are.
    pub(crate) fn source_appended_behind(&mut self) {
        let before = self.bars.len();
        if self.chart_type.is_timeless() && before > 0 {
            self.bars.pop();
            self.displayed.box_sizes.pop();
            while self.displayed.fed < self.confirmed_source() && self.displayed.error.is_none() {
                let made = self.feed();
                for bar in made {
                    self.place(bar, false, true, false);
                }
            }
            if self.displayed.error.is_none()
                && let Some(tail) = self.unfinished()
            {
                self.place(tail, false, false, false);
            }
        } else {
            self.rebuild();
        }
        if self.bars.len() >= before {
            self.time.bars_appended_behind(self.bars.len() - before);
        } else {
            self.time.set_bar_count(self.bars.len());
        }
        self.sync_indicators(BarsChange::All);
    }

    /// Adds a bar at the end; `free`: it takes the place of the unfinished bar.
    fn place(&mut self, bar: Bar, free: bool, closed: bool, sync: bool) {
        self.displayed.box_sizes.extend(self.box_sizes_of(1));
        self.bars.push(bar);
        if !sync {
            return;
        }
        if free {
            self.sync_indicators(BarsChange::Last { closed });
        } else {
            self.time.bar_appended();
            self.sync_indicators(BarsChange::Appended { closed });
        }
    }

    /// Joins the bars made by the `n` source bars that were inserted in front (a type
    /// without time). See the module docs.
    pub(crate) fn source_prepended(&mut self, n: usize) {
        self.displayed.fed += n;
        self.displayed.start += n;
        if self.displayed.error.is_some() {
            return;
        }
        let Transform::Built(kind) = self.chart_type.transform() else {
            return;
        };
        let Some(older) = self.join_older(kind) else {
            self.rebuild_in_place();
            return;
        };
        self.displayed.start = older.start;
        self.bars.splice(..older.replaces, older.made);
        self.displayed
            .box_sizes
            .splice(..older.replaces, older.sizes);
        // The first kept bar begins where the older ones end.
        if let Some(b) = self.bars.get_mut(older.count) {
            b.time = older.began;
        }
        // The view is anchored to the latest bar.
        self.time.set_bar_count(self.bars.len());
        self.sync_indicators(BarsChange::All);
    }

    /// The bars to put in place of the first ones on the chart. `None`: build everything
    /// again.
    fn join_older(&self, kind: Built) -> Option<Older> {
        // Every finished bar is followed by one, at last by the unfinished bar, whose time
        // is when it was finished.
        let finished = self.bars.len().checked_sub(1).filter(|n| *n > 0)?;
        let no_grid = matches!(
            kind,
            Built::Renko {
                size: Size::Atr(_),
                ..
            } | Built::PointFigure {
                size: Size::Atr(_),
                ..
            }
        );
        // How many equal bars in a row mean that everything after them is equal.
        let need = match kind {
            Built::LineBreak { lines } => lines.max(1),
            _ => 1,
        };
        let mut builder = Builder::new(kind, self.script_host.syminfo.mintick);
        let mut out = Older {
            made: Vec::new(),
            sizes: Vec::new(),
            count: 0,
            replaces: 0,
            start: 0,
            began: self.source.first()?.time,
        };
        for (i, src) in self.source[..self.displayed.fed].iter().enumerate() {
            if no_grid && i >= self.displayed.start {
                return Some(out);
            }
            let mut made = builder.push(src).ok()?;
            if builder.unfinished(None).is_none() {
                out.start = i + 1;
            }
            let any = !made.is_empty();
            stamp(&mut made, &mut out.began);
            out.made.extend(made);
            out.count = out.made.len();
            out.sizes
                .resize(out.count, builder.size().unwrap_or(f64::NAN));
            if finished + out.count > MAX_BUILT_BARS {
                return None;
            }
            if !any || i < self.displayed.start || out.count < need {
                continue;
            }
            // The chart's bar finished at the same time, if it is the last one this source
            // bar finished there, too.
            let next = self.bars.partition_point(|b| b.time <= out.began);
            if next > need
                && next <= finished + 1
                && self.bars[next - 1].time == out.began
                && out.made[out.count - need..]
                    .iter()
                    .zip(&self.bars[next - 1 - need..next - 1])
                    .all(|(a, b)| (a.open, a.close) == (b.open, b.close))
                && self
                    .bars
                    .get(next)
                    .is_none_or(|b| self.source.get(i + 1).is_none_or(|s| b.time >= s.time))
            {
                out.replaces = next - 1;
                return Some(out);
            }
        }
        None
    }

    /// Builds all bars of a type without time again and puts the same bar back at the
    /// right edge.
    pub(crate) fn rebuild_in_place(&mut self) {
        let anchor = self.anchor();
        let view = self.view_key();
        self.rebuild();
        self.time.set_bar_count(self.bars.len());
        match anchor {
            Anchor::Latest => {}
            Anchor::Bar(t, distance) => {
                let last = self.bars.len() as f64 - 1.0;
                let edge = self.bar_at_time(t) + distance;
                self.time.set_right_offset(edge - last - 0.5);
            }
        }
        // The chart moved the view, not the user.
        let now = self.view_key();
        if let Some((key, _)) = &mut self.displayed.paged
            && *key == view
        {
            *key = now;
        }
        self.sync_indicators(BarsChange::All);
    }

    fn anchor(&self) -> Anchor {
        if self.time.follows_latest() || self.bars.is_empty() {
            return Anchor::Latest;
        }
        let edge = self.time.x_to_index(self.layout.pane.w);
        let i = (edge.floor().max(0.0) as usize).min(self.bars.len() - 1);
        Anchor::Bar(self.bars[i].time, edge - i as f64)
    }

    fn view_key(&self) -> (f64, f64) {
        (self.time.bar_spacing(), self.time.right_offset())
    }

    /// Whether another page of older history may be asked for: a type without time stops
    /// after [`MAX_AUTO_PAGES`] pages until the user moves the view.
    pub(crate) fn may_page(&mut self) -> bool {
        if !self.chart_type.is_timeless() {
            return true;
        }
        if self.displayed.error.is_some() {
            return false;
        }
        let key = self.view_key();
        let n = match self.displayed.paged {
            Some((k, n)) if k == key => n,
            _ => 0,
        };
        if n >= MAX_AUTO_PAGES {
            return false;
        }
        self.displayed.paged = Some((key, n + 1));
        true
    }

    /// Typical distance between the symbol's bars (the last interval), used to go on past
    /// the ends of the series.
    fn bar_interval(&self) -> Option<i64> {
        match self.source.as_slice() {
            [.., a, b] if b.time > a.time => Some(b.time - a.time),
            _ => None,
        }
    }

    /// Time of the displayed bar at `index`, extrapolated past both ends.
    pub(crate) fn time_at(&self, index: i64) -> Option<TimestampMs> {
        let last = self.bars.len() as i64 - 1;
        if index > last && last >= 0 {
            return Some(self.source.last()?.time + (index - last) * self.bar_interval()?);
        }
        index_to_time(&self.bars, self.bar_interval(), index)
    }

    /// Fractional index of time `t` among the displayed bars, interpolated between bars
    /// and extrapolated past both ends.
    pub(crate) fn index_at(&self, t: TimestampMs) -> Option<f64> {
        let (tail, latest) = (self.bars.last()?.time, self.source.last()?.time);
        let last = self.bars.len() as f64 - 1.0;
        if t > tail && t <= latest {
            // The unfinished bar is still forming then.
            return Some(last);
        }
        if t > tail {
            return Some(last + (t - latest.max(tail)) as f64 / self.bar_interval()? as f64);
        }
        time_to_index(&self.bars, self.bar_interval(), t)
    }

    /// Index of the bar a fill at `t` belongs to: the nearest one, or the one that was
    /// forming then for a type without time.
    pub(crate) fn marker_index(&self, t: TimestampMs) -> Option<f64> {
        let i = self.index_at(t)?;
        Some(if self.chart_type.is_timeless() {
            i.floor()
        } else {
            i.round()
        })
    }

    /// Time at a fractional index.
    pub(crate) fn time_at_fraction(&self, index: f64) -> Option<TimestampMs> {
        if !index.is_finite() {
            return None;
        }
        let f = index.floor();
        let frac = index - f;
        let t0 = self.time_at(f as i64)?;
        if frac < 1e-9 {
            return Some(t0);
        }
        let t1 = self.time_at(f as i64 + 1)?;
        Some(t0 + ((t1 - t0) as f64 * frac).round() as i64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::tests::{HOUR, T0};
    use crate::chart_type::BoxSize;
    use candela_pine::SymInfo;
    use std::collections::BTreeMap;

    fn bar(i: i64, close: f64) -> Bar {
        Bar {
            time: T0 + i * HOUR,
            open: close,
            high: close,
            low: close,
            close,
            volume: 1.0,
        }
    }

    fn renko(value: f64) -> ChartType {
        ChartType::Renko {
            size: BoxSize::Fixed { value },
            wicks: false,
        }
    }

    fn chart(chart_type: ChartType, closes: &[f64]) -> Chart {
        let mut c = Chart::new(800.0, 600.0, 1.0);
        c.set_chart_type(chart_type);
        c.set_bars(
            closes
                .iter()
                .enumerate()
                .map(|(i, x)| bar(i as i64, *x))
                .collect(),
        );
        c
    }

    /// (hours since T0, extra ms, open, close) of the displayed bars; the time is when the
    /// bar began.
    fn shown(c: &Chart) -> Vec<(i64, i64, f64, f64)> {
        c.bars()
            .iter()
            .map(|b| {
                let t = b.time - T0;
                (t / HOUR, t % HOUR, b.open, b.close)
            })
            .collect()
    }

    /// A walk that goes up and down by up to 7.
    fn walk(from: i64, n: i64) -> Vec<Bar> {
        (from..from + n)
            .map(|i| {
                let x = i as f64;
                let c = (100.0 + (x * 0.21).sin() * 30.0 + (x * 1.3).sin() * 7.0).round();
                Bar {
                    open: c - 1.0,
                    high: c + 2.0,
                    low: c - 3.0,
                    ..bar(i, c)
                }
            })
            .collect()
    }

    const TIMELESS: [ChartType; 4] = [
        ChartType::Renko {
            size: BoxSize::Atr { length: 5 },
            wicks: true,
        },
        ChartType::LineBreak { lines: 3 },
        ChartType::Kagi {
            reversal: BoxSize::Fixed { value: 6.0 },
        },
        ChartType::PointFigure {
            size: BoxSize::Fixed { value: 2.0 },
            reversal: 3,
        },
    ];

    #[test]
    fn heikin_ashi_bars_follow_ticks() {
        let mut c = Chart::new(800.0, 600.0, 1.0);
        c.set_chart_type(ChartType::HeikinAshi);
        let b0 = Bar {
            open: 10.0,
            high: 14.0,
            low: 9.0,
            close: 12.0,
            ..bar(0, 0.0)
        };
        c.set_bars(vec![b0]);
        assert_eq!((c.bars()[0].open, c.bars()[0].close), (11.0, 11.25));
        c.update_bar(bar(1, 12.0), false);
        // Open = the middle of the previous Heikin Ashi body, whatever the ticks do.
        assert_eq!((c.bars()[1].open, c.bars()[1].close), (11.125, 12.0));
        c.update_bar(bar(1, 8.0), true);
        assert_eq!((c.bars()[1].open, c.bars()[1].close), (11.125, 8.0));
        assert_eq!(c.bars()[1].high, 11.125);
        // The price marker is the market's price.
        c.update_bar(bar(2, 20.0), false);
        assert_eq!(c.last_price().unwrap().price, 20.0);
        assert_eq!(c.source_bars().len(), 3);
    }

    #[test]
    fn renko_bricks_and_the_unfinished_one() {
        // The last bar is forming: 125 is not a brick yet.
        let mut c = chart(renko(10.0), &[100.0, 112.0, 125.0]);
        assert_eq!(shown(&c), [(0, 0, 100.0, 110.0), (1, 0, 110.0, 125.0)]);
        // Ticks move the unfinished brick, even over several boxes.
        c.update_bar(bar(2, 134.0), false);
        assert_eq!(shown(&c), [(0, 0, 100.0, 110.0), (1, 0, 110.0, 134.0)]);
        assert_eq!(c.last_price().unwrap().price, 134.0);
        // The close makes the bricks, and the next one starts.
        c.update_bar(bar(2, 131.0), true);
        assert_eq!(
            shown(&c),
            [
                (0, 0, 100.0, 110.0),
                (1, 0, 110.0, 120.0),
                (2, 0, 120.0, 130.0),
                (2, 1, 130.0, 131.0),
            ]
        );
        // A newer bar moves the unfinished brick on; the close of a bar may never come.
        c.update_bar(bar(3, 105.0), false);
        assert_eq!(shown(&c)[3], (2, 1, 120.0, 105.0));
        c.update_bar(bar(4, 106.0), false);
        assert_eq!(shown(&c)[3..], [(2, 1, 120.0, 110.0), (3, 0, 110.0, 106.0)]);
    }

    #[test]
    fn live_updates_equal_a_full_load() {
        let bars = walk(0, 300);
        for t in TIMELESS {
            let mut live = Chart::new(800.0, 600.0, 1.0);
            live.set_chart_type(t);
            live.set_bars(bars[..50].to_vec());
            for (i, b) in bars.iter().enumerate().skip(49) {
                live.update_bar(bar(i as i64, b.close - 9.0), false);
                // Every third close is only seen through the next bar.
                live.update_bar(*b, i % 3 != 0 && i + 1 < bars.len());
            }
            let mut full = Chart::new(800.0, 600.0, 1.0);
            full.set_chart_type(t);
            full.set_bars(bars.clone());
            assert_eq!(live.bars(), full.bars(), "{t:?}");
            assert!(full.bars().len() > 20, "{t:?} {}", full.bars().len());
            assert!(full.bars().windows(2).all(|w| w[0].time < w[1].time));
            assert_eq!(live.time_scale().bar_count(), live.bars().len());
            assert_eq!(live.displayed.box_sizes.len(), live.bars().len());
        }
    }

    #[test]
    fn indicators_run_on_the_displayed_bars() {
        let src = "//@version=6\nindicator(\"x\", overlay = true)\n\
                   var float n = 0.0\nn += 1\nplot(n)\nplot(close)";
        let bars = walk(0, 200);
        for t in TIMELESS {
            let mut live = Chart::new(800.0, 600.0, 1.0);
            live.set_chart_type(t);
            live.set_bars(bars[..60].to_vec());
            let id = live.add_indicator(src, BTreeMap::new()).unwrap();
            for b in &bars[60..] {
                live.update_bar(
                    Bar {
                        close: b.close + 4.0,
                        ..*b
                    },
                    false,
                );
                live.update_bar(*b, true);
            }
            let ind = live.indicator(id).unwrap();
            assert!(ind.error().is_none());
            assert_eq!(ind.len(), live.bars().len(), "{t:?}");
            for (i, b) in live.bars().iter().enumerate() {
                assert_eq!(ind.data()[0].value(0, i), i as f64 + 1.0, "{t:?} bar {i}");
                assert_eq!(ind.data()[1].value(0, i), b.close, "{t:?} bar {i}");
            }
        }
    }

    #[test]
    fn a_renko_chart_equals_ticker_renko() {
        // The same symbol requested as Renko gives the closes of the finished bricks.
        let src = "//@version=6\nindicator(\"x\")\n\
            r = ticker.renko(syminfo.tickerid, \"Traditional\", 5.0, request_wicks = false)\n\
            plot(request.security(r, timeframe.period, close))";
        let bars = walk(0, 120);
        let mut plain = Chart::new(800.0, 600.0, 1.0);
        plain.set_script_context(
            SymInfo {
                ticker: "X".into(),
                prefix: "T".into(),
                ..SymInfo::default()
            },
            "60",
        );
        plain.set_bars(bars.clone());
        let id = plain.add_indicator(src, BTreeMap::new()).unwrap();
        for r in plain.pending_requests() {
            plain.set_request_bars(&r.symbol, &r.timeframe, bars.clone(), true);
        }
        let ind = plain.indicator(id).unwrap();
        assert!(ind.error().is_none(), "{:?}", ind.error());
        let c = {
            let mut c = Chart::new(800.0, 600.0, 1.0);
            c.set_chart_type(renko(5.0));
            c.set_bars(bars.clone());
            c
        };
        // (time it was finished, close): the next one begins then.
        let bricks: Vec<_> = c
            .bars()
            .windows(2)
            .map(|w| (w[1].time, w[0].close))
            .collect();
        assert!(bricks.len() > 30);
        for (i, b) in bars.iter().enumerate().take(119) {
            let want = bricks
                .iter()
                .rev()
                .find(|x| x.0 < b.time + HOUR)
                .map(|x| x.1);
            let got = Some(ind.data()[0].value(0, i)).filter(|v| v.is_finite());
            assert_eq!(got, want, "bar {i}");
        }
    }

    #[test]
    fn older_history_keeps_the_view() {
        let bars = walk(0, 3000);
        for t in TIMELESS {
            let mut c = Chart::new(400.0, 600.0, 1.0);
            c.set_chart_type(t);
            c.set_bars(bars[1500..].to_vec());
            // Following the latest bar: the distance to it stays.
            let offset = c.time_scale().right_offset();
            c.prepend_bars(bars[1000..1500].to_vec());
            assert_eq!(c.time_scale().right_offset(), offset);
            // Scrolled back: every bar on screen stays, in place and value.
            let at = c.bars().len() as f64 * 0.7;
            c.time.align_right(at.round() + 0.25);
            let (from, to) = c.time.visible_range().unwrap();
            let seen = c.bars()[from..=to].to_vec();
            let x = c.time.width() - c.time.index_to_x(from as f64);
            let n = c.bars().len();
            assert_eq!(c.prepend_bars(bars[..1000].to_vec()), 1000);
            assert!(c.bars().len() > n);
            let from = from + c.bars().len() - n;
            assert_eq!(c.bars()[from..from + seen.len()], seen, "{t:?}");
            let now = c.time.width() - c.time.index_to_x(from as f64);
            assert!((now - x).abs() < 1e-6, "{t:?}");
            assert!(c.bars().windows(2).all(|w| w[0].time < w[1].time));
            assert_eq!(c.displayed.box_sizes.len(), c.bars().len());
            // Live updates go on.
            c.update_bar(bar(3000, 500.0), true);
            assert_eq!(
                c.bars().last().unwrap().close.min(500.0),
                c.bars().last().unwrap().close
            );
        }
    }

    #[test]
    fn joined_history_equals_a_full_load() {
        // All but the ATR boxes, which keep what is on the chart.
        let bars = walk(0, 1000);
        for t in TIMELESS.into_iter().skip(1).chain([renko(5.0)]) {
            let mut paged = Chart::new(800.0, 600.0, 1.0);
            paged.set_chart_type(t);
            paged.set_bars(bars[700..].to_vec());
            paged.prepend_bars(bars[350..700].to_vec());
            paged.prepend_bars(bars[..350].to_vec());
            let mut full = Chart::new(800.0, 600.0, 1.0);
            full.set_chart_type(t);
            full.set_bars(bars.clone());
            assert_eq!(paged.bars(), full.bars(), "{t:?}");
        }
    }

    #[test]
    fn paging_addresses_source_bars_and_stops() {
        // A box far larger than the range: one unfinished brick, whatever is loaded.
        let bars = walk(0, 3000);
        let mut c = Chart::new(800.0, 600.0, 1.0);
        c.set_chart_type(renko(1000.0));
        c.set_bars(bars[2900..].to_vec());
        assert_eq!(c.bars().len(), 1);
        let mut pages = 0;
        while let Some(before) = c.take_history_request() {
            let first = c.source_bars()[0].time;
            assert_eq!(before, first);
            let i = bars.iter().position(|b| b.time == first).unwrap();
            c.prepend_bars(bars[i - 100..i].to_vec());
            pages += 1;
        }
        assert_eq!(pages, MAX_AUTO_PAGES);
        // The user moves the view: more.
        c.zoom(700.0, 1.2);
        assert!(c.take_history_request().is_some());

        // A history window asks for bars after the last source bar.
        let mut c = Chart::new(800.0, 600.0, 1.0);
        c.set_chart_type(renko(5.0));
        c.set_bars(bars[1000..2000].to_vec());
        c.set_newer_available(true);
        assert_eq!(c.take_newer_request(), Some(bars[1999].time));
        // From the right edge: the price axis may get wider.
        let from_edge = |c: &Chart| c.time.width() - c.time.index_to_x(0.0);
        let x = from_edge(&c);
        let first = c.bars()[0];
        c.append_bars(bars[2000..].to_vec(), true);
        assert_eq!(c.bars()[0], first);
        assert!((from_edge(&c) - x).abs() < 1e-6);
    }

    #[test]
    fn times_map_to_the_brick_forming_then() {
        // Bricks finished at hours 1, 4 and 9; hour 12 is the latest.
        let mut v = vec![100.0; 13];
        v[1..4].fill(110.0);
        v[4..9].fill(120.0);
        v[9..].fill(130.0);
        let mut c = chart(renko(10.0), &v);
        let hours: Vec<_> = shown(&c).iter().map(|b| b.0).collect();
        assert_eq!(hours, [0, 1, 4, 9]);
        let t = |h: i64| T0 + h * HOUR;
        for (h, i) in [(0, 0.0), (1, 1.0), (3, 1.0), (4, 2.0), (8, 2.0), (9, 3.0)] {
            assert_eq!(c.bar_at_time(t(h)), i, "hour {h}");
            assert_eq!(c.marker_index(t(h)), Some(i), "hour {h}");
        }
        // Drawings: between bars, on the unfinished one until now, and from there on in
        // steps of the timeframe.
        assert_eq!(c.index_at(t(1)), Some(1.0));
        assert_eq!(c.index_at(t(5)), Some(2.2));
        assert_eq!(c.time_at_fraction(2.2), Some(t(5)));
        assert_eq!(c.index_at(t(11)), Some(3.0));
        assert_eq!(c.index_at(t(12)), Some(3.0));
        assert_eq!(c.index_at(t(14)), Some(5.0));
        assert_eq!(c.time_at(5), Some(t(14)));
        // Go to date, and carrying the view over to another chart type.
        c.scroll_to_view_end(t(5));
        let end = c.view_end().unwrap();
        assert_eq!((end.time, end.live), (t(9) - 1, false));
        c.set_chart_type(ChartType::Candles);
        assert_eq!(c.bars().len(), 13);
        assert_eq!(c.view_end().unwrap().time, t(9) - 1);
        assert!(c.is_intraday());
    }

    #[test]
    fn a_far_too_small_box_is_an_error() {
        let mut c = chart(renko(0.001), &[100.0, 200.0, 300.0]);
        assert!(c.chart_type_error().unwrap().contains("larger box size"));
        assert!(c.bars().is_empty());
        assert_eq!(c.take_history_request(), None);
        assert_eq!(c.last_price().unwrap().price, 300.0);
        c.update_bar(bar(3, 310.0), false);
        let _ = c.scene();
        c.set_chart_type(renko(10.0));
        assert!(c.chart_type_error().is_none());
        assert!(!c.bars().is_empty());
    }

    #[test]
    fn a_new_tick_size_rebuilds_atr_boxes() {
        let mut c = Chart::new(800.0, 600.0, 1.0);
        c.set_chart_type(TIMELESS[0]);
        c.set_bars(walk(0, 200));
        c.set_script_context(
            SymInfo {
                mintick: 5.0,
                ..SymInfo::default()
            },
            "60",
        );
        let n = c.bars().len();
        assert!(n > 5);
        assert!(
            c.bars()[..n - 1]
                .iter()
                .all(|b| ((b.close - b.open).abs() / 5.0).fract() == 0.0)
        );
    }
}
