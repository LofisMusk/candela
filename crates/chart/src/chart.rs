//! The chart model: bars, scales, layout, crosshair and view operations.

use std::collections::BTreeMap;

use candela_model::{Bar, TimestampMs};
use candela_pine::{ChartContext, DataRequest, HostContext, Lit, Program, SymInfo};

use crate::appearance::Appearance;
use crate::chart_type::ChartType;
use crate::compare::{CompareId, CompareScale, Compared};
use crate::displayed::Displayed;
use crate::drawings::DrawingState;
use crate::indicator::{
    BarsChange, Indicator, IndicatorClock, IndicatorError, IndicatorId, compile_indicator,
};
use crate::input::InputState;
use crate::keymap::Action;
use crate::layout::{
    INDICATOR_PANE_WEIGHT, Layout, MAIN_PANE_WEIGHT, MIN_PANE_HEIGHT, MIN_PRICE_AXIS_WIDTH,
    price_axis_width,
};
use crate::price_scale::{PriceScale, PriceScaleMode, PriceTick};
use crate::replay::Replay;
use crate::requests::{RequestStore, RequestUpdate, SeriesKey, merge_request};
use crate::theme::{Theme, ThemeKind};
use crate::ticks::{TimeTick, auto_decimals, format_crosshair_time, format_fixed, time_ticks};
use crate::time_scale::TimeScale;
use crate::trading::TradingState;
use crate::view_link::Followed;

/// Minimum vertical distance between price axis labels (logical px).
pub const PRICE_TICK_SPACING: f64 = 36.0;
/// Minimum horizontal distance between time axis labels (logical px).
pub const TIME_TICK_SPACING: f64 = 72.0;
/// Zoom factor of one keyboard zoom step.
const KEY_ZOOM_FACTOR: f64 = 1.25;
const DAY_MS: i64 = 86_400_000;
/// More history is wanted when fewer than this many bars are left of the visible range.
pub const HISTORY_MARGIN_BARS: f64 = 50.0;
/// Margins (fraction of the pane height) of indicator pane price scales.
const INDICATOR_PANE_MARGIN: f64 = 0.1;

/// How numbers of a pane or indicator are formatted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueFormat {
    /// Like the main series (instrument precision or automatic).
    Price,
    /// Fixed number of decimals.
    Fixed(usize),
    /// Compact volume (`12.3K`, `4.56M`).
    Volume,
    /// Percent with the given decimals.
    Percent(usize),
    /// Two decimals for values of 1 and above, more for small values.
    Auto,
}

/// What a pane below the main pane belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PaneOwner {
    Indicator(IndicatorId),
    Compared(CompareId),
}

/// A pane below the main pane.
#[derive(Debug, Clone)]
pub(crate) struct SubPane {
    pub(crate) owner: PaneOwner,
    pub(crate) price: PriceScale,
    pub(crate) weight: f64,
}

#[derive(Debug, Clone, Copy, Default)]
struct HistoryState {
    in_flight: bool,
    exhausted: bool,
    /// The loaded bars end before the present ([`Chart::set_newer_available`]).
    newer: bool,
    newer_in_flight: bool,
    /// The user asked for the latest bar while `newer` is set.
    latest_wanted: bool,
}

/// Where the view ends, to carry it over to another timeframe. See [`Chart::view_end`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewEnd {
    /// Last instant of the bar at the right edge (UTC ms).
    pub time: TimestampMs,
    /// Whether the latest bar is on screen, so that the view follows new bars.
    pub live: bool,
}

/// Crosshair state, snapped to the nearest bar horizontally.
#[derive(Debug, Clone, PartialEq)]
pub struct Crosshair {
    /// X of the snapped bar centre (logical px).
    pub x: f64,
    /// Y of the pointer (logical px).
    pub y: f64,
    /// Bar index under the crosshair (may be past the latest bar).
    pub bar_index: i64,
    /// Pane under the pointer (`0` = main pane).
    pub pane: usize,
    /// Price (value of the pane's scale) at `y`.
    pub price: f64,
    /// Time of the snapped bar (extrapolated in the empty area).
    pub time: Option<TimestampMs>,
    /// Label for the price axis.
    pub price_label: String,
    /// Label for the time axis.
    pub time_label: String,
}

/// The last price marker on the price axis.
#[derive(Debug, Clone, PartialEq)]
pub struct LastPrice {
    /// Close of the latest bar.
    pub price: f64,
    /// Y of the price (logical px).
    pub y: f64,
    /// Whether the latest bar is rising (close >= open); picks the `up`/`down` colour.
    pub up: bool,
    /// Formatted label.
    pub label: String,
}

/// A chart with a main pane (candles plus a volume overlay and overlay indicators),
/// indicator panes stacked below it, price axes and a shared time axis.
///
/// All coordinates are logical pixels with the origin at the chart's top-left corner. Every
/// mutation marks the chart dirty; the host renders when [`Chart::is_dirty`] is true and
/// then calls [`Chart::mark_clean`] (the renderer does this for you).
#[derive(Debug)]
pub struct Chart {
    /// The symbol's bars, as set by the host.
    pub(crate) source: Vec<Bar>,
    /// The bars on the chart, calculated from `source` (see `displayed.rs`).
    pub(crate) bars: Vec<Bar>,
    /// The latest source bar got its final (closed) update.
    pub(crate) last_closed: bool,
    pub(crate) chart_type: ChartType,
    pub(crate) displayed: Displayed,
    pub(crate) theme: Theme,
    appearance: Appearance,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) scale_factor: f64,
    pub(crate) layout: Layout,
    pub(crate) time: TimeScale,
    pub(crate) price: PriceScale,
    pub(crate) volume_visible: bool,
    /// Whether the volume overlay has a status line (`false` = removed from the chart).
    pub(crate) volume_listed: bool,
    pub(crate) volume_max: f64,
    pub(crate) price_precision: Option<usize>,
    pub(crate) title: String,
    pub(crate) apple_keys: bool,
    /// Pointer position driving the crosshair; `None` hides it.
    pub(crate) pointer: Option<(f64, f64)>,
    /// Time under the crosshair of another chart; a pointer on this one wins.
    pub(crate) linked_time: Option<TimestampMs>,
    /// The user moved the view since the last [`Chart::take_view_move`].
    pub(crate) view_moved: bool,
    /// The view of another chart this one follows, until the user moves it.
    pub(crate) followed: Option<Followed>,
    /// Last tap on a Pine label or table cell with a tooltip (logical px).
    pub(crate) pine_tap: Option<(f64, f64)>,
    pub(crate) crosshair: Option<Crosshair>,
    pub(crate) input: InputState,
    pub(crate) dirty: bool,
    pub(crate) indicators: Vec<Indicator>,
    pub(crate) sub_panes: Vec<SubPane>,
    pub(crate) main_weight: f64,
    pub(crate) drawings: DrawingState,
    pub(crate) trading: TradingState,
    next_indicator: u32,
    /// Other symbols drawn over the same time.
    pub(crate) compared: Vec<Compared>,
    pub(crate) next_compared: u32,
    pub(crate) replay: Option<Replay>,
    pub(crate) picking_replay: bool,
    pub(crate) script_host: HostContext,
    /// Chart facts for scripts (`chart.bg_color`, `chart.fg_color`); bar facts are
    /// filled in per indicator.
    pub(crate) script_chart: ChartContext,
    indicator_clock: Option<IndicatorClock>,
    history: HistoryState,
    /// Data pushed for the indicators' `request.*` calls.
    pub(crate) requests: RequestStore,
    /// Price scale state last returned by [`Chart::take_price_scale_change`].
    scale_reported: Option<PriceScaleState>,
}

/// Mode, inversion and auto-scale of the chart's price scales, as a host shows them (the
/// `%` / `log` / `auto` buttons). See [`Chart::price_scale_state`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceScaleState {
    /// Mode of the main pane's scale.
    pub mode: PriceScaleMode,
    /// Whether the main pane's scale is upside down.
    pub inverted: bool,
    /// Whether the main pane's range follows the visible bars.
    pub auto_scale: bool,
    /// Auto-scale of every pane, main pane first (`pane_auto_scale[0] == auto_scale`).
    pub pane_auto_scale: Vec<bool>,
}

impl Chart {
    /// An empty chart of `width` x `height` logical pixels. `scale_factor` is the device
    /// pixel ratio (physical pixels per logical pixel).
    pub fn new(width: f64, height: f64, scale_factor: f64) -> Self {
        let layout = Layout::compute(width, height, MIN_PRICE_AXIS_WIDTH);
        let (pane_w, pane_h) = (layout.pane.w, layout.pane.h);
        let mut chart = Self {
            source: Vec::new(),
            bars: Vec::new(),
            last_closed: false,
            chart_type: ChartType::default(),
            displayed: Displayed::default(),
            theme: Theme::dark(),
            appearance: Appearance::default(),
            width: width.max(0.0),
            height: height.max(0.0),
            scale_factor: sanitize_scale(scale_factor),
            layout,
            time: TimeScale::new(pane_w),
            price: PriceScale::new(pane_h),
            volume_visible: true,
            volume_listed: true,
            volume_max: 0.0,
            price_precision: None,
            title: String::new(),
            apple_keys: false,
            pointer: None,
            linked_time: None,
            pine_tap: None,
            crosshair: None,
            input: InputState::default(),
            dirty: true,
            indicators: Vec::new(),
            sub_panes: Vec::new(),
            main_weight: MAIN_PANE_WEIGHT,
            drawings: DrawingState::default(),
            trading: TradingState::default(),
            next_indicator: 1,
            compared: Vec::new(),
            next_compared: 1,
            replay: None,
            picking_replay: false,
            script_host: HostContext::default(),
            script_chart: script_chart(&Theme::dark()),
            indicator_clock: None,
            history: HistoryState::default(),
            requests: RequestStore::new(),
            scale_reported: None,
            view_moved: false,
            followed: None,
        };
        chart.relayout();
        chart
    }

    // ----- data -----------------------------------------------------------------------

    /// Replaces all bars. Bars are sorted by time and duplicates keep the last one. The view
    /// keeps its bar spacing, scrolls to the latest bar and turns auto-scale back on.
    pub fn set_bars(&mut self, mut bars: Vec<Bar>) {
        bars.sort_by_key(|b| b.time);
        bars.reverse();
        bars.dedup_by_key(|b| b.time);
        bars.reverse();
        self.source = bars;
        self.last_closed = false;
        self.followed = None;
        self.history = HistoryState::default();
        if let Some(r) = &mut self.replay {
            r.new_series();
        }
        self.split_source();
        self.reset_displayed();
        self.time.scroll_to_latest();
        self.auto_scale_all();
        self.relayout();
    }

