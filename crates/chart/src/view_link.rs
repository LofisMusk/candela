//! Charts that move together: one tells where its view is ([`Chart::view_span`]) and when
//! the user moved it ([`Chart::take_view_move`]), the others go there
//! ([`Chart::follow_view`]). The host passes the view on.
//!
//! With the same interval a chart shows the same stretch of time. With another one it keeps
//! its zoom and has the same time at the right edge: a day of 1m bars is a single 1D bar.
//!
//! Only the user moves a view in the sense of `take_view_move`: gestures, keys, the ranges,
//! go to date and "back to latest". New bars, pages of history, a new size and following
//! do not count, so charts never answer each other.

use candela_model::TimestampMs;

use crate::chart::Chart;
use crate::time_scale::TimeScale;

/// A chart that follows shows at least this many bars (or as many as the other one). A
/// weekend of a symbol that never closes has none of one that does.
const MIN_FOLLOWED_BARS: f64 = 30.0;

/// The part of time on a chart, for other charts to follow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewSpan {
    /// Time at the left edge (UTC ms).
    pub from: TimestampMs,
    /// Time at the right edge; if `live`, the time of the latest bar.
    pub to: TimestampMs,
    /// Bars that fit between the edges.
    pub bars: f64,
    /// Empty bars right of the latest one; negative when it is past the edge.
    pub space: f64,
    /// The latest bar is on screen and the view follows new ones.
    pub live: bool,
}

/// What [`Chart::follow_view`] was asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Followed {
    span: ViewSpan,
    same_interval: bool,
}

impl Chart {
    /// The user moved the view.
    pub(crate) fn view_moved(&mut self) {
        self.view_moved = true;
        self.followed = None;
    }

    /// The user moved the view if the time scale is not like `before` any more.
    pub(crate) fn time_moved_from(&mut self, before: &TimeScale) {
        if self.time != *before {
            self.view_moved();
        }
    }

    /// Whether the user moved the view along the time axis since the last call.
    pub fn take_view_move(&mut self) -> bool {
        std::mem::take(&mut self.view_moved)
    }

    /// The part of time on the chart. `None` without bars.
    pub fn view_span(&self) -> Option<ViewSpan> {
        let latest = self.bars.last()?.time;
        let width = self.time.width();
        if width <= 0.0 {
            return None;
        }
        let live = self.view_end()?.live;
        // Bar `i` covers `i - 0.5 .. i + 0.5` and lasts until bar `i + 1` opens.
        let at = |x: f64| self.time_at_fraction(self.time.x_to_index(x) + 0.5);
        Some(ViewSpan {
            from: at(0.0)?,
            to: if live { latest } else { at(width)? },
            bars: width / self.time.bar_spacing(),
            space: self.time.right_offset(),
            live,
        })
    }

    /// Goes to the view of another chart. `same_interval`: show the same stretch of time,
    /// else keep the bar spacing and show the bar open at the end of `span` as the last one.
    /// The view ends at the latest bar at the latest (plus the empty space of the other
    /// chart) and at the first bar at the earliest. Bars that are loaded later put it right,
    /// until the user moves the chart. Price scales keep their mode.
    pub fn follow_view(&mut self, span: ViewSpan, same_interval: bool) {
        self.followed = Some(Followed {
            span,
            same_interval,
        });
        self.keep_following();
        self.relayout();
    }

    /// Puts the followed view back after the bars changed.
    pub(crate) fn keep_following(&mut self) {
        let Some(f) = self.followed else { return };
        self.place_followed(f);
        // New prices can change the width of the axis, and with it the pane.
        let width = self.time.width();
        self.relayout();
        if self.time.width() != width {
            self.place_followed(f);
        }
    }

