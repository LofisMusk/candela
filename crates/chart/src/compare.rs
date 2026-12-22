//! Other symbols drawn over the same time ("compare or add symbol").
//!
//! The host pushes the bars of each compared symbol, in the chart's timeframe; the chart
//! looks its value up **by time** for every bar it draws and never by position, so a
//! missing bar cannot shift the line. The rules:
//!
//! * The value at a chart bar is the close of the last compared bar that opened at or
//!   before it. Bars of one timeframe have the same length, so that is the last one that
//!   had closed by the end of the chart bar: nothing is known early. While the other
//!   market is closed (a stock next to a coin), its last close carries on. Before its
//!   first bar there is no value and no line.
//! * Bars of a day or longer are stamped at midnight of the exchange. They are compared by
//!   their local date, so the same trading day in New York, Tokyo and UTC lines up.
//! * On intraday charts the latest bar also takes a compared bar that opened inside it,
//!   when that is the newest one: both are forming, and that is the current price.
//! * On chart types without time (Renko, line break, Kagi, point & figure) a bar shows the
//!   price at the moment it was finished, the unfinished one the latest price.
//! * In a replay ([`crate::Replay`]) only bars that had closed by then are looked at.

use candela_model::{Bar, TimestampMs, Timezone};
use candela_pine::SymInfo;

use crate::chart::{Chart, ValueFormat};
use crate::layout::{Rect, STATUS_FONT_SIZE, text_width};
use crate::legend::{AxisValueLabel, LegendValue, STATUS_INSET, STATUS_ROW_HEIGHT};
use crate::plots::Mesh;
use crate::price_scale::PriceScale;
use crate::replay::known_bars;
use crate::scene::{Layer, Painter};
use crate::theme::Color;
use crate::ticks::{auto_decimals, format_fixed};

/// Width of a compared symbol's line (logical px).
const LINE_WIDTH: f64 = 2.0;

/// Identifier of a compared symbol on a chart (unique for the chart's lifetime).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CompareId(pub u32);

/// What a compared symbol is drawn against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CompareScale {
    /// The change since the first visible bar, next to the main symbol's: both lines start
    /// at the same point. With the percent price scale the axis shows that change.
    #[default]
    Percent,
    /// Its price, on the main symbol's price scale.
    Price,
    /// Its price, in a pane of its own.
    Pane,
}

/// How a compared symbol looks.
#[derive(Debug, Clone, PartialEq)]
pub struct CompareStyle {
    /// Name in the status line.
    pub title: String,
    /// Line colour.
    pub color: Color,
    /// Where it is drawn.
    pub scale: CompareScale,
    /// Whether the line is drawn (a hidden symbol keeps its pane and status line).
    pub visible: bool,
    /// Decimals of its prices; `None` = by size.
    pub precision: Option<usize>,
}

/// Values of the bars around the view, updated with every layout.
#[derive(Debug, Clone, Default)]
struct Window {
    /// Index of the first value.
    from: usize,
    values: Vec<f64>,
    /// Compared price and main price that mean "no change".
    base: Option<(f64, f64)>,
    /// Value of the latest bar.
    last: f64,
}

/// A compared symbol.
#[derive(Debug, Clone)]
pub struct Compared {
    id: CompareId,
    style: CompareStyle,
    /// Session and time zone, once the host knows them.
    info: Option<SymInfo>,
    bars: Vec<Bar>,
    /// Bars were set, even if there were none.
    loaded: bool,
    error: Option<String>,
    window: Window,
}

impl Compared {
    /// The id.
    pub fn id(&self) -> CompareId {
        self.id
    }

    /// Name, colour, scale and visibility.
    pub fn style(&self) -> &CompareStyle {
        &self.style
    }

    /// The bars set by the host, oldest first.
    pub fn bars(&self) -> &[Bar] {
        &self.bars
    }