    /// Builds the displayed bars and runs the indicators again from the first bar.
    pub(crate) fn reset_displayed(&mut self) {
        self.displayed = Displayed::default();
        self.rebuild();
        self.time.set_bar_count(self.bars.len());
        self.sync_indicators(BarsChange::All);
    }

    /// Inserts bars older than the first one (history paging). Bars at or after the
    /// current first bar are ignored. The visible range stays where it is (the view is
    /// anchored to the latest bar; for chart types without time, to the bar at the right
    /// edge), indicators are recalculated from the new first bar, and
    /// a pending history request is cleared. Prepending nothing means the start of the
    /// history was reached: no more requests are made until [`Chart::set_bars`]. Returns the
    /// number of bars inserted.
    pub fn prepend_bars(&mut self, mut bars: Vec<Bar>) -> usize {
        self.history.in_flight = false;
        if let Some(first) = self.source.first() {
            let first = first.time;
            bars.retain(|b| b.time < first);
        }
        bars.sort_by_key(|b| b.time);
        bars.reverse();
        bars.dedup_by_key(|b| b.time);
        bars.reverse();
        let n = bars.len();
        if n == 0 {
            self.history.exhausted = true;
            self.dirty = true;
            return 0;
        }
        bars.append(&mut self.source);
        self.source = bars;
        if self.chart_type.is_timeless() {
            self.source_prepended(n);
            self.keep_following();
            self.relayout();
            return n;
        }
        self.rebuild();
        self.time.set_bar_count(self.bars.len());
        for ind in &mut self.indicators {
            ind.bars_prepended(n);
        }
        self.sync_indicators(BarsChange::All);
        self.keep_following();
        self.relayout();
        n
    }

    /// Tells the chart that its bars end before the present: the host loaded a window of
    /// history (go to a date) instead of the latest bars. The chart then asks for newer bars
    /// ([`Chart::take_newer_request`]) and ignores live updates, which would leave a gap.
    /// Reset by [`Chart::set_bars`].
    pub fn set_newer_available(&mut self, newer: bool) {
        self.history.newer = newer;
        self.history.newer_in_flight = false;
        self.history.latest_wanted = false;
    }

    /// Whether the loaded bars end before the present.
    pub fn newer_available(&self) -> bool {
        self.history.newer
    }

    /// Whether the last bar on the chart is just the end of a window of history. The last
    /// one of a replay is its present.
    pub(crate) fn windowed(&self) -> bool {
        self.history.newer && self.replay.is_none()
    }

    /// The user wants to see the latest bar: in a window of history it has to be loaded.
    pub(crate) fn want_latest(&mut self) {
        self.history.latest_wanted = self.windowed();
    }

    /// Asks whether newer bars should be loaded (see [`Chart::set_newer_available`]):
    /// returns the time of the last bar when the view comes within
    /// [`HISTORY_MARGIN_BARS`] of it, at most once per request. Pending until
    /// [`Chart::append_bars`] or [`Chart::newer_request_failed`].
    pub fn take_newer_request(&mut self) -> Option<TimestampMs> {
        let h = &self.history;
        if !h.newer || h.newer_in_flight || self.layout.pane.w <= 0.0 {
            return None;
        }
        if let Some(wanted) = self.replay_wants_newer() {
            self.history.newer_in_flight = wanted.is_some();
            return wanted;
        }
        let last = self.source.last()?.time;
        let edge = self.time.x_to_index(self.layout.pane.w);
        if edge < self.bars.len() as f64 - 1.0 - HISTORY_MARGIN_BARS {
            return None;
        }
        self.history.newer_in_flight = true;
        Some(last)
    }

    /// The request for newer bars failed; a new one may be made.
    pub fn newer_request_failed(&mut self) {
        self.history.newer_in_flight = false;
    }

    /// Adds bars after the last one, keeping the visible range where it is, and answers the
    /// pending request. Bars up to the current last one are ignored. `reached_latest` ends
    /// the window: live updates apply again. Returns the number of bars added.
    pub fn append_bars(&mut self, mut bars: Vec<Bar>, reached_latest: bool) -> usize {
        self.history.newer_in_flight = false;
        if reached_latest {
            self.history.newer = false;
            self.history.latest_wanted = false;
        }
        if let Some(last) = self.last_loaded() {
            bars.retain(|b| b.time > last);
        }
        bars.sort_by_key(|b| b.time);
        bars.reverse();
        bars.dedup_by_key(|b| b.time);
        bars.reverse();
        let n = bars.len();
        if n > 0 && self.replay.is_some() {
            self.append_waiting(bars);
        } else if n > 0 {
            self.source.append(&mut bars);
            self.last_closed = false;
            self.source_appended_behind();
        }
        self.keep_following();
        self.relayout();
        n
    }

    /// Whether the user asked for the latest bar (`Alt+R`, "scroll to latest") while it is
    /// not loaded: the host should load the latest bars. Take semantics.
    pub fn take_latest_request(&mut self) -> bool {
        std::mem::take(&mut self.history.latest_wanted)
    }

    /// Asks whether older bars should be loaded: returns the time of the first bar when the
    /// user scrolled within [`HISTORY_MARGIN_BARS`] of it, at most once per request. The
    /// request stays pending (no further `Some`) until [`Chart::prepend_bars`] or
    /// [`Chart::history_request_failed`] is called; hosts can poll this every frame.
    pub fn take_history_request(&mut self) -> Option<TimestampMs> {
        if self.history.in_flight || self.history.exhausted || !self.wants_history() {
            return None;
        }
        if !self.may_page() {
            return None;
        }
        self.history.in_flight = true;
        self.source.first().map(|b| b.time)
    }

    /// Whether the visible range is close enough to the first bar to want older bars
    /// (ignores pending requests).
    pub fn wants_history(&self) -> bool {
        !self.source.is_empty()
            && self.layout.pane.w > 0.0
            && self.time.x_to_index(0.0) < HISTORY_MARGIN_BARS
    }

    /// The history request failed; a new one may be made.
    pub fn history_request_failed(&mut self) {
        self.history.in_flight = false;
    }

    /// Whether a history request is pending.
    pub fn history_request_pending(&self) -> bool {
        self.history.in_flight
    }

    /// Updates the latest bar (same time) or appends a new one (later time) with a
    /// forming (unconfirmed) update. Older bars are ignored and `false` is returned.
    pub fn update_last_bar(&mut self, bar: Bar) -> bool {
        self.update_bar(bar, false)
    }

    /// Like [`Chart::update_last_bar`], with `closed = true` for the bar's final update:
    /// indicators then run the bar's closing (confirmed) update at once instead of when the
    /// next bar arrives. Updates of a bar after its close are ignored (`false`).
    pub fn update_bar(&mut self, bar: Bar, closed: bool) -> bool {
        if self.history.newer {
            return false;
        }
        if self.replay.is_some() {
            return self.update_waiting(bar, closed);
        }
        match self.source.last_mut() {
            Some(last) if last.time == bar.time => {
                if self.last_closed {
                    return false;
                }
                *last = bar;
                self.last_closed = closed;
                self.source_updated(false);
            }
            Some(last) if last.time > bar.time => return false,
            Some(_) => {
                self.source.push(bar);
                self.last_closed = closed;
                self.source_updated(true);
            }
            None => {
                self.last_closed = closed;
                self.source.push(bar);
                self.rebuild();
                self.time.set_bar_count(self.bars.len());
                self.time.scroll_to_latest();
                self.sync_indicators(BarsChange::All);
            }
        }
        self.relayout();
        true
    }

    // ----- indicators -----------------------------------------------------------------

    /// Compiles `source` and adds it as an indicator with the given input values (by input
    /// id; missing ones use the defaults). Overlay scripts draw on the main pane, others get
    /// a new pane at the bottom. Compile errors are returned; runtime errors are kept on the
    /// indicator ([`Indicator::error`]).
    pub fn add_indicator(
        &mut self,
        source: &str,
        inputs: BTreeMap<u32, Lit>,
    ) -> Result<IndicatorId, Vec<IndicatorError>> {
        let program = compile_indicator(source)?;
        Ok(self.add_indicator_program(source, program, inputs))
    }

    /// [`Chart::add_indicator`] for a program the host compiled itself, e.g. with
    /// [`candela_pine::compile_with`] to resolve library imports. `source` is the
    /// program's source (status line, logs and error positions refer to it).
    pub fn add_indicator_program(
        &mut self,
        source: &str,
        program: Program,
        inputs: BTreeMap<u32, Lit>,
    ) -> IndicatorId {
        let id = IndicatorId(self.next_indicator);
        self.next_indicator += 1;
        let mut ind = Indicator::new(id, source, program, inputs);
        ind.sync_with(
            &self.bars,
            BarsChange::All,
            &self.script_host,
            &self.script_chart,
            self.indicator_clock,
            &self.requests,
        );
        if !ind.overlay() {
            self.add_sub_pane(PaneOwner::Indicator(id));
        }
        self.indicators.push(ind);
        self.relayout_panes();
        id
    }

    /// Adds a pane at the bottom.
    pub(crate) fn add_sub_pane(&mut self, owner: PaneOwner) {
        let mut price = PriceScale::new(0.0);
        price.set_margins(INDICATOR_PANE_MARGIN, INDICATOR_PANE_MARGIN);
        // New panes get the default share of the current main pane height.
        let weight = INDICATOR_PANE_WEIGHT * self.main_weight;
        self.sub_panes.push(SubPane {
            owner,
            price,
            weight,
        });
    }

    pub(crate) fn remove_sub_pane(&mut self, owner: PaneOwner) {
        self.sub_panes.retain(|p| p.owner != owner);
    }

    /// The pane that belongs to `owner`.
    pub(crate) fn pane_of(&self, owner: PaneOwner) -> Option<usize> {
        let i = self.sub_panes.iter().position(|p| p.owner == owner)?;
        Some(i + 1)
    }

    /// Removes an indicator (and its pane). Returns `false` for an unknown id.
    pub fn remove_indicator(&mut self, id: IndicatorId) -> bool {
        let Some(i) = self.indicators.iter().position(|x| x.id() == id) else {
            return false;
        };
        self.indicators.remove(i);
        self.remove_sub_pane(PaneOwner::Indicator(id));
        self.relayout_panes();
        true
    }