    fn place_followed(&mut self, f: Followed) {
        let Some(latest) = self.bars.last().map(|b| b.time) else {
            return;
        };
        let ViewSpan { from, to, .. } = f.span;
        let last = self.bars.len() as f64 - 1.0;
        let space = f.span.space.max(0.0);
        // Bricks do not follow time: as many as before.
        if !f.same_interval || self.chart_type().is_timeless() {
            self.time.set_right_offset(if f.span.live {
                space
            } else {
                self.bar_at_time(to - 1) - last
            });
            return;
        }
        let (start, offset) = if f.span.live {
            // The latest bars of two symbols need not be equally old.
            (self.index_at(latest - (to - from)), f.span.space)
        } else {
            let end = self.index_at(to).map_or(0.0, |i| i - 1.0 - last);
            (self.index_at(from), end.min(space))
        };
        if let Some(start) = start {
            let bars = last + offset + 1.0 - start;
            let bars = bars.max(f.span.bars.min(MIN_FOLLOWED_BARS));
            self.time.set_bar_spacing(self.time.width() / bars);
        }
        self.time.set_right_offset(offset);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart_type::{BoxSize, ChartType};
    use crate::input::{PointerEvent, PointerKind};
    use crate::keymap::{Action, Key, Modifiers};
    use candela_model::Bar;

    const MIN: i64 = 60_000;
    const HOUR: i64 = 60 * MIN;

    fn bar(time: i64) -> Bar {
        Bar {
            time,
            open: 100.0,
            high: 102.0,
            low: 98.0,
            close: 101.0,
            volume: 1.0,
        }
    }

    /// Bars `from..to` (numbers of bars since the epoch) of `step` ms.
    fn bars(step: i64, from: i64, to: i64) -> Vec<Bar> {
        (from..to).map(|i| bar(i * step)).collect()
    }

    fn chart(width: f64, bars: Vec<Bar>) -> Chart {
        let mut c = Chart::new(width, 500.0, 1.0);
        c.set_bars(bars);
        c.take_view_move();
        c
    }

    fn follow(c: &mut Chart, leader: &Chart, same: bool) {
        c.follow_view(leader.view_span().unwrap(), same);
    }

    /// Within a hundredth of a bar.
    fn assert_same_time(a: &Chart, b: &Chart, step: i64) {
        let (a, b) = (a.view_span().unwrap(), b.view_span().unwrap());
        assert!((a.from - b.from).abs() <= step / 100, "{a:?} {b:?}");
        assert!((a.to - b.to).abs() <= step / 100, "{a:?} {b:?}");
        assert_eq!(a.live, b.live);
    }

    #[test]
    fn the_same_interval_shows_the_same_stretch() {
        let mut a = chart(900.0, bars(MIN, 0, 2000));
        let mut b = chart(500.0, bars(MIN, 300, 2000));
        a.pan(3301.0, 0.0);
        a.zoom(200.0, 1.3);
        follow(&mut b, &a, true);
        assert_same_time(&a, &b, MIN);
        assert!(b.time_scale().bar_spacing() < a.time_scale().bar_spacing());
        // At the latest bar, with the empty space after it.
        a.scroll_to_latest();
        follow(&mut b, &a, true);
        assert_same_time(&a, &b, MIN);
        assert_eq!(b.time_scale().right_offset(), a.time_scale().right_offset());
    }

    #[test]
    fn another_interval_keeps_its_zoom_and_ends_at_the_same_time() {
        let mut a = chart(900.0, bars(MIN, 0, 6000));
        let mut b = chart(900.0, bars(HOUR, 0, 100));
        // The right edge in the middle of hour 80.
        a.scroll_to_view_end(80 * HOUR + 30 * MIN);
        follow(&mut b, &a, false);
        assert_eq!(b.time_scale().bar_spacing(), 6.0);
        assert_eq!(b.view_end().unwrap().time, 81 * HOUR - 1);
        // And back: the 1m bars go up to the end of the hour.
        follow(&mut a, &b, false);
        assert_eq!(a.view_end().unwrap().time, 81 * HOUR - 1);
        // The latest bar.
        a.scroll_to_latest();
        follow(&mut b, &a, false);
        assert!(b.view_end().unwrap().live);
        assert_eq!(b.time_scale().right_offset(), 5.0);
        assert_eq!(b.time_scale().bar_spacing(), 6.0);
    }

    #[test]
    fn only_the_user_moves_the_view() {
        let mut c = chart(900.0, bars(MIN, 1000, 3000));
        let leader = {
            let mut l = chart(900.0, bars(MIN, 1000, 3000));
            l.pan(3000.0, 0.0);
            l
        };
        // New bars, history, sizes, looks, a carried view and following do not count.
        c.update_bar(bar(3000 * MIN), true);
        c.update_bar(bar(3001 * MIN), false);
        c.prepend_bars(bars(MIN, 500, 1000));
        c.resize(700.0, 400.0, 2.0);
        c.set_chart_type(ChartType::HeikinAshi);
        c.scroll_to_view_end(2000 * MIN);
        follow(&mut c, &leader, true);
        c.set_crosshair(100.0, 100.0);
        c.scale_price(1.2);
        c.pan(0.0, 30.0);
        assert!(!c.take_view_move());

        type Move = fn(&mut Chart);
        let moves: [(&str, Move); 9] = [
            ("wheel", |c| {
                c.wheel(100.0, 100.0, 0.0, 50.0, Modifiers::default());
            }),
            ("key", |c| {
                c.key(Key::ArrowLeft, Modifiers::default());
            }),
            ("latest", |c| c.scroll_to_latest()),
            ("reset", |c| c.apply(Action::ResetView)),
            ("fit", |c| c.fit()),
            ("since", |c| c.show_since(2500 * MIN)),
            ("date", |c| c.center_on_time(2000 * MIN)),
            ("pinch", |c| c.pinch(100.0, 100.0, 1.2)),
            ("drag", |c| {
                let at = |x: f64| PointerEvent {
                    id: 1,
                    kind: PointerKind::Mouse,
                    x,
                    y: 100.0,
                    ..PointerEvent::default()
                };
                c.pointer_down(at(100.0));
                c.pointer_move(at(180.0));
                c.pointer_up(at(180.0));
            }),
        ];
        for (name, go) in moves {
            go(&mut c);
            assert!(c.take_view_move(), "{name}");
            assert!(!c.take_view_move(), "{name}");
        }
    }

    #[test]
    fn older_bars_put_the_view_right() {
        let mut a = chart(900.0, bars(MIN, 0, 5000));
        a.scroll_to_view_end(1500 * MIN);
        let mut b = chart(500.0, bars(MIN, 3000, 5000));
        follow(&mut b, &a, true);
        // The oldest bar there is, and the chart asks for more.
        assert_eq!(b.view_end().unwrap().time, 3003 * MIN - 1);
        assert_eq!(b.take_history_request(), Some(3000 * MIN));
        b.prepend_bars(bars(MIN, 2000, 3000));
        assert_eq!(b.take_history_request(), Some(2000 * MIN));
        b.prepend_bars(bars(MIN, 1000, 2000));
        assert_same_time(&a, &b, MIN);
        // Not once the user moved it.
        let mut c = chart(500.0, bars(MIN, 3000, 5000));
        follow(&mut c, &a, true);
        c.pan(-600.0, 0.0);
        let end = c.view_end();
        c.prepend_bars(bars(MIN, 1000, 3000));
        assert_eq!(c.view_end(), end);
    }

    #[test]
    fn newer_bars_put_the_view_right() {
        let mut a = chart(900.0, bars(MIN, 0, 5000));
        a.scroll_to_view_end(2500 * MIN);
        let mut b = chart(500.0, bars(MIN, 0, 2000));
        b.set_newer_available(true);
        follow(&mut b, &a, true);
        assert_eq!(b.take_newer_request(), Some(1999 * MIN));
        b.append_bars(bars(MIN, 2000, 3000), false);
        assert_same_time(&a, &b, MIN);
    }

    #[test]
    fn a_time_before_the_first_bar_shows_the_first_bar() {
        let mut a = chart(900.0, bars(MIN, 0, 5000));
        a.scroll_to_view_end(1000 * MIN);
        for same in [true, false] {
            let mut b = chart(900.0, bars(MIN, 3000, 5000));
            follow(&mut b, &a, same);
            assert_eq!(b.time_scale().visible_range().unwrap().0, 0);
            assert_eq!(b.view_end().unwrap().time, 3003 * MIN - 1, "{same}");
        }
    }

    #[test]
    fn nothing_moves_past_the_latest_bar() {
        // One symbol trades on, the other one closed at bar 2000.
        let mut a = chart(900.0, bars(MIN, 0, 5000));
        let mut b = chart(900.0, bars(MIN, 0, 2000));
        a.scroll_to_view_end(4000 * MIN);
        follow(&mut b, &a, true);
        assert_eq!(b.time_scale().right_offset(), 0.0);
        assert!((b.view_span().unwrap().bars - 30.0).abs() < 1e-6);
        // At the latest bar of both.
        a.scroll_to_latest();
        follow(&mut b, &a, true);
        assert_eq!(b.time_scale().right_offset(), 5.0);
        assert!((b.time_scale().bar_spacing() - 6.0).abs() < 0.1);
    }

    #[test]
    fn a_replay_keeps_the_future_hidden() {
        let mut a = chart(900.0, bars(MIN, 0, 5000));
        let mut b = chart(900.0, bars(MIN, 0, 5000));
        let end = 3000 * MIN;
        b.start_replay(end);
        a.scroll_to_view_end(4000 * MIN);
        follow(&mut b, &a, true);
        assert!(b.bars().last().unwrap().time < end);
        assert_eq!(b.time_scale().right_offset(), 0.0);
        // Steps go on, and do not count as moves.
        a.scroll_to_view_end(1000 * MIN);
        follow(&mut b, &a, true);
        let view = b.view_end();
        assert!(b.step_replay());
        assert_eq!(b.view_end(), view);
        assert!(!b.take_view_move());
    }

    #[test]
    fn bricks_keep_their_width() {
        let walk: Vec<Bar> = (0..3000)
            .map(|i| {
                let p = 100.0 + 20.0 * (i as f64 / 50.0).sin();
                Bar {
                    open: p,
                    high: p + 0.5,
                    low: p - 0.5,
                    close: p,
                    ..bar(i * MIN)
                }
            })
            .collect();
        let mut a = chart(900.0, walk.clone());
        let mut b = chart(900.0, walk);
        b.set_chart_type(ChartType::Renko {
            size: BoxSize::Fixed { value: 1.0 },
            wicks: false,
        });
        a.scroll_to_view_end(1500 * MIN);
        follow(&mut b, &a, true);
        assert_eq!(b.time_scale().bar_spacing(), 6.0);
        let end = b.view_end().unwrap();
        assert!(!end.live && (end.time - 1500 * MIN).abs() < 60 * MIN);
        // Without bars there is nothing to follow or to show.
        let mut none = chart(900.0, vec![]);
        assert_eq!(none.view_span(), None);
        follow(&mut none, &a, true);
    }
}