    /// Lowest and highest value of the bars on screen.
    pub(crate) fn value_range(&self) -> Option<(f64, f64)> {
        if !self.style.visible {
            return None;
        }
        self.window
            .values
            .iter()
            .filter(|v| v.is_finite())
            .fold(None, |r, &v| match r {
                None => Some((v, v)),
                Some((lo, hi)) => Some((lo.min(v), hi.max(v))),
            })
    }

    /// The compared price as a price on the pane's scale.
    pub(crate) fn on_scale(&self, v: f64) -> f64 {
        match (self.style.scale, self.window.base) {
            (CompareScale::Percent, Some((base, main))) => v / base * main,
            (CompareScale::Percent, None) => f64::NAN,
            _ => v,
        }
    }

    /// Change since the first visible bar, in percent.
    fn percent(&self, v: f64) -> Option<f64> {
        let (base, _) = self.window.base?;
        Some((v / base - 1.0) * 100.0).filter(|p| p.is_finite())
    }

    fn format_price(&self, v: f64) -> String {
        if !v.is_finite() {
            return "\u{2014}".to_owned();
        }
        format_fixed(v, self.style.precision.unwrap_or_else(|| auto_decimals(v)))
    }
}

/// The status line of a compared symbol.
#[derive(Debug, Clone, PartialEq)]
pub struct CompareLegend {
    /// The compared symbol.
    pub id: CompareId,
    /// Pane it is drawn in.
    pub pane: usize,
    /// Area covered by the line (logical px), for hit testing.
    pub rect: Rect,
    /// Vertical centre of the text.
    pub y: f64,
    /// Name.
    pub title: String,
    /// Price and, compared in percent, the change; empty while hidden.
    pub values: Vec<LegendValue>,
    /// Why there is no line, or that it is loading.
    pub status: Option<String>,
    /// Whether `status` is an error.
    pub failed: bool,
    /// Whether the line is drawn.
    pub visible: bool,
}

/// How instants of two markets are compared.
struct Clock {
    main: Timezone,
    other: Timezone,
    /// Bars of a day or longer.
    dates: bool,
}

impl Clock {
    fn key(&self, zone: Timezone, t: TimestampMs) -> i64 {
        if self.dates {
            t + zone.utc_offset_ms(t)
        } else {
            t
        }
    }
}

fn zone(info: &SymInfo) -> Timezone {
    info.timezone.parse().unwrap_or_default()
}

impl Chart {
    /// Adds a compared symbol. It shows "Loading…" until its bars are set
    /// ([`Chart::merge_compared_bars`]).
    pub fn add_compared(&mut self, style: CompareStyle, info: Option<SymInfo>) -> CompareId {
        let id = CompareId(self.next_compared);
        self.next_compared += 1;
        let own_pane = style.scale == CompareScale::Pane;
        self.compared.push(Compared {
            id,
            style,
            info,
            bars: Vec::new(),
            loaded: false,
            error: None,
            window: Window::default(),
        });
        if own_pane {
            self.add_sub_pane(crate::chart::PaneOwner::Compared(id));
        }
        self.relayout_panes();
        id
    }

    /// Removes a compared symbol (and its pane). Returns `false` for an unknown id.
    pub fn remove_compared(&mut self, id: CompareId) -> bool {
        let n = self.compared.len();
        self.compared.retain(|c| c.id != id);
        if self.compared.len() == n {
            return false;
        }
        self.remove_sub_pane(crate::chart::PaneOwner::Compared(id));
        self.relayout_panes();
        true
    }

    /// Changes name, colour, scale or visibility. Returns `false` for an unknown id.
    pub fn set_compared_style(&mut self, id: CompareId, style: CompareStyle) -> bool {
        let Some(c) = self.compared.iter_mut().find(|c| c.id == id) else {
            return false;
        };
        let had_pane = c.style.scale == CompareScale::Pane;
        let has_pane = style.scale == CompareScale::Pane;
        c.style = style;
        let owner = crate::chart::PaneOwner::Compared(id);
        if has_pane && !had_pane {
            self.add_sub_pane(owner);
        } else if had_pane && !has_pane {
            self.remove_sub_pane(owner);
        }
        self.relayout_panes();
        true
    }