    /// Replaces an indicator's input values and recalculates it.
    pub fn set_indicator_inputs(&mut self, id: IndicatorId, inputs: BTreeMap<u32, Lit>) -> bool {
        let (bars, host, chart, clock, requests) = (
            &self.bars,
            &self.script_host,
            &self.script_chart,
            self.indicator_clock,
            &self.requests,
        );
        let Some(ind) = self.indicators.iter_mut().find(|x| x.id() == id) else {
            return false;
        };
        ind.set_inputs(inputs);
        ind.sync_with(bars, BarsChange::All, host, chart, clock, requests);
        self.relayout();
        true
    }

    /// Shows or hides an indicator (a hidden indicator keeps its pane and status line).
    pub fn set_indicator_visible(&mut self, id: IndicatorId, visible: bool) -> bool {
        let Some(ind) = self.indicators.iter_mut().find(|x| x.id() == id) else {
            return false;
        };
        ind.set_visible(visible);
        self.relayout();
        true
    }

    /// The indicator with `id`.
    pub fn indicator(&self, id: IndicatorId) -> Option<&Indicator> {
        self.indicators.iter().find(|x| x.id() == id)
    }

    /// All indicators in the order they were added.
    pub fn indicators(&self) -> &[Indicator] {
        &self.indicators
    }

    /// Pane an indicator draws in (`0` = main pane).
    pub fn indicator_pane(&self, id: IndicatorId) -> Option<usize> {
        if self.indicator(id)?.overlay() {
            return Some(0);
        }
        self.pane_of(PaneOwner::Indicator(id))
    }

    /// Symbol information and timeframe passed to scripts (`syminfo.*`, `timeframe.*`).
    /// Recalculates all indicators.
    pub fn set_script_context(&mut self, syminfo: SymInfo, timeframe: impl Into<String>) {
        self.trading.context_tick = Some(syminfo.mintick).filter(|t| t.is_finite() && *t > 0.0);
        let new_tick = syminfo.mintick != self.script_host.syminfo.mintick;
        self.script_host.syminfo = syminfo;
        self.script_host.timeframe = timeframe.into();
        // Session and time zone decide which bars a replay knows.
        if self.resplit() {
            self.reset_displayed();
        } else if new_tick && self.chart_type.is_timeless() {
            // Box sizes from the ATR are rounded to the tick size.
            self.rebuild_in_place();
        } else {
            self.sync_indicators(BarsChange::All);
        }
        self.relayout();
    }

    /// A wall clock (UTC ms since the Unix epoch) used to stop scripts that run too long
    /// and as Pine's `timenow` (taken at each recalculation and live update). Without one
    /// only Pine's deterministic step limits apply and `timenow` is the bar's time.
    pub fn set_indicator_clock(&mut self, clock: Option<IndicatorClock>) {
        self.indicator_clock = clock;
    }

    pub(crate) fn sync_indicators(&mut self, change: BarsChange) {
        if change == BarsChange::All {
            self.cut_requests();
        }
        for ind in &mut self.indicators {
            ind.sync_with(
                &self.bars,
                change,
                &self.script_host,
                &self.script_chart,
                self.indicator_clock,
                &self.requests,
            );
        }
    }

    // ----- requested data (request.security) --------------------------------------------

    /// Series that indicators request (`request.security`, `request.security_lower_tf`)
    /// and that are not loaded yet, one entry per series. Load each one (see
    /// [`DataRequest::lower`] for how much) and push it with [`Chart::set_request_bars`],
    /// or [`Chart::set_request_error`] when it cannot be loaded. Those indicators show
    /// "Loading …" in their status line until then.
    pub fn pending_requests(&self) -> Vec<DataRequest> {
        let mut out = Vec::new();
        for ind in &self.indicators {
            for r in ind.pending_requests() {
                if !self.requests.has(&(r.symbol.clone(), r.timeframe.clone())) {
                    merge_request(&mut out, r);
                }
            }
        }
        out
    }

    /// Every series the indicators request, one entry per series: keep them live with
    /// [`Chart::update_request_bar`], and reload them when older chart bars are prepended
    /// (requested contexts start at their own first bar).
    pub fn requested_series(&self) -> Vec<DataRequest> {
        let mut out = Vec::new();
        for ind in &self.indicators {
            for r in ind.requests().iter().chain(ind.pending_requests()) {
                merge_request(&mut out, r);
            }
        }
        out
    }

    /// Sets the bars of a requested series (oldest first; with `last_forming` the last bar
    /// is still forming) and recalculates the indicators that use it. `symbol` and
    /// `timeframe` as in [`Chart::pending_requests`] (`"D"` and `"1D"` are the same).
    /// Returns `false` for an invalid timeframe.
    pub fn set_request_bars(
        &mut self,
        symbol: &str,
        timeframe: &str,
        bars: Vec<Bar>,
        last_forming: bool,
    ) -> bool {
        let Some(key) = self.requests.set(symbol, timeframe, bars, last_forming) else {
            return false;
        };
        self.cut_requests();
        self.recompute_users(&key);
        true
    }

    /// A live update of a requested series (same rules as [`Chart::update_last_bar`]:
    /// the same time replaces the forming bar, a newer bar confirms it; `confirmed` marks
    /// a closed bar). The indicators using it recalculate their latest bar. Push it before
    /// the chart's own update for the same moment. Returns `false` when the update was
    /// dropped (series never set with [`Chart::set_request_bars`], or an older bar).
    pub fn update_request_bar(
        &mut self,
        symbol: &str,
        timeframe: &str,
        bar: Bar,
        confirmed: bool,
    ) -> bool {
        let Some(key) = self.requests.update(symbol, timeframe, bar, confirmed) else {
            return false;
        };
        if self.replay.is_some() {
            // Not known yet; the replay shows it once its time has come.
            return false;
        }
        for ind in &mut self.indicators {
            if ind.uses_series(&key) {
                ind.request_bar_updated(&key, &bar, confirmed, &self.bars);
            }
        }
        self.relayout();
        true
    }

    /// Bars of a requested series that a replay reached.
    pub(crate) fn feed_request(&mut self, update: &RequestUpdate) {
        for ind in &mut self.indicators {
            if !ind.uses_series(&update.key) {
                continue;
            }
            let closed = update.closed.iter().map(|b| (b, true));
            for (bar, confirmed) in closed.chain(update.forming.iter().map(|b| (b, false))) {
                ind.request_bar_updated(&update.key, bar, confirmed, &self.bars);
            }
        }
    }

    /// Marks a requested series as unavailable (no provider for the symbol, unknown
    /// symbol, …). Scripts that need it stop with `message`, unless the call passes
    /// `ignore_invalid_symbol = true` (then it returns `na`).
    pub fn set_request_error(&mut self, symbol: &str, timeframe: &str, message: &str) -> bool {
        let Some(key) = self.requests.set_error(symbol, timeframe, message) else {
            return false;
        };
        self.recompute_users(&key);
        true
    }

    /// `syminfo.*` of a requested symbol (its session and time zone also decide when its
    /// bars close). Without it, the chart's symbol info is used with the ticker replaced.
    /// Recalculates the indicators that request that symbol.
    pub fn set_request_symbol_info(&mut self, symbol: &str, info: SymInfo) {
        let sym = self.requests.set_info(symbol, info);
        self.cut_requests();
        let keys: Vec<SeriesKey> = self
            .requested_series()
            .into_iter()
            .filter(|r| r.symbol == sym)
            .map(|r| (r.symbol, r.timeframe))
            .collect();
        for key in keys {
            self.recompute_users(&key);
        }
    }

    /// Drops all requested data (e.g. when the chart switches symbols). Indicators are
    /// not recalculated here; the following [`Chart::set_bars`] does that and lists the
    /// series again in [`Chart::pending_requests`].
    pub fn clear_request_data(&mut self) {
        self.requests.clear();
    }

    fn recompute_users(&mut self, key: &SeriesKey) {
        let mut any = false;
        for ind in &mut self.indicators {
            if ind.uses_series(key) {
                any = true;
                ind.sync_with(
                    &self.bars,
                    BarsChange::All,
                    &self.script_host,
                    &self.script_chart,
                    self.indicator_clock,
                    &self.requests,
                );
            }
        }
        if any {
            self.relayout();
        }
    }

    // ----- panes ----------------------------------------------------------------------

    /// Number of panes (main pane plus indicator panes).
    pub fn pane_count(&self) -> usize {
        1 + self.sub_panes.len()
    }

    /// Price scale of pane `i` (`0` = main pane).
    pub fn pane_price_scale(&self, i: usize) -> Option<&PriceScale> {
        if i == 0 {
            Some(&self.price)
        } else {
            self.sub_panes.get(i - 1).map(|p| &p.price)
        }
    }

    pub(crate) fn pane_price_scale_mut(&mut self, i: usize) -> Option<&mut PriceScale> {
        if i == 0 {
            Some(&mut self.price)
        } else {
            self.sub_panes.get_mut(i - 1).map(|p| &mut p.price)
        }
    }

    /// The indicator shown in pane `i` (`None` for the main pane and the pane of a compared
    /// symbol).
    pub fn pane_indicator(&self, i: usize) -> Option<&Indicator> {
        match self.sub_panes.get(i.checked_sub(1)?)?.owner {
            PaneOwner::Indicator(id) => self.indicator(id),
            PaneOwner::Compared(_) => None,
        }
    }

    /// Relative pane heights (main pane first).
    pub fn pane_weights(&self) -> Vec<f64> {
        std::iter::once(self.main_weight)
            .chain(self.sub_panes.iter().map(|p| p.weight))
            .collect()
    }

    /// Moves the separator above pane `i` (`i >= 1`) by `dy` logical px, resizing panes
    /// `i - 1` and `i` (each keeps at least [`MIN_PANE_HEIGHT`] when possible).
    pub fn drag_separator(&mut self, i: usize, dy: f64) {
        if i == 0 || i >= self.pane_count() || !dy.is_finite() {
            return;
        }
        let heights: Vec<f64> = self.layout.panes.iter().map(|p| p.rect.h).collect();
        let (a, b) = (heights[i - 1], heights[i]);
        let total = a + b;
        let min = MIN_PANE_HEIGHT.min(total / 2.0);
        let new_a = (a + dy).clamp(min, (total - min).max(min));
        let mut weights = heights;
        weights[i - 1] = new_a;
        weights[i] = total - new_a;
        self.main_weight = weights[0];
        for (p, w) in self.sub_panes.iter_mut().zip(&weights[1..]) {
            p.weight = *w;
        }
        self.relayout_panes();
    }

    /// Scales the price range of pane `i` by `factor` (turns its auto-scale off).
    pub fn scale_pane_price(&mut self, i: usize, factor: f64) {
        if let Some(scale) = self.pane_price_scale_mut(i) {
            scale.scale_range(factor);
            self.relayout();
        }
    }

    /// Turns auto-scale of pane `i` on or off.
    pub fn set_pane_auto_scale(&mut self, i: usize, auto: bool) {
        if let Some(scale) = self.pane_price_scale_mut(i) {
            scale.set_auto_scale(auto);
            self.relayout();
        }
    }

    /// How values of pane `i` are formatted.
    pub fn pane_format(&self, i: usize) -> ValueFormat {
        match i.checked_sub(1).and_then(|i| self.sub_panes.get(i)) {
            None => ValueFormat::Price,
            Some(p) => match p.owner {
                PaneOwner::Indicator(id) => self
                    .indicator(id)
                    .map_or(ValueFormat::Price, |ind| self.indicator_format(ind)),
                PaneOwner::Compared(id) => self.compared_format(id),
            },
        }
    }

    /// How an indicator's values are formatted (`format`/`precision` of `indicator()`).
    pub fn indicator_format(&self, ind: &Indicator) -> ValueFormat {
        let info = ind.info();
        let precision = info
            .precision
            .and_then(|p| usize::try_from(p).ok())
            .map(|p| p.min(12));
        match info.format.as_str() {
            "volume" => ValueFormat::Volume,
            "percent" => ValueFormat::Percent(precision.unwrap_or(2)),
            _ => match precision {
                Some(p) => ValueFormat::Fixed(p),
                None if ind.overlay() => ValueFormat::Price,
                None => match self.price_precision {
                    Some(p) => ValueFormat::Fixed(p),
                    None => ValueFormat::Auto,
                },
            },
        }
    }

    /// Formats `v` with `format` (`—` for `na`).
    pub fn format_value(&self, v: f64, format: ValueFormat) -> String {
        if !v.is_finite() {
            return "\u{2014}".to_owned();
        }
        match format {
            ValueFormat::Price => self.format_price(v),
            ValueFormat::Fixed(d) => format_fixed(v, d),
            ValueFormat::Volume => format_compact(v),
            ValueFormat::Percent(d) => {
                let mut s = format_fixed(v, d);
                s.push('%');
                s
            }
            ValueFormat::Auto => format_fixed(v, auto_decimals(v)),
        }
    }

    /// The bars on the chart, oldest first. For Heikin Ashi and the types without time
    /// they differ from the symbol's bars ([`Chart::source_bars`]).
    pub fn bars(&self) -> &[Bar] {
        &self.bars
    }

    // ----- appearance -----------------------------------------------------------------

    /// Switches between the dark and light theme.
    pub fn set_theme(&mut self, kind: ThemeKind) {
        self.apply_look(kind);
    }

    /// Replaces the user's changes to the look of the chart. What is not set follows the
    /// theme.
    pub fn set_appearance(&mut self, appearance: Appearance) {
        self.appearance = appearance;
        self.apply_look(self.theme.kind);
    }

    /// The user's changes to the look of the chart.
    pub fn appearance(&self) -> &Appearance {
        &self.appearance
    }

    fn apply_look(&mut self, kind: ThemeKind) {
        self.theme = self.appearance.theme(kind);
        let chart = script_chart(&self.theme);
        if chart != self.script_chart {
            // Scripts read `chart.bg_color` / `chart.fg_color`.
            self.script_chart = chart;
            self.sync_indicators(BarsChange::All);
        }
        self.dirty = true;
    }

    /// The active colours: the theme with the user's changes.
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// Fixed number of price decimals (from the instrument's tick size); `None` = automatic.
    pub fn set_price_precision(&mut self, decimals: Option<u32>) {
        self.price_precision = decimals.map(|d| d.min(12) as usize);
        self.relayout();
    }