    /// Session and time zone of a compared symbol: they decide which trading day a daily
    /// bar belongs to and when bars close in a replay.
    pub fn set_compared_info(&mut self, id: CompareId, info: SymInfo) -> bool {
        self.change_compared(id, |c| c.info = Some(info))
    }

    /// Adds bars of the chart's timeframe to a compared symbol. Bars already there with the
    /// same time are replaced, so pages of history can come in any order.
    pub fn merge_compared_bars(&mut self, id: CompareId, mut bars: Vec<Bar>) -> bool {
        self.change_compared(id, |c| {
            // New ones last: of equal times the last one stays.
            let mut all = std::mem::take(&mut c.bars);
            all.append(&mut bars);
            all.sort_by_key(|b| b.time);
            all.reverse();
            all.dedup_by_key(|b| b.time);
            all.reverse();
            c.bars = all;
            c.loaded = true;
            c.error = None;
        })
    }

    /// Drops a compared symbol's bars (the timeframe changed): it shows "Loading…" again.
    pub fn clear_compared_bars(&mut self, id: CompareId) -> bool {
        self.change_compared(id, |c| {
            c.bars.clear();
            c.loaded = false;
            c.error = None;
        })
    }

    /// A live update: replaces the latest bar (same time) or appends a newer one. Older
    /// ones and updates before the first [`Chart::merge_compared_bars`] are ignored.
    pub fn update_compared_bar(&mut self, id: CompareId, bar: Bar) -> bool {
        let Some(c) = self.compared.iter_mut().find(|c| c.id == id && c.loaded) else {
            return false;
        };
        match c.bars.last_mut() {
            Some(last) if last.time == bar.time => *last = bar,
            Some(last) if last.time > bar.time => return false,
            _ => c.bars.push(bar),
        }
        self.relayout();
        true
    }

    /// The bars could not be loaded: the status line shows why.
    pub fn set_compared_error(&mut self, id: CompareId, message: &str) -> bool {
        self.change_compared(id, |c| c.error = Some(message.to_owned()))
    }

    fn change_compared(&mut self, id: CompareId, f: impl FnOnce(&mut Compared)) -> bool {
        let Some(c) = self.compared.iter_mut().find(|c| c.id == id) else {
            return false;
        };
        f(c);
        self.relayout();
        true
    }

    /// The compared symbols, in the order they were added.
    pub fn compared(&self) -> &[Compared] {
        &self.compared
    }

    /// Pane a compared symbol is drawn in (`0` = main pane).
    pub fn compared_pane(&self, id: CompareId) -> Option<usize> {
        let c = self.compared.iter().find(|c| c.id == id)?;
        if c.style.scale != CompareScale::Pane {
            return Some(0);
        }
        self.pane_of(crate::chart::PaneOwner::Compared(id))
    }

    /// The compared symbol's price at the displayed bar `index` (see the module docs).
    /// `NaN` where it has none.
    pub fn compared_value(&self, id: CompareId, index: usize) -> f64 {
        self.compared
            .iter()
            .find(|c| c.id == id)
            .and_then(|c| self.lookup(c, index, index).pop())
            .unwrap_or(f64::NAN)
    }

    /// The instant whose price a displayed bar shows.
    fn compare_time(&self, i: usize) -> Option<TimestampMs> {
        if self.chart_type.is_timeless() {
            // A bar is finished when the next one begins.
            return match self.bars.get(i + 1) {
                Some(next) => Some(next.time),
                None => self.source.last().map(|b| b.time),
            };
        }
        self.bars.get(i).map(|b| b.time)
    }

    /// Values of `c` at the displayed bars `from..=to`.
    fn lookup(&self, c: &Compared, from: usize, to: usize) -> Vec<f64> {
        let timeframe: Option<candela_model::Timeframe> = self.script_host.timeframe.parse().ok();
        let clock = Clock {
            main: zone(&self.script_host.syminfo),
            other: c.info.as_ref().map_or(Timezone::UTC, zone),
            dates: timeframe.is_some_and(|t| !t.is_intraday()),
        };
        let known = match self.replay_time() {
            Some(t) => known_bars(&c.bars, &self.script_host.timeframe, c.info.as_ref(), t),
            None => c.bars.len(),
        };
        let bars = &c.bars[..known];
        let mut next: Option<usize> = None;
        (from..=to)
            .map(|i| {
                let Some(t) = self.compare_time(i) else {
                    return f64::NAN;
                };
                let key = clock.key(clock.main, t);
                let opened = |b: &Bar| clock.key(clock.other, b.time) <= key;
                let mut n = match next {
                    Some(n) => n,
                    None => bars.partition_point(opened),
                };
                while bars.get(n).is_some_and(opened) {
                    n += 1;
                }
                next = Some(n);
                // Both latest bars are forming: the current price.
                if i + 1 == self.bars.len()
                    && n + 1 == bars.len()
                    && let Some(ms) = timeframe.and_then(|t| t.intraday_ms())
                    && bars[n].time < t + ms
                {
                    n += 1;
                }
                n.checked_sub(1).map_or(f64::NAN, |j| bars[j].close)
            })
            .collect()
    }

    /// Looks up the values around the visible bars `from..=to`.
    pub(crate) fn update_compared(&mut self, visible: Option<(usize, usize)>) {
        let windows: Vec<Window> = self
            .compared
            .iter()
            .map(|c| {
                let Some((from, to)) = visible else {
                    return Window::default();
                };
                let last = self.bars.len() - 1;
                // One more on each side: the line goes on past the edges.
                let (a, b) = (from.saturating_sub(1), (to + 1).min(last));
                let values = self.lookup(c, a, b);
                let base = (from..=to).find_map(|i| {
                    let (v, main) = (values[i - a], self.bars[from].close);
                    (v.is_finite() && v > 0.0 && main.is_finite()).then_some((v, main))
                });
                Window {
                    from: a,
                    last: if b == last {
                        values.last().copied().unwrap_or(f64::NAN)
                    } else {
                        self.lookup(c, last, last).pop().unwrap_or(f64::NAN)
                    },
                    values,
                    base,
                }
            })
            .collect();
        for (c, w) in self.compared.iter_mut().zip(windows) {
            c.window = w;
        }
    }

    /// How the values of a compared symbol's pane are formatted.
    pub(crate) fn compared_format(&self, id: CompareId) -> ValueFormat {
        self.compared
            .iter()
            .find(|c| c.id == id)
            .and_then(|c| c.style.precision)
            .map_or(ValueFormat::Auto, ValueFormat::Fixed)
    }

    /// Number of status lines of compared symbols in the main pane.
    pub(crate) fn compared_main_rows(&self) -> usize {
        self.compared
            .iter()
            .filter(|c| c.style.scale != CompareScale::Pane)
            .count()
    }