    /// Text shown at the start of the status line (e.g. `BTCUSDT · 1h · BINANCE`).
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = title.into();
        self.dirty = true;
    }

    /// The status line title.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Shows or hides the volume overlay (its status line stays).
    pub fn set_volume_visible(&mut self, visible: bool) {
        self.volume_visible = visible;
        self.dirty = true;
    }

    /// Adds the volume overlay to the chart or removes it together with its status line.
    pub fn set_volume_listed(&mut self, listed: bool) {
        self.volume_listed = listed;
        self.dirty = true;
    }

    /// Whether the volume overlay is on the chart, shown or hidden.
    pub fn volume_listed(&self) -> bool {
        self.volume_listed
    }

    /// Whether the volume overlay is shown.
    pub fn volume_visible(&self) -> bool {
        self.volume_visible
    }

    /// Use ⌘ (true) or Ctrl (false) as the `Mod` key in shortcuts.
    pub fn set_apple_keymap(&mut self, apple: bool) {
        self.apple_keys = apple;
    }

    // ----- size and dirty state ---------------------------------------------------------

    /// Resizes the chart (logical px) and updates the device pixel ratio.
    pub fn resize(&mut self, width: f64, height: f64, scale_factor: f64) {
        self.width = width.max(0.0);
        self.height = height.max(0.0);
        self.scale_factor = sanitize_scale(scale_factor);
        let axis_w = self.layout.price_axis.w;
        self.apply_layout(axis_w);
        self.relayout();
    }

    /// Chart size in logical pixels.
    pub fn size(&self) -> (f64, f64) {
        (self.width, self.height)
    }

    /// Device pixel ratio.
    pub fn scale_factor(&self) -> f64 {
        self.scale_factor
    }

    /// Whether something changed since the last [`Chart::mark_clean`].
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Marks the current state as rendered.
    pub fn mark_clean(&mut self) {
        self.dirty = false;
    }

    /// Forces a redraw on the next frame.
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    // ----- model accessors --------------------------------------------------------------

    /// Current layout.
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The time scale.
    pub fn time_scale(&self) -> &TimeScale {
        &self.time
    }

    /// The price scale of the main pane.
    pub fn price_scale(&self) -> &PriceScale {
        &self.price
    }

    /// Largest volume among the visible bars.
    pub fn visible_volume_max(&self) -> f64 {
        self.volume_max
    }

    /// The crosshair, when visible.
    pub fn crosshair(&self) -> Option<&Crosshair> {
        self.crosshair.as_ref()
    }

    /// Bar shown in the status line (see [`Chart::status_index`]).
    pub fn status_bar(&self) -> Option<&Bar> {
        self.bars.get(self.status_index()?)
    }

    /// The last price marker: always the symbol's real price, whatever the chart type.
    /// `None` in a window of history: its last bar is not the latest.
    pub fn last_price(&self) -> Option<LastPrice> {
        if self.windowed() {
            return None;
        }
        let bar = self.source.last()?;
        Some(LastPrice {
            price: bar.close,
            y: self.price.price_to_y(bar.close),
            up: bar.close >= bar.open,
            label: self.format_axis_price(bar.close),
        })
    }

    /// Labelled price ticks for the current view.
    pub fn price_ticks(&self) -> Vec<PriceTick> {
        let mut ticks = self.price.ticks(PRICE_TICK_SPACING);
        if let Some(p) = self.price_precision
            && self.price.mode() != PriceScaleMode::Percentage
        {
            for t in &mut ticks {
                // never show more decimals than the instrument has
                let d = t.label.split('.').nth(1).map_or(0, str::len);
                if d > p {
                    t.label = format_fixed(t.price, p);
                }
            }
        }
        ticks
    }

    /// Labelled ticks of pane `i` (`0` = main pane), formatted for its indicator.
    pub fn pane_price_ticks(&self, i: usize) -> Vec<PriceTick> {
        if i == 0 {
            return self.price_ticks();
        }
        let Some(scale) = self.pane_price_scale(i) else {
            return Vec::new();
        };
        let mut ticks = scale.ticks(PRICE_TICK_SPACING);
        match self.pane_format(i) {
            ValueFormat::Volume => {
                for t in &mut ticks {
                    t.label = format_compact(t.price);
                }
            }
            ValueFormat::Percent(_) => {
                for t in &mut ticks {
                    t.label.push('%');
                }
            }
            _ => {}
        }
        ticks
    }

    /// Labelled time ticks for the current view.
    pub fn time_ticks(&self) -> Vec<TimeTick> {
        time_ticks(&self.bars, &self.time, TIME_TICK_SPACING)
    }

    /// Whether bars are shorter than a day (selects the crosshair time format).
    pub fn is_intraday(&self) -> bool {
        match self.source.as_slice() {
            [.., a, b] => b.time - a.time < DAY_MS || b.time % DAY_MS != 0,
            [b] => b.time % DAY_MS != 0,
            [] => false,
        }
    }

    // ----- conversions ------------------------------------------------------------------

    /// X (logical px) of time `t`, interpolated between bars and extrapolated outside them.
    pub fn time_to_x(&self, t: TimestampMs) -> Option<f64> {
        self.index_at(t).map(|i| self.time.index_to_x(i))
    }

    /// Time of the bar nearest to x (extrapolated outside the series).
    pub fn x_to_time(&self, x: f64) -> Option<TimestampMs> {
        self.time_at(self.time.x_to_bar(x))
    }

    /// Y (logical px) of a price in the main pane.
    pub fn price_to_y(&self, price: f64) -> f64 {
        self.price.price_to_y(price)
    }

    /// Price at y in the main pane.
    pub fn y_to_price(&self, y: f64) -> f64 {
        self.price.y_to_price(y)
    }

    /// Formats a price for axis labels (percent in percentage mode).
    pub fn format_axis_price(&self, price: f64) -> String {
        if self.price.mode() == PriceScaleMode::Percentage {
            let mut s = format_fixed(self.price.to_internal(price), 2);
            s.push('%');
            s
        } else {
            self.format_price(price)
        }
    }

    /// Formats a price with the instrument precision (or an automatic one).
    pub fn format_price(&self, price: f64) -> String {
        let reference = self.source.last().map_or(price, |b| b.close);
        let decimals = self
            .price_precision
            .unwrap_or_else(|| auto_decimals(reference));
        format_fixed(price, decimals)
    }

    // ----- view operations --------------------------------------------------------------

    /// Zooms the time scale by `factor` around `anchor_x`.
    pub fn zoom(&mut self, anchor_x: f64, factor: f64) {
        let before = self.time.clone();
        self.time.zoom(anchor_x, factor);
        self.time_moved_from(&before);
        self.relayout();
    }

    /// Pans by `dx`, `dy` pixels. A vertical move turns the main pane's auto-scale off.
    pub fn pan(&mut self, dx: f64, dy: f64) {
        let before = self.time.clone();
        self.time.pan(dx);
        self.time_moved_from(&before);
        self.price.pan(dy);
        self.relayout();
    }

    /// Pans the time scale by `dx` and pane `pane`'s price scale by `dy` (a vertical move
    /// turns that pane's auto-scale off).
    pub fn pan_pane(&mut self, pane: usize, dx: f64, dy: f64) {
        let before = self.time.clone();
        self.time.pan(dx);
        self.time_moved_from(&before);
        if let Some(scale) = self.pane_price_scale_mut(pane) {
            scale.pan(dy);
        }
        self.relayout();
    }

    /// Fits all bars into the pane, auto-scale on in every pane.
    pub fn fit(&mut self) {
        self.view_moved();
        self.time.fit();
        self.auto_scale_all();
        self.relayout();
    }

    /// Shows the bars from `from` (UTC ms) up to the latest one, auto-scale on in every
    /// pane (range buttons such as "1M" or "YTD"). Falls back to [`Chart::fit`] when `from` is before
    /// the first loaded bar.
    pub fn show_since(&mut self, from: TimestampMs) {
        let first = self.bars.partition_point(|b| b.time < from);
        if first == 0 {
            self.fit();
            return;
        }
        self.view_moved();
        self.time.fit_last(self.bars.len() - first);
        self.auto_scale_all();
        self.relayout();
    }

    /// Last instant of the bar at the right edge, and whether the view follows the latest
    /// bar. `None` without bars.
    pub fn view_end(&self) -> Option<ViewEnd> {
        let edge = self.time.x_to_index(self.layout.pane.w);
        // The bar whose cell reaches the edge; its end is the next bar's open time.
        let index = (edge - 0.5).round() as i64;
        let end = self.time_at(index + 1)?;
        Some(ViewEnd {
            time: end - 1,
            live: !self.windowed() && self.time.follows_latest(),
        })
    }

    /// Index of the bar open at `time` (for types without time: the last one finished by
    /// then): the last one at or before it, the first bar if `time` is older than all.
    pub(crate) fn bar_at_time(&self, time: TimestampMs) -> f64 {
        self.bars
            .partition_point(|b| b.time <= time)
            .saturating_sub(1) as f64
    }

    /// Scrolls so that the bar open at `time` is the last one at the right edge, keeping the
    /// bar spacing (the counterpart of [`Chart::view_end`]).
    pub fn scroll_to_view_end(&mut self, time: TimestampMs) {
        self.followed = None;
        self.time.align_right(self.bar_at_time(time));
        self.auto_scale_all();
        self.relayout();
    }

    /// Scrolls the bar open at `time` into the middle (go to date), keeping the spacing.
    pub fn center_on_time(&mut self, time: TimestampMs) {
        self.view_moved();
        self.time.center_on(self.bar_at_time(time));
        self.auto_scale_all();
        self.relayout();
    }

    /// Default spacing, latest bar in view, auto-scale on in every pane (`Alt+R`).
    pub fn reset_view(&mut self) {
        self.want_latest();
        self.view_moved();
        self.time.reset();
        self.auto_scale_all();
        self.relayout();
    }

    pub(crate) fn auto_scale_all(&mut self) {
        self.drawings.clear_zoom();
        self.price.set_auto_scale(true);
        for p in &mut self.sub_panes {
            p.price.set_auto_scale(true);
        }
    }

    /// Mode, inversion and auto-scale of the price scales.
    pub fn price_scale_state(&self) -> PriceScaleState {
        PriceScaleState {
            mode: self.price.mode(),
            inverted: self.price.inverted(),
            auto_scale: self.price.auto_scale(),
            pane_auto_scale: std::iter::once(self.price.auto_scale())
                .chain(self.sub_panes.iter().map(|p| p.price.auto_scale()))
                .collect(),
        }
    }

    /// The price scale state if it changed since the last call (the first call always
    /// returns it). Changes from any source count: user gestures (a vertical drag turns
    /// auto-scale off, a double click on the price axis turns it on), shortcuts and host
    /// calls. Hosts poll this once per frame to keep their `%` / `log` / `auto` buttons in
    /// step with the chart.
    pub fn take_price_scale_change(&mut self) -> Option<PriceScaleState> {
        let now = self.price_scale_state();
        if self.scale_reported.as_ref() == Some(&now) {
            return None;
        }
        self.scale_reported = Some(now.clone());
        Some(now)
    }

    /// Scrolls the latest bar back into its default position.
    pub fn scroll_to_latest(&mut self) {
        self.want_latest();
        self.view_moved();
        self.time.scroll_to_latest();
        self.relayout();
    }

    /// Sets the price scale mode.
    pub fn set_price_scale_mode(&mut self, mode: PriceScaleMode) {
        self.price.set_mode(mode);
        self.relayout();
    }

    /// Inverts the price scale or turns inversion off.
    pub fn set_inverted(&mut self, inverted: bool) {
        self.price.set_inverted(inverted);
        self.relayout();
    }

    /// Turns price auto-scale on or off.
    pub fn set_auto_scale(&mut self, auto: bool) {
        self.price.set_auto_scale(auto);
        self.relayout();
    }

    /// Scales the price range by `factor` around its centre (turns auto-scale off).
    pub fn scale_price(&mut self, factor: f64) {
        self.price.scale_range(factor);
        self.relayout();
    }

    /// Runs a keyboard action.
    pub fn apply(&mut self, action: Action) {
        let pane_w = self.layout.pane.w;
        let step = (pane_w * 0.05).max(self.time.bar_spacing());
        match action {
            Action::ScrollLeft => self.pan(step, 0.0),
            Action::ScrollRight => self.pan(-step, 0.0),
            Action::ZoomIn => self.zoom(pane_w, KEY_ZOOM_FACTOR),
            Action::ZoomOut => self.zoom(pane_w, 1.0 / KEY_ZOOM_FACTOR),
            Action::ResetView => self.reset_view(),
            Action::ScrollToLatest => self.scroll_to_latest(),
            Action::ToggleInvert => self.set_inverted(!self.price.inverted()),
            Action::ToggleLog => self.toggle_mode(PriceScaleMode::Logarithmic),
            Action::TogglePercent => self.toggle_mode(PriceScaleMode::Percentage),
            Action::Cancel => {
                if !self.cancel_trading_interaction() && !self.cancel_drawing_interaction() {
                    self.hide_crosshair();
                }
            }
            Action::DeleteDrawing => {
                self.delete_selected_drawing();
            }
            Action::SelectTool(tool) => self.select_tool_by_key(tool),
            Action::ToggleDrawingsHidden => self.toggle_drawings_hidden_by_key(),
        }
    }

    fn toggle_mode(&mut self, mode: PriceScaleMode) {
        let next = if self.price.mode() == mode {
            PriceScaleMode::Normal
        } else {
            mode
        };
        self.set_price_scale_mode(next);
    }

    /// Shows the crosshair for a pointer at (x, y); hidden outside the pane.
    pub fn set_crosshair(&mut self, x: f64, y: f64) {
        self.pointer = Some((x, y));
        self.update_crosshair();
        self.dirty = true;
    }

    /// Hides the crosshair.
    pub fn hide_crosshair(&mut self) {
        self.pointer = None;
        self.input.touch_crosshair = false;
        self.update_crosshair();
        self.dirty = true;
    }

    /// Marks the time under the crosshair of another chart: a vertical line at the bar open
    /// then, whose values the status lines show. `None` removes it. A pointer on this chart
    /// shows its own crosshair instead.
    pub fn link_crosshair(&mut self, time: Option<TimestampMs>) {
        if self.linked_time != time {
            self.linked_time = time;
            self.dirty = true;
        }
    }

    /// The bar at the linked time (may be past the latest one) and the x of its centre.
    /// `None` when it is not on screen.
    pub fn linked_bar(&self) -> Option<(i64, f64)> {
        let time = self.linked_time.filter(|_| self.crosshair.is_none())?;
        if time < self.bars.first()?.time {
            return None;
        }
        // The small step keeps rounding from ending up in the bar before.
        let index = (self.index_at(time)? + 1e-6).floor();
        let x = self.time.index_to_x(index);
        (0.0..=self.layout.pane.w)
            .contains(&x)
            .then_some((index as i64, x))
    }

    // ----- internals --------------------------------------------------------------------

    fn apply_layout(&mut self, price_axis_w: f64) {
        let weights = self.pane_weights();
        self.layout = Layout::compute_panes(self.width, self.height, price_axis_w, &weights);
        self.time.set_width(self.layout.pane.w);
        self.price.set_height(self.layout.pane.h);
        for (p, l) in self.sub_panes.iter_mut().zip(&self.layout.panes[1..]) {
            p.price.set_height(l.rect.h);
        }
    }

    /// Recomputes the pane layout after panes were added, removed or resized.
    pub(crate) fn relayout_panes(&mut self) {
        let axis_w = self.layout.price_axis.w;
        self.apply_layout(axis_w);
        self.relayout();
    }

    /// Recomputes everything derived from the view: auto-scale, axis width, crosshair.
    pub(crate) fn relayout(&mut self) {
        for _ in 0..2 {
            self.autoscale();
            self.update_crosshair();
            let w = self.required_axis_width();
            if (w - self.layout.price_axis.w).abs() < 0.5 {
                break;
            }
            self.apply_layout(w);
        }
        self.update_crosshair();
        self.dirty = true;
    }

    fn autoscale(&mut self) {
        self.update_compared(self.time.visible_range());
        let Some((from, to)) = self.time.visible_range() else {
            self.volume_max = 0.0;
            return;
        };
        let visible = &self.bars[from..=to];
        self.price.set_base_value(visible[0].close);
        for sp in &mut self.sub_panes {
            let range = match sp.owner {
                PaneOwner::Indicator(id) => self
                    .indicators
                    .iter()
                    .find(|x| x.id() == id)
                    .and_then(|ind| ind.value_range(from, to)),
                PaneOwner::Compared(id) => self
                    .compared
                    .iter()
                    .find(|c| c.id() == id)
                    .and_then(Compared::value_range),
            };
            if let (true, Some((lo, hi))) = (sp.price.auto_scale(), range) {
                sp.price.fit_prices(lo, hi);
            }
        }
        let (mut lo, mut hi, mut vol) = (f64::INFINITY, f64::NEG_INFINITY, 0.0f64);
        let closes = self.chart_type.closes_only();
        for b in visible {
            let (low, high) = if closes {
                (b.close, b.close)
            } else {
                (b.low, b.high)
            };
            if low.is_finite() {
                lo = lo.min(low);
            }
            if high.is_finite() {
                hi = hi.max(high);
            }
            if b.volume.is_finite() {
                vol = vol.max(b.volume);
            }
        }
        self.volume_max = vol;
        // A point & figure column can end some boxes away from the real price.
        if self.chart_type.is_timeless()
            && to + 1 == self.bars.len()
            && !self.windowed()
            && let Some(p) = self.source.last().map(|b| b.close)
            && p.is_finite()
        {
            lo = lo.min(p);
            hi = hi.max(p);
        }
        for ind in self.indicators.iter().filter(|x| x.overlay()) {
            if let Some((a, b)) = ind.value_range(from, to) {
                lo = lo.min(a);
                hi = hi.max(b);
            }
        }
        for c in &self.compared {
            if c.style().scale != CompareScale::Pane
                && let Some((a, b)) = c.value_range()
            {
                let (a, b) = (c.on_scale(a), c.on_scale(b));
                if a.is_finite() && b.is_finite() {
                    lo = lo.min(a);
                    hi = hi.max(b);
                }
            }
        }
        if self.price.auto_scale() && lo.is_finite() && hi.is_finite() {
            self.price.fit_prices(lo, hi);
        }
    }

    fn required_axis_width(&self) -> f64 {
        let mut labels: Vec<String> = self.price_ticks().into_iter().map(|t| t.label).collect();
        if let Some(lp) = self.last_price() {
            labels.push(lp.label);
        }
        for i in 1..self.pane_count() {
            labels.extend(self.pane_price_ticks(i).into_iter().map(|t| t.label));
        }
        labels.extend(self.indicator_axis_labels().into_iter().map(|l| l.label));
        labels.extend(self.compared_axis_labels().into_iter().map(|l| l.label));
        labels.extend(self.trading_line_layout().into_iter().map(|g| g.axis_label));
        if let Some(c) = &self.crosshair {
            labels.push(c.price_label.clone());
        }
        price_axis_width(labels.iter().map(String::as_str))
    }

    pub(crate) fn update_crosshair(&mut self) {
        self.crosshair = self.pointer.and_then(|(x, y)| {
            let pane = self
                .layout
                .panes
                .iter()
                .position(|p| p.rect.contains(x, y))?;
            let rect = self.layout.panes[pane].rect;
            let bar_index = self.time.x_to_bar(x);
            let price = self.pane_price_scale(pane)?.y_to_price(y - rect.y);
            let time = self.time_at(bar_index);
            let price_label = if pane == 0 {
                self.format_axis_price(price)
            } else {
                self.format_value(price, self.pane_format(pane))
            };
            Some(Crosshair {
                x: self.time.index_to_x(bar_index as f64),
                y,
                bar_index,
                pane,
                price,
                time,
                price_label,
                time_label: time
                    .map(|t| format_crosshair_time(t, self.is_intraday()))
                    .unwrap_or_default(),
            })
        });
    }
}

/// Compact number for volumes: `950`, `12.35K`, `4.57M`, `1.2B`.
pub fn format_compact(v: f64) -> String {
    let a = v.abs();
    let (div, suffix) = if a >= 1e12 {
        (1e12, "T")
    } else if a >= 1e9 {
        (1e9, "B")
    } else if a >= 1e6 {
        (1e6, "M")
    } else if a >= 1e3 {
        (1e3, "K")
    } else {
        (1.0, "")
    };
    let s = format!("{:.2}", v / div);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    let s = if s == "-0" { "0" } else { s };
    format!("{s}{suffix}")
}

fn sanitize_scale(s: f64) -> f64 {
    if s.is_finite() && s > 0.0 { s } else { 1.0 }
}

/// The theme colours scripts see as `chart.bg_color` / `chart.fg_color` (`0xRRGGBBAA`).
fn script_chart(theme: &Theme) -> ChartContext {
    let rgba = |c: crate::theme::Color| u32::from_be_bytes(c.to_rgba8());
    ChartContext {
        bg_color: Some(rgba(theme.bg_chart)),
        fg_color: Some(rgba(theme.text_primary)),
        ..ChartContext::default()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::input::PointerEvent;
    use crate::time_scale::DEFAULT_RIGHT_OFFSET;

    pub(crate) const HOUR: i64 = 3_600_000;
    pub(crate) const T0: i64 = 1_765_152_000_000; // 2025-12-08T00:00Z

    /// `n` hourly bars oscillating around 100.
    pub(crate) fn sample_bars(n: usize) -> Vec<Bar> {
        (0..n)
            .map(|i| {
                let base = 100.0 + (i as f64 * 0.3).sin() * 10.0;
                Bar {
                    time: T0 + i as i64 * HOUR,
                    open: base,
                    high: base + 2.0,
                    low: base - 2.0,
                    close: base + if i % 2 == 0 { 1.0 } else { -1.0 },
                    volume: 1000.0 + i as f64,
                }
            })
            .collect()
    }

    pub(crate) fn chart(n: usize) -> Chart {
        let mut c = Chart::new(800.0, 600.0, 1.0);
        c.set_bars(sample_bars(n));
        c
    }

    #[test]
    fn show_since_fits_the_requested_bars() {
        let mut c = chart(500);
        let from = c.bars()[400].time;
        c.show_since(from);
        let (lo, hi) = c.time_scale().visible_range().unwrap();
        assert_eq!(hi, 499);
        assert!((399..=401).contains(&lo), "visible from {lo}");
        // before the first bar: everything
        c.show_since(c.bars()[0].time - HOUR);
        assert_eq!(c.time_scale().visible_range().unwrap().0, 0);
        // after the last bar: nothing to show, no panic
        c.show_since(c.bars()[499].time + HOUR);
        assert!(c.time_scale().visible_range().is_some());
    }

    /// A hidden canvas (`display: none`, a collapsed panel) reports 0 x 0; nothing may panic.
    #[test]
    fn degenerate_sizes_do_not_panic() {
        for (w, h) in [
            (0.0, 0.0),
            (0.0, 600.0),
            (800.0, 0.0),
            (1.0, 1.0),
            (30.0, 20.0),
        ] {
            let mut c = Chart::new(w, h, 2.0);
            c.set_bars(sample_bars(50));
            c.reset_view();
            let _ = c.scene();
            c.pointer_move(crate::input::PointerEvent {
                id: 1,
                kind: crate::input::PointerKind::Mouse,
                button: crate::input::PointerButton::Primary,
                x: 5.0,
                y: 5.0,
                time_ms: 0.0,
                mods: Default::default(),
            });
            c.wheel(5.0, 5.0, 0.0, -120.0, Default::default());
            let _ = c.scene();
            c.resize(800.0, 600.0, 2.0);
            let _ = c.scene();
            c.resize(0.0, 0.0, 2.0);
            let _ = c.scene();
        }
    }

    #[test]
    fn set_bars_sorts_and_dedups() {
        let mut bars = sample_bars(5);
        bars.swap(0, 4);
        let mut dup = bars[2];
        dup.close = 1.0;
        bars.push(dup);
        let mut c = Chart::new(800.0, 600.0, 1.0);
        c.set_bars(bars);
        assert_eq!(c.bars().len(), 5);
        assert!(c.bars().windows(2).all(|w| w[0].time < w[1].time));
        assert_eq!(
            c.bars().iter().find(|b| b.time == dup.time).unwrap().close,
            1.0
        );
    }

    #[test]
    fn autoscale_fits_visible_bars() {
        let c = chart(500);
        let (from, to) = c.time_scale().visible_range().unwrap();
        let vis = &c.bars()[from..=to];
        let hi = vis.iter().map(|b| b.high).fold(f64::MIN, f64::max);
        let lo = vis.iter().map(|b| b.low).fold(f64::MAX, f64::min);
        let h = c.layout().pane.h;
        assert!((c.price_to_y(hi) - h * 0.1).abs() < 1e-6);
        assert!((c.price_to_y(lo) - h * 0.8).abs() < 1e-6);
        assert!(c.visible_volume_max() >= 1000.0);
    }

    #[test]
    fn update_last_bar_replaces_appends_and_ignores_old() {
        let mut c = chart(10);
        let mut last = *c.bars().last().unwrap();
        last.close = 123.0;
        assert!(c.update_last_bar(last));
        assert_eq!(c.bars().len(), 10);
        assert_eq!(c.last_price().unwrap().price, 123.0);
        last.time += HOUR;
        assert!(c.update_last_bar(last));
        assert_eq!(c.bars().len(), 11);
        assert_eq!(c.time_scale().bar_count(), 11);
        last.time -= 5 * HOUR;
        assert!(!c.update_last_bar(last));

        let mut empty = Chart::new(800.0, 600.0, 1.0);
        assert!(empty.update_last_bar(last));
        assert_eq!(empty.time_scale().bar_count(), 1);
    }
    #[test]
    fn closed_bars_ignore_later_updates() {
        let mut c = Chart::new(800.0, 600.0, 1.0);
        let bars = sample_bars(5);
        c.set_bars(bars.clone());
        let mut last = bars[4];
        assert!(c.update_bar(last, true));
        last.close += 1.0;
        assert!(!c.update_bar(last, false), "a late tick after the close");
        assert_eq!(c.bars[4].close, bars[4].close);
        last.time += HOUR;
        assert!(c.update_bar(last, false));
        assert!(c.update_bar(last, true));
        assert_eq!(c.bars.len(), 6);
    }

    #[test]
    fn conversions_roundtrip() {
        let c = chart(300);
        let t = c.bars()[250].time;
        let x = c.time_to_x(t).unwrap();
        assert_eq!(c.x_to_time(x), Some(t));
        assert_eq!(c.x_to_time(x + 2.0), Some(t));
        let y = c.price_to_y(101.5);
        assert!((c.y_to_price(y) - 101.5).abs() < 1e-9);
        // future area extrapolates
        let future = c.bars()[299].time + 3 * HOUR;
        let fx = c.time_to_x(future).unwrap();
        assert_eq!(c.x_to_time(fx), Some(future));
    }

    #[test]
    fn crosshair_snaps_to_bar_and_has_labels() {
        let mut c = chart(300);
        let bar_x = c.time_to_x(c.bars()[280].time).unwrap();
        c.set_crosshair(bar_x + 2.0, 200.0);
        let ch = c.crosshair().unwrap().clone();
        assert_eq!(ch.bar_index, 280);
        assert_eq!(ch.x, bar_x);
        assert_eq!(ch.y, 200.0);
        assert!((ch.price - c.y_to_price(200.0)).abs() < 1e-9);
        assert_eq!(ch.time, Some(c.bars()[280].time));
        assert_eq!(ch.price_label, c.format_price(ch.price));
        assert!(ch.time_label.ends_with(":00"), "{}", ch.time_label);
        assert_eq!(c.status_bar().unwrap().time, c.bars()[280].time);
        // outside the pane: hidden
        c.set_crosshair(c.layout().price_axis.x + 5.0, 200.0);
        assert!(c.crosshair().is_none());
        assert_eq!(c.status_bar().unwrap().time, c.bars()[299].time);
    }

    #[test]
    fn a_linked_crosshair_marks_the_bar_open_then() {
        let mut c = chart(200);
        let time = c.bars()[180].time;
        c.link_crosshair(Some(time + HOUR / 2));
        let (index, x) = c.linked_bar().unwrap();
        assert_eq!(index, 180);
        assert_eq!(x, c.time_scale().index_to_x(180.0));
        assert_eq!(c.status_index(), Some(180));
        assert!(c.crosshair().is_none(), "not a crosshair of its own");
        // Its own pointer wins.
        c.set_crosshair(c.time_scale().index_to_x(190.0), 200.0);
        assert_eq!(c.linked_bar(), None);
        assert_eq!(c.status_index(), Some(190));
        c.hide_crosshair();
        assert_eq!(c.status_index(), Some(180));
        // Off screen, before the first bar, and gone.
        c.link_crosshair(Some(c.bars()[0].time - HOUR));
        assert_eq!(c.linked_bar(), None);
        c.link_crosshair(Some(c.bars()[199].time + 100 * HOUR));
        assert_eq!(c.linked_bar(), None);
        assert_eq!(c.status_index(), Some(199));
        c.link_crosshair(None);
        assert_eq!(c.linked_bar(), None);
    }

    #[test]
    fn crosshair_follows_view_changes() {
        let mut c = chart(300);
        c.set_crosshair(400.0, 300.0);
        let before = c.crosshair().unwrap().bar_index;
        c.pan(60.0, 0.0);
        assert_eq!(c.crosshair().unwrap().bar_index, before - 10);
    }

    #[test]
    fn last_price_label_uses_candle_direction() {
        let c = chart(11); // last index 10: close = open + 1
        let lp = c.last_price().unwrap();
        assert!(lp.up);
        assert_eq!(lp.label, c.format_price(lp.price));
        assert!((lp.y - c.price_to_y(lp.price)).abs() < 1e-9);
        let c = chart(12);
        assert!(!c.last_price().unwrap().up);
    }

    #[test]
    fn price_precision_and_percent_labels() {
        let mut c = chart(50);
        c.set_price_precision(Some(1));
        assert_eq!(c.format_price(101.26), "101.3");
        assert!(
            c.price_ticks()
                .iter()
                .all(|t| t.label.split('.').nth(1).is_none_or(|d| d.len() <= 1))
        );
        c.set_price_scale_mode(PriceScaleMode::Percentage);
        let base = c.price_scale().base_value();
        assert_eq!(c.format_axis_price(base * 1.05), "5.00%");
    }

    #[test]
    fn keyboard_actions() {
        let mut c = chart(500);
        c.apply(Action::ZoomIn);
        assert!(c.time_scale().bar_spacing() > 6.0);
        c.apply(Action::ScrollLeft);
        assert!(c.time_scale().right_offset() < DEFAULT_RIGHT_OFFSET);
        c.apply(Action::ToggleLog);
        assert_eq!(c.price_scale().mode(), PriceScaleMode::Logarithmic);
        c.apply(Action::TogglePercent);
        assert_eq!(c.price_scale().mode(), PriceScaleMode::Percentage);
        c.apply(Action::TogglePercent);
        assert_eq!(c.price_scale().mode(), PriceScaleMode::Normal);
        c.apply(Action::ToggleInvert);
        assert!(c.price_scale().inverted());
        c.scale_price(2.0);
        assert!(!c.price_scale().auto_scale());
        c.apply(Action::ResetView);
        assert!(c.price_scale().auto_scale());
        assert_eq!(c.time_scale().bar_spacing(), 6.0);
        assert_eq!(c.time_scale().right_offset(), DEFAULT_RIGHT_OFFSET);
    }

    #[test]
    fn dirty_tracking() {
        let mut c = chart(10);
        assert!(c.is_dirty());
        c.mark_clean();
        assert!(!c.is_dirty());
        c.set_theme(ThemeKind::Light);
        assert!(c.is_dirty());
        assert_eq!(c.theme().kind, ThemeKind::Light);
    }

    #[test]
    fn axis_width_grows_for_long_prices() {
        let mut c = Chart::new(800.0, 600.0, 1.0);
        let narrow = c.layout().price_axis.w;
        let mut bars = sample_bars(100);
        for b in &mut bars {
            b.open *= 10_000.0;
            b.high *= 10_000.0;
            b.low *= 10_000.0;
            b.close *= 10_000.0;
        }
        c.set_bars(bars);
        assert!(c.layout().price_axis.w > narrow);
        assert_eq!(c.layout().pane.w + c.layout().price_axis.w, 800.0);
        assert_eq!(c.time_scale().width(), c.layout().pane.w);
    }

    #[test]
    fn resize_updates_layout_and_scales() {
        let mut c = chart(100);
        c.resize(1000.0, 400.0, 2.0);
        assert_eq!(c.scale_factor(), 2.0);
        assert_eq!(c.layout().size.w, 1000.0);
        assert_eq!(c.time_scale().width(), c.layout().pane.w);
        assert_eq!(c.price_scale().height(), c.layout().pane.h);
    }

    const RSI: &str = "//@version=6\nindicator(\"RSI\", precision = 2)\nplot(ta.rsi(close, 14), \"RSI\", color = #7E57C2)\nhline(70)\nhline(30)\n";
    const SMA: &str =
        "//@version=6\nindicator(\"SMA\", overlay = true)\nplot(ta.sma(close, 3) + 50, \"S\")\n";

    #[test]
    fn indicator_panes_are_added_and_removed() {
        let mut c = chart(300);
        let main_h = c.layout().pane.h;
        let sma = c.add_indicator(SMA, BTreeMap::new()).unwrap();
        assert_eq!(c.pane_count(), 1, "overlay stays on the main pane");
        assert_eq!(c.indicator_pane(sma), Some(0));
        let rsi = c.add_indicator(RSI, BTreeMap::new()).unwrap();
        assert_eq!(c.pane_count(), 2);
        assert_eq!(c.indicator_pane(rsi), Some(1));
        let l = c.layout();
        assert!(l.pane.h < main_h);
        let p1 = l.panes[1].rect;
        assert_eq!(p1.y, l.pane.bottom());
        assert_eq!(p1.bottom(), l.time_axis.y);
        assert!(
            (p1.h / (l.pane.h + p1.h) - 0.3 / 1.3).abs() < 0.01,
            "default share"
        );
        assert_eq!(c.pane_price_scale(1).unwrap().height(), p1.h);
        // the overlay extends the main pane's auto-scale
        let (lo, hi) = c.price_scale().price_range();
        assert!(hi > 140.0 && lo < 100.0, "{lo} {hi}");
        // the RSI pane fits 30..70 hlines and the RSI values
        let (lo, hi) = c.pane_price_scale(1).unwrap().price_range();
        assert!(lo <= 30.0 && (70.0..=100.0).contains(&hi), "{lo} {hi}");
        assert!(!c.pane_price_ticks(1).is_empty());

        assert!(c.remove_indicator(rsi));
        assert!(!c.remove_indicator(rsi));
        assert_eq!(c.pane_count(), 1);
        assert_eq!(c.layout().pane.h, main_h);
    }

    #[test]
    fn compile_errors_are_returned() {
        let mut c = chart(10);
        let errs = c
            .add_indicator(
                "//@version=6\nindicator(\"x\")\nplot(nope)\n",
                BTreeMap::new(),
            )
            .unwrap_err();
        assert_eq!(errs[0].line, 3);
        assert!(c.indicators().is_empty());
    }

    #[test]
    fn inputs_and_visibility() {
        let mut c = chart(100);
        let src = "//@version=6\nindicator(\"x\", overlay = true)\nlen = input.int(3)\nplot(ta.sma(close, len))\n";
        let id = c.add_indicator(src, BTreeMap::new()).unwrap();
        let v3 = c.indicator(id).unwrap().data()[0].value(0, 99);
        let mut inputs = BTreeMap::new();
        inputs.insert(0, Lit::Int(10));
        assert!(c.set_indicator_inputs(id, inputs));
        let v10 = c.indicator(id).unwrap().data()[0].value(0, 99);
        let closes: Vec<f64> = c.bars().iter().map(|b| b.close).collect();
        assert!((v10 - candela_ta::sma(&closes, 10)[99]).abs() < 1e-12);
        assert!((v3 - candela_ta::sma(&closes, 3)[99]).abs() < 1e-12);
        assert!(c.set_indicator_visible(id, false));
        assert!(!c.indicator(id).unwrap().visible());
        assert!(!c.set_indicator_visible(IndicatorId(999), true));
    }

    #[test]
    fn indicator_pane_drag_turns_its_auto_scale_off() {
        let mut c = chart(300);
        c.add_indicator(RSI, BTreeMap::new()).unwrap();
        let p1 = c.layout().panes[1].rect;
        let y = p1.y + p1.h / 2.0;
        let at = |y: f64| PointerEvent {
            x: 200.0,
            y,
            ..Default::default()
        };
        c.pointer_down(at(y));
        c.pointer_move(at(y + 30.0));
        c.pointer_up(at(y + 30.0));
        assert!(!c.pane_price_scale(1).unwrap().auto_scale());
        assert!(c.price_scale().auto_scale(), "the main pane is untouched");
        let state = c.price_scale_state();
        assert_eq!(state.pane_auto_scale, vec![true, false]);
        // Alt+R and the range buttons restore every pane
        c.pan(0.0, 50.0);
        assert!(!c.price_scale().auto_scale());
        c.apply(Action::ResetView);
        assert_eq!(c.price_scale_state().pane_auto_scale, vec![true, true]);
        c.scale_pane_price(1, 2.0);
        c.show_since(c.bars()[150].time);
        assert_eq!(c.price_scale_state().pane_auto_scale, vec![true, true]);
        c.scale_pane_price(1, 2.0);
        c.fit();
        assert_eq!(c.price_scale_state().pane_auto_scale, vec![true, true]);
    }

    #[test]
    fn price_scale_changes_are_reported_once() {
        let mut c = chart(300);
        let first = c.take_price_scale_change().unwrap();
        assert_eq!(
            first,
            PriceScaleState {
                mode: PriceScaleMode::Normal,
                inverted: false,
                auto_scale: true,
                pane_auto_scale: vec![true],
            }
        );
        assert_eq!(c.take_price_scale_change(), None);
        c.pan(30.0, 0.0); // horizontal only: nothing to report
        assert_eq!(c.take_price_scale_change(), None);
        c.pan(0.0, 30.0);
        assert!(!c.take_price_scale_change().unwrap().auto_scale);
        c.apply(Action::ToggleLog);
        c.apply(Action::ToggleInvert);
        let s = c.take_price_scale_change().unwrap();
        assert_eq!(s.mode, PriceScaleMode::Logarithmic);
        assert!(s.inverted);
        c.set_auto_scale(true);
        c.set_auto_scale(false);
        assert_eq!(c.take_price_scale_change(), None, "net change only");
        c.add_indicator(RSI, BTreeMap::new()).unwrap();
        assert_eq!(
            c.take_price_scale_change().unwrap().pane_auto_scale,
            vec![false, true]
        );
    }

    #[test]
    fn mode_switches_keep_a_manual_range() {
        let mut c = chart(300);
        c.scale_price(1.5);
        let range = c.price_scale().price_range();
        c.apply(Action::TogglePercent);
        let (lo, hi) = c.price_scale().price_range();
        assert!((lo - range.0).abs() < 1e-6 && (hi - range.1).abs() < 1e-6);
        c.apply(Action::ToggleLog);
        assert_eq!(c.price_scale().mode(), PriceScaleMode::Logarithmic);
        let (lo, hi) = c.price_scale().price_range();
        assert!((lo - range.0).abs() < 1e-6 && (hi - range.1).abs() < 1e-6);
        assert!(!c.price_scale().auto_scale());
        // with auto-scale on, a mode switch refits the visible bars
        c.set_auto_scale(true);
        let auto_log = c.price_scale().price_range();
        c.set_price_scale_mode(PriceScaleMode::Normal);
        c.set_price_scale_mode(PriceScaleMode::Logarithmic);
        assert_eq!(c.price_scale().price_range(), auto_log);
    }

    #[test]
    fn separator_drag_resizes_neighbours() {
        let mut c = chart(300);
        c.add_indicator(RSI, BTreeMap::new()).unwrap();
        let (a, b) = (c.layout().panes[0].rect.h, c.layout().panes[1].rect.h);
        let y = c.layout().panes[1].rect.y;
        c.pointer_down(PointerEvent {
            x: 100.0,
            y,
            ..Default::default()
        });
        assert_eq!(c.cursor_at(100.0, y), crate::input::Cursor::RowResize);
        c.pointer_move(PointerEvent {
            x: 100.0,
            y: y - 50.0,
            ..Default::default()
        });
        c.pointer_up(PointerEvent {
            x: 100.0,
            y: y - 50.0,
            ..Default::default()
        });
        let l = c.layout();
        assert_eq!(l.panes[0].rect.h, a - 50.0);
        assert_eq!(l.panes[1].rect.h, b + 50.0);
        // never below the minimum height
        c.drag_separator(1, 10_000.0);
        assert_eq!(c.layout().panes[1].rect.h, MIN_PANE_HEIGHT);
        // proportions survive a resize
        let share = c.layout().panes[1].rect.h / c.layout().time_axis.y;
        c.resize(800.0, 900.0, 1.0);
        let share2 = c.layout().panes[1].rect.h / c.layout().time_axis.y;
        assert!((share - share2).abs() < 0.01);
    }

    #[test]
    fn crosshair_and_axis_drag_in_indicator_pane() {
        let mut c = chart(300);
        c.add_indicator(RSI, BTreeMap::new()).unwrap();
        let p1 = c.layout().panes[1];
        c.set_crosshair(300.0, p1.rect.y + p1.rect.h / 2.0);
        let ch = c.crosshair().unwrap().clone();
        assert_eq!(ch.pane, 1);
        let scale = c.pane_price_scale(1).unwrap();
        assert!((ch.price - scale.y_to_price(p1.rect.h / 2.0)).abs() < 1e-9);
        assert_eq!(ch.price_label.split('.').nth(1).map(str::len), Some(2));
        let main_range = c.price_scale().price_range();
        // dragging the indicator axis scales that pane only
        let x = p1.axis.x + 5.0;
        c.pointer_down(PointerEvent {
            x,
            y: p1.rect.y + 10.0,
            ..Default::default()
        });
        c.pointer_move(PointerEvent {
            x,
            y: p1.rect.y + 40.0,
            ..Default::default()
        });
        c.pointer_up(PointerEvent {
            x,
            y: p1.rect.y + 40.0,
            ..Default::default()
        });
        assert!(!c.pane_price_scale(1).unwrap().auto_scale());
        assert!(c.price_scale().auto_scale());
        assert_eq!(c.price_scale().price_range(), main_range);
        c.set_pane_auto_scale(1, true);
        assert!(c.pane_price_scale(1).unwrap().auto_scale());
        // the scene draws the crosshair label on the pane's axis
        let scene = c.scene();
        let cross = &scene.layers[crate::scene::LAYER_CROSSHAIR];
        assert!(
            cross
                .texts
                .iter()
                .any(|t| t.text == c.crosshair().unwrap().price_label)
        );
    }

    #[test]
    fn history_requests_and_prepend_keep_the_view() {
        let mut c = chart(300);
        let id = c.add_indicator(SMA, BTreeMap::new()).unwrap();
        assert!(c.take_history_request().is_none(), "latest bars in view");
        let t = c.bars()[250].time;
        let x = c.time_to_x(t).unwrap();
        c.pan(c.layout().pane.w * 3.0, 0.0); // scroll far back
        assert!(c.wants_history());
        let first = c.bars()[0].time;
        assert_eq!(c.take_history_request(), Some(first));
        assert_eq!(c.take_history_request(), None, "one request at a time");
        assert!(c.history_request_pending());
        let x_first = c.time_to_x(first).unwrap();

        let older: Vec<Bar> = sample_bars(100)
            .into_iter()
            .map(|mut b| {
                b.time -= 100 * HOUR;
                b
            })
            .collect();
        assert_eq!(c.prepend_bars(older.clone()), 100);
        assert!(!c.history_request_pending());
        assert_eq!(c.bars().len(), 400);
        assert_eq!(c.time_to_x(first), Some(x_first), "visible range is stable");
        let _ = x;
        let ind = c.indicator(id).unwrap();
        assert_eq!(ind.len(), 400);
        let closes: Vec<f64> = c.bars().iter().map(|b| b.close).collect();
        let sma = candela_ta::sma(&closes, 3);
        assert!((ind.data()[0].value(0, 120) - (sma[120] + 50.0)).abs() < 1e-9);
        // overlapping or newer bars are ignored; nothing older ends the history
        assert_eq!(c.prepend_bars(older), 0);
        c.pan(c.layout().pane.w * 3.0, 0.0);
        assert_eq!(c.take_history_request(), None, "start of history reached");
        // a failed request can be retried
        c.set_bars(sample_bars(300));
        c.pan(c.layout().pane.w * 3.0, 0.0);
        assert!(c.take_history_request().is_some());
        c.history_request_failed();
        assert!(c.take_history_request().is_some());
    }

    #[test]
    fn realtime_updates_feed_indicators() {
        let mut c = chart(50);
        let id = c.add_indicator(SMA, BTreeMap::new()).unwrap();
        let mut last = *c.bars().last().unwrap();
        last.close = 500.0;
        c.update_last_bar(last);
        last.time += HOUR;
        last.close = 10.0;
        c.update_last_bar(last);
        let closes: Vec<f64> = c.bars().iter().map(|b| b.close).collect();
        let sma = candela_ta::sma(&closes, 3);
        let ind = c.indicator(id).unwrap();
        assert_eq!(ind.len(), 51);
        assert!((ind.data()[0].value(0, 50) - (sma[50] + 50.0)).abs() < 1e-9);
        assert!((ind.data()[0].value(0, 49) - (sma[49] + 50.0)).abs() < 1e-9);
    }

    #[test]
    fn history_window_pages_forward_and_ignores_live_bars() {
        let all = sample_bars(1000);
        let mut c = chart(0);
        c.set_bars(all[..600].to_vec());
        c.set_newer_available(true);
        c.center_on_time(all[300].time);
        assert_eq!(c.take_newer_request(), None, "far from the end");
        let mid = c.layout().pane.w / 2.0;
        assert_eq!(c.x_to_time(mid), Some(all[300].time));

        c.scroll_to_view_end(all[580].time);
        assert_eq!(c.take_newer_request(), Some(all[599].time));
        assert_eq!(c.take_newer_request(), None, "one request at a time");
        c.newer_request_failed();
        assert_eq!(c.take_newer_request(), Some(all[599].time));

        // A live bar would leave a gap.
        assert!(!c.update_last_bar(all[999]));
        // Distance from the right edge: the price axis may change its width.
        let from_edge = |c: &Chart| c.layout().pane.w - c.time_to_x(all[550].time).unwrap();
        let x = from_edge(&c);
        assert_eq!(c.append_bars(all[590..800].to_vec(), false), 200);
        assert!((from_edge(&c) - x).abs() < 1e-9);
        assert!(c.newer_available());
        // The status line describes what is on screen, and there is no last price.
        assert_eq!(c.last_price(), None);
        let at_edge = c.view_end().unwrap().time;
        let edge = all.partition_point(|b| b.time <= at_edge) - 1;
        assert!(c.status_index().unwrap().abs_diff(edge) <= 1);

        // "Latest" cannot be reached with what is loaded.
        c.scroll_to_latest();
        assert!(c.take_latest_request());
        assert!(!c.take_latest_request());

        assert_eq!(c.append_bars(all[800..999].to_vec(), true), 199);
        assert!(!c.newer_available());
        assert!(c.update_last_bar(all[999]));
        c.scroll_to_latest();
        assert!(!c.take_latest_request());
    }

    #[test]
    fn view_end_round_trips() {
        let mut c = chart(500);
        assert!(c.view_end().unwrap().live);
        let t = c.bars()[300].time;
        c.scroll_to_view_end(t);
        let end = c.view_end().unwrap();
        assert!(!end.live);
        assert_eq!(end.time, c.bars()[301].time - 1);
        let spacing = c.time_scale().bar_spacing();
        c.scroll_to_view_end(end.time);
        assert_eq!(c.view_end().unwrap(), end);
        assert_eq!(c.time_scale().bar_spacing(), spacing);
        // Before the first bar: the oldest bar.
        c.center_on_time(0);
        assert_eq!(c.time_scale().visible_range().unwrap().0, 0);
        assert_eq!(chart(0).view_end(), None);
    }

    #[test]
    fn compact_volume_format() {
        assert_eq!(format_compact(950.0), "950");
        assert_eq!(format_compact(12_345.0), "12.35K");
        assert_eq!(format_compact(4_560_000.0), "4.56M");
        assert_eq!(format_compact(-1_200_000_000.0), "-1.2B");
    }
}