    /// Status lines of the compared symbols: in the main pane below the volume, in panes of
    /// their own at the top.
    pub fn compared_legend(&self) -> Vec<CompareLegend> {
        let at = self.status_index();
        let mut row = if self.volume_listed { 2.0 } else { 1.0 };
        let mut out = Vec::with_capacity(self.compared.len());
        for c in &self.compared {
            let Some(pane) = self.compared_pane(c.id) else {
                continue;
            };
            let Some(rect) = self.layout.panes.get(pane).map(|p| p.rect) else {
                continue;
            };
            let mut y = rect.y + STATUS_INSET + STATUS_FONT_SIZE / 2.0;
            if pane == 0 {
                y += row * STATUS_ROW_HEIGHT;
                row += 1.0;
            }
            let mut values = Vec::new();
            let (status, failed) = match &c.error {
                Some(e) => (Some(e.clone()), true),
                None if !c.loaded => (Some("Loading\u{2026}".to_owned()), false),
                None if c.bars.is_empty() => (Some("No bars here".to_owned()), false),
                None => (None, false),
            };
            if c.style.visible
                && status.is_none()
                && let Some(i) = at
            {
                let v = self.lookup(c, i, i).pop().unwrap_or(f64::NAN);
                let mut put = |text: String| {
                    values.push(LegendValue {
                        text,
                        color: c.style.color.with_alpha(1.0),
                    });
                };
                put(c.format_price(v));
                if c.style.scale == CompareScale::Percent
                    && let Some(p) = c.percent(v)
                {
                    put(format!("{}{p:.2}%", if p > 0.0 { "+" } else { "" }));
                }
            }
            let gap = STATUS_FONT_SIZE * 0.602;
            let width = text_width(&c.style.title, STATUS_FONT_SIZE)
                + values
                    .iter()
                    .map(|v| gap + text_width(&v.text, STATUS_FONT_SIZE))
                    .sum::<f64>()
                + status
                    .iter()
                    .map(|s| gap + text_width(s, STATUS_FONT_SIZE))
                    .sum::<f64>();
            out.push(CompareLegend {
                id: c.id,
                pane,
                rect: Rect::new(
                    STATUS_INSET - 4.0,
                    y - STATUS_ROW_HEIGHT / 2.0,
                    (width + 8.0).min(rect.w),
                    STATUS_ROW_HEIGHT,
                ),
                y,
                title: c.style.title.clone(),
                values,
                status,
                failed,
                visible: c.style.visible,
            });
        }
        out
    }

    /// The compared symbol whose status line contains (x, y), if any.
    pub fn compared_at(&self, x: f64, y: f64) -> Option<CompareId> {
        self.compared_legend()
            .into_iter()
            .find(|e| e.rect.contains(x, y))
            .map(|e| e.id)
    }

    /// Labels on the price axes with the latest value of every visible compared symbol. In
    /// a window of history there is no latest value.
    pub fn compared_axis_labels(&self) -> Vec<AxisValueLabel> {
        if self.windowed() {
            return Vec::new();
        }
        self.compared
            .iter()
            .filter(|c| c.style.visible)
            .filter_map(|c| {
                let pane = self.compared_pane(c.id)?;
                let l = self.layout.panes.get(pane)?;
                let v = c.window.last;
                let y = l.rect.y + self.pane_price_scale(pane)?.price_to_y(c.on_scale(v));
                if !v.is_finite() || !(l.rect.y..=l.rect.bottom()).contains(&y) {
                    return None;
                }
                let label = match c.style.scale {
                    CompareScale::Percent => format!("{:.2}%", c.percent(v)?),
                    _ => c.format_price(v),
                };
                Some(AxisValueLabel {
                    pane,
                    y,
                    label,
                    color: c.style.color.with_alpha(1.0),
                })
            })
            .collect()
    }

    /// The lines.
    pub(crate) fn draw_compared(&self, p: &Painter, layer: &mut Layer) {
        for c in self.compared.iter().filter(|c| c.style.visible) {
            let Some(pane) = self.compared_pane(c.id) else {
                continue;
            };
            let (Some(pl), Some(scale)) =
                (self.layout.panes.get(pane), self.pane_price_scale(pane))
            else {
                continue;
            };
            let point = |i: usize, v: f64| self.compare_point(p, scale, pl.rect.y, c, i, v);
            let mut mesh = Mesh::new(&mut layer.tris, p.clip(&pl.rect));
            let width = (LINE_WIDTH * p.s).round().max(1.0);
            // Values are missing only before the first bar, but a bad one leaves a gap.
            for run in runs(&c.window.values) {
                let pts: Vec<_> = run
                    .clone()
                    .map(|k| point(c.window.from + k, c.window.values[k]))
                    .collect();
                mesh.polyline(&pts, &vec![c.style.color; pts.len()], width);
            }
        }
    }

    fn compare_point(
        &self,
        p: &Painter,
        scale: &PriceScale,
        top: f64,
        c: &Compared,
        i: usize,
        v: f64,
    ) -> (f64, f64) {
        (
            self.time.index_to_x(i as f64) * p.s,
            (top + scale.price_to_y(c.on_scale(v))) * p.s,
        )
    }
}

/// Ranges of finite values.
fn runs(values: &[f64]) -> Vec<std::ops::Range<usize>> {
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    for (i, v) in values.iter().enumerate() {
        if !v.is_finite() {
            continue;
        }
        match out.last_mut() {
            Some(r) if r.end == i => r.end = i + 1,
            _ => out.push(i..i + 1),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::tests::{HOUR, T0, chart, sample_bars};
    use crate::chart_type::{BoxSize, ChartType};
    use crate::price_scale::PriceScaleMode;
    use crate::scene::{LAYER_INDICATORS, tests::all_inside};

    const DAY: i64 = 24 * HOUR;

    fn bar(time: i64, close: f64) -> Bar {
        Bar {
            time,
            open: close,
            high: close,
            low: close,
            close,
            volume: 1.0,
        }
    }

    fn info(ticker: &str, timezone: &str, session: &str) -> SymInfo {
        SymInfo {
            ticker: ticker.into(),
            prefix: "X".into(),
            timezone: timezone.into(),
            session: session.into(),
            ..SymInfo::default()
        }
    }

    fn style(scale: CompareScale) -> CompareStyle {
        CompareStyle {
            title: "Other".into(),
            color: Color::hex(0xFF9800),
            scale,
            visible: true,
            precision: Some(2),
        }
    }

    fn with(c: &mut Chart, scale: CompareScale, bars: Vec<Bar>) -> CompareId {
        let id = c.add_compared(style(scale), Some(info("O", "UTC", "24x7")));
        assert!(c.merge_compared_bars(id, bars));
        id
    }

    fn hourly(n: usize) -> Chart {
        let mut c = chart(n);
        c.set_script_context(info("TEST", "UTC", "24x7"), "60");
        c
    }

    #[test]
    fn values_are_matched_by_time_and_never_shift() {
        let mut c = hourly(6);
        // Hours 1, 2 and 5: 3 and 4 are missing, and it starts late.
        let id = with(
            &mut c,
            CompareScale::Percent,
            vec![
                bar(T0 + HOUR, 1.0),
                bar(T0 + 2 * HOUR, 2.0),
                bar(T0 + 5 * HOUR, 5.0),
            ],
        );
        let v: Vec<f64> = (0..6).map(|i| c.compared_value(id, i)).collect();
        assert!(v[0].is_nan());
        assert_eq!(&v[1..], [1.0, 2.0, 2.0, 2.0, 5.0]);
        // Older bars of the main symbol move the index, not the match.
        let older: Vec<Bar> = (1..=10).map(|i| bar(T0 - i * HOUR, 100.0)).collect();
        assert_eq!(c.prepend_bars(older), 10);
        assert_eq!(c.compared_value(id, 11), 1.0);
        assert_eq!(c.compared_value(id, 15), 5.0);
        // The missing page arrives later.
        c.merge_compared_bars(id, vec![bar(T0 + 3 * HOUR, 3.0), bar(T0 - HOUR, 0.5)]);
        assert_eq!(c.compared_value(id, 13), 3.0);
        assert_eq!(c.compared_value(id, 14), 3.0);
        assert_eq!(c.compared_value(id, 9), 0.5);
        assert_eq!(c.compared_value(id, 10), 0.5);
    }

    #[test]
    fn different_openings_use_the_last_closed_bar() {
        // A stock opens at half past, the coin on the hour.
        let half = HOUR / 2;
        let mut c = Chart::new(800.0, 600.0, 1.0);
        c.set_script_context(info("S", "UTC", "24x7"), "60");
        c.set_bars((0..3).map(|i| bar(T0 + half + i * HOUR, 10.0)).collect());
        let coin = |i: i64| bar(T0 + i * HOUR, i as f64);
        let id = with(&mut c, CompareScale::Price, (0..3).map(coin).collect());
        assert_eq!(c.compared_value(id, 0), 0.0);
        assert_eq!(c.compared_value(id, 1), 1.0);
        assert_eq!(c.compared_value(id, 2), 2.0);
        // Both latest bars are forming: the newest price.
        assert!(c.update_compared_bar(id, coin(3)));
        assert_eq!(c.compared_value(id, 2), 3.0);
        // The stock is closed, the coin goes on: its later prices do not count.
        assert!(c.update_compared_bar(id, coin(4)));
        assert_eq!(c.compared_value(id, 2), 2.0);
        assert!(!c.update_compared_bar(id, coin(3)));
    }

    #[test]
    fn daily_bars_match_by_trading_date() {
        // 2025-12-08 in New York is 05:00Z, in Tokyo 15:00Z the day before.
        let ny = |d: i64, v| bar(T0 + d * DAY + 5 * HOUR, v);
        let tokyo = |d: i64, v| bar(T0 + d * DAY - 9 * HOUR, v);
        let mut c = Chart::new(800.0, 600.0, 1.0);
        c.set_script_context(info("S", "America/New_York", "0930-1600"), "1D");
        c.set_bars((0..4).map(|d| ny(d, 10.0)).collect());
        let a = c.add_compared(
            style(CompareScale::Percent),
            Some(info("T", "Asia/Tokyo", "0900-1500")),
        );
        c.merge_compared_bars(a, (0..5).map(|d| tokyo(d, d as f64)).collect());
        let b = with(
            &mut c,
            CompareScale::Percent,
            (0..5).map(|d| bar(T0 + d * DAY, d as f64)).collect(),
        );
        for i in 0..4 {
            assert_eq!(c.compared_value(a, i), i as f64);
            assert_eq!(c.compared_value(b, i), i as f64);
        }
    }

    #[test]
    fn percent_starts_at_the_first_visible_bar() {
        let mut c = hourly(300);
        c.set_price_scale_mode(PriceScaleMode::Percentage);
        let bars: Vec<Bar> = sample_bars(300)
            .iter()
            .map(|b| bar(b.time, b.close * 7.0))
            .collect();
        let id = with(&mut c, CompareScale::Percent, bars);
        // The same moves: both lines are in the same place whatever the price.
        let (from, _) = c.time_scale().visible_range().unwrap();
        assert!(from > 0);
        let main = c.bars().last().unwrap().close;
        let base = c.bars()[from].close;
        let label = &c.compared_axis_labels()[0];
        assert_eq!(label.label, format!("{:.2}%", (main / base - 1.0) * 100.0));
        assert!((label.y - c.price_to_y(main)).abs() < 1e-6);
        let legend = c.compared_legend();
        assert_eq!(legend[0].id, id);
        assert_eq!(legend[0].values.len(), 2);
        // Scrolling moves the base.
        c.pan(300.0, 0.0);
        let (scrolled, _) = c.time_scale().visible_range().unwrap();
        assert!(scrolled < from);
        assert_ne!(
            c.compared_axis_labels().first(),
            Some(label).cloned().as_ref()
        );
    }

    #[test]
    fn price_scale_and_own_pane() {
        let mut c = hourly(300);
        let (_, before) = c.price_scale().price_range();
        let bars = |k: f64| -> Vec<Bar> {
            let b = sample_bars(300);
            b.iter().map(|b| bar(b.time, b.close * k)).collect()
        };
        let id = with(&mut c, CompareScale::Price, bars(3.0));
        assert!(c.price_scale().price_range().1 > before * 2.0);
        assert_eq!(c.compared_axis_labels()[0].pane, 0);
        // To a pane of its own and back.
        assert!(c.set_compared_style(id, style(CompareScale::Pane)));
        assert_eq!((c.pane_count(), c.compared_pane(id)), (2, Some(1)));
        assert!((c.price_scale().price_range().1 - before).abs() < 1e-6);
        assert!(c.pane_indicator(1).is_none());
        let l = c.compared_legend().remove(0);
        assert!(l.y > c.layout().panes[1].rect.y);
        assert_eq!(c.compared_at(20.0, l.y), Some(id));
        assert_eq!(l.values.len(), 1);
        let scene = c.scene();
        assert!(!scene.layers[LAYER_INDICATORS].tris.is_empty());
        assert!(all_inside(&scene));
        let hidden = CompareStyle {
            visible: false,
            ..style(CompareScale::Pane)
        };
        c.set_compared_style(id, hidden);
        assert_eq!(c.pane_count(), 2);
        assert!(c.scene().layers[LAYER_INDICATORS].tris.is_empty());
        assert!(c.compared_legend()[0].values.is_empty());
        assert!(c.compared_axis_labels().is_empty());
        assert!(c.remove_compared(id));
        assert_eq!(c.pane_count(), 1);
        assert!(!c.remove_compared(id));
    }

    #[test]
    fn rows_do_not_overlap_and_status_is_shown() {
        let mut c = hourly(50);
        let src = "//@version=6\nindicator(\"A\", overlay = true)\nplot(close)\n";
        c.add_indicator(src, Default::default()).unwrap();
        let id = c.add_compared(style(CompareScale::Percent), Some(info("O", "UTC", "24x7")));
        let l = c.compared_legend().remove(0);
        assert_eq!(l.status.as_deref(), Some("Loading\u{2026}"));
        assert!(!l.failed);
        let volume = c.volume_legend().unwrap().y;
        assert_eq!(l.y - volume, STATUS_ROW_HEIGHT);
        assert_eq!(c.legend()[0].y - l.y, STATUS_ROW_HEIGHT);
        assert!(!c.update_compared_bar(id, bar(T0, 1.0)), "nothing loaded");
        c.set_compared_error(id, "unknown symbol");
        assert!(c.compared_legend()[0].failed);
        c.clear_compared_bars(id);
        assert!(!c.compared_legend()[0].failed);
    }

    #[test]
    fn bricks_show_the_price_when_they_were_finished() {
        let mut c = Chart::new(800.0, 600.0, 1.0);
        c.set_script_context(info("S", "UTC", "24x7"), "60");
        c.set_chart_type(ChartType::Renko {
            size: BoxSize::Fixed { value: 10.0 },
            wicks: false,
        });
        // Bricks up at hours 2 (one) and 4 (two).
        let closes = [100.0, 104.0, 110.0, 112.0, 131.0, 133.0];
        let at = |i: usize, v: f64| bar(T0 + i as i64 * HOUR, v);
        c.set_bars(closes.iter().enumerate().map(|(i, v)| at(i, *v)).collect());
        let id = with(
            &mut c,
            CompareScale::Percent,
            (0..6).map(|i| at(i, i as f64)).collect(),
        );
        let n = c.bars().len();
        let v: Vec<f64> = (0..n).map(|i| c.compared_value(id, i)).collect();
        assert_eq!(v, [2.0, 4.0, 4.0, 5.0]);
    }

    #[test]
    fn a_bad_value_leaves_a_gap() {
        assert_eq!(runs(&[f64::NAN, 1.0, 2.0, f64::NAN, 3.0]), [1..3, 4..5]);
        assert!(runs(&[]).is_empty());
    }
}
