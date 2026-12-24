//! [`ChartView`]: a chart drawn into a platform layer, with its data feed.
//!
//! The app owns the native view (a `CAMetalLayer`-backed view on Apple), forwards
//! its size and input, and calls [`ChartView::frame`] once per display refresh.
//! [`ChartView::show`] loads a symbol: details and the latest bars, then live
//! bars, older pages when the user scrolls back, and a reload after lost
//! updates. Everything else (gestures, crosshair, indicators, scales) is the
//! chart's own behaviour, the same as on the web.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use candela_chart::theme::Color;
use candela_chart::{
    BracketKind, Chart, ChartSurface, ChartType, Drawing, IndicatorId, Key, MagnetMode, Modifiers,
    PointerButton, PointerEvent, PointerKind, PriceScaleMode, SymInfo, ThemeKind, ToolKind,
    TradingLine, TradingLineEvent,
};
use candela_client::{BarsRequest, Client, MarketEvent, StreamStatus};
use candela_model::{Instrument, InstrumentKind, Symbol, Timeframe};
use tokio::task::JoinHandle;

use crate::types::{decimals_for_tick, parse_symbol, parse_timeframe};
use crate::{CandelaCore, FfiError, FfiResult};

/// Bars per request.
const PAGE: u32 = 1000;
/// Wait after a failed history page before the chart may ask again.
const PAGE_RETRY: Duration = Duration::from_secs(2);

/// Modifier keys held during an event.
#[derive(Debug, Clone, Copy, Default, uniffi::Record)]
pub struct KeyMods {
    /// Shift.
    pub shift: bool,
    /// Control.
    pub ctrl: bool,
    /// Option / Alt.
    pub alt: bool,
    /// Command.
    pub meta: bool,
}

impl From<KeyMods> for Modifiers {
    fn from(m: KeyMods) -> Self {
        Modifiers {
            shift: m.shift,
            ctrl: m.ctrl,
            alt: m.alt,
            meta: m.meta,
        }
    }
}

/// Which button or finger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PointerSource {
    /// A finger.
    Touch,
    /// The primary mouse button or trackpad click.
    Mouse,
    /// The secondary mouse button (context menu).
    MouseSecondary,
    /// A pen.
    Pen,
}

/// Price scale mode of the price pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ScaleMode {
    /// Linear prices.
    Normal,
    /// Logarithmic.
    Log,
    /// Percent from the first visible bar.
    Percent,
}

/// The price scale as the toolbar shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct ScaleState {
    /// Mode.
    pub mode: ScaleMode,
    /// Upside down.
    pub inverted: bool,
    /// The price pane fits its prices by itself.
    pub auto_scale: bool,
}

/// What the app shows around the chart (title, price, loading, errors).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ChartStatus {
    /// The symbol shown (as passed to `show`), empty before the first.
    pub symbol: String,
    /// Its timeframe.
    pub timeframe: String,
    /// The instrument's name once known.
    pub name: String,
    /// Exchange shown to people.
    pub exchange: String,
    /// Decimals for prices.
    pub price_decimals: u32,
    /// Bars are being loaded.
    pub loading: bool,
    /// Why there is nothing to show, or why updates stopped.
    pub error: Option<String>,
    /// Live updates flow.
    pub live: bool,
    /// `Some(minutes)` when the data is delayed.
    pub delay_minutes: Option<u32>,
    /// The latest price.
    pub last_price: Option<f64>,
    /// Change of the latest bar from the bar before (in price).
    pub change: Option<f64>,
    /// Counts changes of this record, so the app can skip equal reads.
    pub revision: u64,
}

/// One indicator on the chart.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ChartIndicator {
    /// Id on this chart.
    pub id: u32,
    /// Title.
    pub title: String,
    /// Short title (status line).
    pub short_title: String,
    /// Shown.
    pub visible: bool,
    /// The runtime error that stopped it.
    pub error: Option<String>,
}

/// A built-in script.
#[derive(Debug, Clone, uniffi::Record)]
pub struct BuiltinScriptInfo {
    /// Id (`rsi`, `macd`, …).
    pub id: String,
    /// Title.
    pub title: String,
    /// Short title.
    pub short_title: String,
    /// Category (`Trend`, `Oscillators`, …, `Strategies`).
    pub category: String,
}

/// What the user did to a trading line.
#[derive(Debug, Clone, uniffi::Enum)]
pub enum TradeLineAction {
    /// Dragged to `price` (snapped to the tick size).
    Move {
        /// Line id.
        id: String,
        /// New price.
        price: f64,
    },
    /// Tapped its "×": cancel the order or close the position.
    Cancel {
        /// Line id.
        id: String,
    },
    /// Dragged a take profit (`take_profit`) or stop loss out of a position.
    CreateBracket {
        /// The position's line id.
        id: String,
        /// `true` = take profit, `false` = stop loss.
        take_profit: bool,
        /// Price.
        price: f64,
    },
}

/// A chart type by its JSON `type`, with that type's default settings.
fn chart_type_named(kind: &str) -> FfiResult<ChartType> {
    serde_json::from_value::<ChartType>(serde_json::json!({ "type": kind }))
        .map(ChartType::sanitized)
        .map_err(|_| FfiError::invalid(format!("no chart type “{kind}”")))
}

/// The JSON `type` of a chart type.
fn chart_type_name(chart_type: ChartType) -> String {
    serde_json::to_value(chart_type)
        .ok()
        .and_then(|v| v.get("type").and_then(|t| t.as_str()).map(str::to_owned))
        .unwrap_or_else(|| "candles".into())
}

/// The built-in indicators and example strategies.
/// What the user changed since the last [`ChartView::take_drawing_changes`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Record)]
pub struct DrawingChangeFlags {
    /// Drawings were created, moved, edited or deleted: save them.
    pub drawings: bool,
    /// Another drawing (or none) is selected: re-read `selected_drawing`.
    pub selection: bool,
    /// The chart switched the tool itself (back to the cursor after a drawing).
    pub tool: bool,
}

/// One level of a drawing (Fibonacci ratio, pitchfork multiple, …).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DrawingLevelInfo {
    /// The ratio (`0.618`).
    pub value: f64,
    /// Whether it is drawn.
    pub visible: bool,
}

/// A drawing's settings as a settings sheet shows them; colours are resolved
/// against the theme (`"#RRGGBBAA"`), so the sheet can show swatches.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DrawingSettings {
    /// The drawing's id.
    pub id: String,
    /// Its kind's wire name (`trend_line`, …).
    pub kind: String,
    /// The settings that do something for this kind (`color`, `line`, `fill`,
    /// `extend`, `levels`, `labels`, `text`, `closed`, `position`), in bar order.
    pub options: Vec<String>,
    /// Line colour in effect.
    pub color: String,
    /// Line width in logical px.
    pub width: f64,
    /// `solid`, `dashed` or `dotted`.
    pub line_style: String,
    /// Extends past the first point (fibs and boxes: to the left edge).
    pub extend_left: bool,
    /// Extends past the second point (fibs and boxes: to the right edge).
    pub extend_right: bool,
    /// Fill colour in effect (alpha 0 = no fill).
    pub fill_color: String,
    /// Text (lines separated by `\n`).
    pub text: String,
    /// Font size of the text.
    pub font_size: f64,
    /// Levels in effect (the kind's defaults unless the drawing has its own).
    pub levels: Vec<DrawingLevelInfo>,
    /// Labels (levels, ratios, statistics) hidden.
    pub hide_labels: bool,
    /// A polyline joined to its first point.
    pub closed: bool,
    /// Selectable but not movable.
    pub locked: bool,
    /// Drawn at all.
    pub visible: bool,
}

fn color_hex(c: Color) -> String {
    let [r, g, b, a] = c.to_rgba8();
    format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
}

fn drawing_settings(chart: &Chart, d: &Drawing) -> DrawingSettings {
    let color = chart.drawing_color(d);
    let fill = d
        .style
        .fill_color
        .unwrap_or_else(|| color.with_alpha(d.kind.fill_alpha()));
    let line_style = serde_json::to_value(d.style.line_style)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| "solid".into());
    DrawingSettings {
        id: d.id.clone(),
        kind: d.kind.as_str().to_owned(),
        options: d
            .kind
            .options()
            .iter()
            .map(|o| o.as_str().to_owned())
            .collect(),
        color: color_hex(color),
        width: d.style.width,
        line_style,
        extend_left: d.style.extend_left,
        extend_right: d.style.extend_right,
        fill_color: color_hex(fill),
        text: d.style.text.clone(),
        font_size: d.style.font_size,
        levels: d
            .style
            .levels
            .clone()
            .unwrap_or_else(|| d.kind.default_levels())
            .into_iter()
            .map(|l| DrawingLevelInfo {
                value: l.value,
                visible: l.visible,
            })
            .collect(),
        hide_labels: d.style.hide_labels,
        closed: d.style.closed,
        locked: d.locked,
        visible: d.visible,
    }
}

/// Applies a JSON merge patch (RFC 7386): objects merge, `null` removes a field,
/// anything else replaces it. The same rules as `candela-wasm`'s `updateDrawing`.
fn merge_patch(target: &mut serde_json::Value, patch: &serde_json::Value) {
    use serde_json::Value;
    let Value::Object(patch) = patch else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = Value::Object(serde_json::Map::new());
    }
    if let Value::Object(t) = target {
        for (k, v) in patch {
            if v.is_null() {
                t.remove(k);
            } else {
                merge_patch(t.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
    }
}

/// `current` with `patch_json` merged in; the id stays.
fn patched_drawing(current: &Drawing, patch_json: &str) -> FfiResult<Drawing> {
    let patch: serde_json::Value =
        serde_json::from_str(patch_json).map_err(|e| FfiError::invalid(e.to_string()))?;
    let mut v = serde_json::to_value(current).map_err(|e| FfiError::invalid(e.to_string()))?;
    merge_patch(&mut v, &patch);
    let mut d: Drawing = serde_json::from_value(v).map_err(|e| FfiError::invalid(e.to_string()))?;
    d.id = current.id.clone();
    Ok(d)
}

#[uniffi::export]
pub fn builtin_scripts() -> Vec<BuiltinScriptInfo> {
    candela_pine::builtin_scripts()
        .iter()
        .map(|s| BuiltinScriptInfo {
            id: s.id.to_owned(),
            title: s.title.to_owned(),
            short_title: s.short_title.to_owned(),
            category: s.category.to_owned(),
        })
        .collect()
}

struct State {
    chart: Chart,
    surface: Option<ChartSurface>,
    status: ChartStatus,
    /// Bumped by every `show`: answers for an older one are dropped.
    generation: u64,
    symbol: Option<Symbol>,
    timeframe: Option<Timeframe>,
    client: Option<Client>,
    history: Option<JoinHandle<()>>,
    /// The account's lines and the open ticket's (drawn together).
    /// The account whose lines are shown (none: no lines).
    account: Option<crate::PaperAccountInfo>,
    ticket: Option<crate::TicketDraft>,
}

impl State {
    fn set_status(&mut self, change: impl FnOnce(&mut ChartStatus)) {
        let before = self.status.clone();
        change(&mut self.status);
        if self.status != before {
            self.status.revision = before.revision + 1;
        }
    }

    /// Sets the account's lines and the ticket's draft on the chart.
    fn apply_trading_lines(&mut self) {
        let Some(symbol) = self.symbol.as_ref().map(ToString::to_string) else {
            self.chart.set_trading_lines(Vec::new());
            return;
        };
        let last = self.status.last_price;
        let mut lines = match &self.account {
            Some(account) => crate::paper::account_lines(account, &symbol, last),
            None => Vec::new(),
        };
        if let Some(ticket) = &self.ticket {
            lines.extend(crate::draft::draft_lines(ticket, &symbol));
        }
        self.chart.set_trading_lines(lines);
    }

    fn refresh_price(&mut self) {
        let bars = self.chart.source_bars();
        let last = bars.last().map(|b| b.close);
        let change = match bars {
            [.., prev, last] => Some(last.close - prev.close),
            _ => None,
        };
        let moved = self.status.last_price != last;
        self.set_status(|s| {
            s.last_price = last;
            s.change = change;
        });
        // A market order that waits for a trade is drawn at the last price.
        let waiting = match (&self.account, &self.symbol) {
            (Some(account), Some(symbol)) => {
                crate::paper::has_waiting_market_order(account, &symbol.to_string())
            }
            _ => false,
        };
        if moved && waiting {
            self.apply_trading_lines();
        }
    }
}

/// A chart in a native view. Create it once the view has a layer and a size,
/// drop it with the view.
#[derive(uniffi::Object)]
pub struct ChartView {
    state: Arc<Mutex<State>>,
    feed: Mutex<Option<JoinHandle<()>>>,
}

impl Drop for ChartView {
    fn drop(&mut self) {
        if let Some(feed) = lock_or_recover(&self.feed).take() {
            feed.abort();
        }
        if let Some(history) = lock(&self.state).history.take() {
            history.abort();
        }
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

fn lock_or_recover<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The wgpu surface of a `CAMetalLayer` (Apple platforms only).
#[cfg(target_vendor = "apple")]
fn metal_surface(layer: u64, width: u32, height: u32) -> FfiResult<ChartSurface> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::METAL,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    // SAFETY: the caller of `ChartView::new_metal` passes the address of a live
    // `CAMetalLayer` and keeps it alive for as long as the view (documented there);
    // wgpu only retains it.
    let surface = unsafe {
        instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(
            layer as usize as *mut std::ffi::c_void,
        ))
    }
    .map_err(|e| FfiError::chart(e.to_string()))?;
    pollster::block_on(ChartSurface::from_surface(
        &instance, surface, width, height,
    ))
    .map_err(|e| FfiError::chart(e.to_string()))
}

/// Other platforms host the chart in their own way (Android, Windows).
#[cfg(not(target_vendor = "apple"))]
fn metal_surface(_layer: u64, _width: u32, _height: u32) -> FfiResult<ChartSurface> {
    Err(FfiError::chart(
        "Metal layers exist on Apple platforms only",
    ))
}

#[uniffi::export]
impl ChartView {
    /// A chart drawn into the `CAMetalLayer` at `metal_layer` (its address),
    /// `width` × `height` points at `scale` pixels per point. Call on the main
    /// thread; the layer must live as long as this object.
    #[uniffi::constructor]
    pub fn new_metal(
        metal_layer: u64,
        width: f64,
        height: f64,
        scale: f64,
        dark: bool,
    ) -> FfiResult<Arc<Self>> {
        if metal_layer == 0 {
            return Err(FfiError::chart("no layer to draw into"));
        }
        let (px_w, px_h) = pixels(width, height, scale);
        let surface = metal_surface(metal_layer, px_w, px_h)?;
        let mut chart = Chart::new(width, height, scale);
        chart.set_theme(if dark {
            ThemeKind::Dark
        } else {
            ThemeKind::Light
        });
        chart.set_apple_keymap(true);
        Ok(Arc::new(Self {
            state: Arc::new(Mutex::new(State {
                chart,
                surface: Some(surface),
                status: ChartStatus {
                    symbol: String::new(),
                    timeframe: String::new(),
                    name: String::new(),
                    exchange: String::new(),
                    price_decimals: 2,
                    loading: false,
                    error: None,
                    live: false,
                    delay_minutes: None,
                    last_price: None,
                    change: None,
                    revision: 0,
                },
                generation: 0,
                symbol: None,
                timeframe: None,
                client: None,
                history: None,
                account: None,
                ticket: None,
            })),
            feed: Mutex::new(None),
        }))
    }

    /// The view changed size or moved to a screen with another scale.
    pub fn resize(&self, width: f64, height: f64, scale: f64) {
        let mut state = lock(&self.state);
        state.chart.resize(width, height, scale);
        let (w, h) = pixels(width, height, scale);
        if let Some(surface) = state.surface.as_mut() {
            surface.resize(w, h);
        }
    }

    /// Once per display refresh: timers (long press), history requests and a
    /// redraw when something changed. Returns `true` when a frame was drawn.
    pub fn frame(&self, now_ms: f64) -> bool {
        let mut state = lock(&self.state);
        state.chart.tick(now_ms);
        if let Some(before) = state.chart.take_history_request() {
            self.load_older(&mut state, before);
        }
        let State { chart, surface, .. } = &mut *state;
        match surface.as_mut().map(|s| s.render(chart)) {
            Some(Ok(drawn)) => drawn,
            Some(Err(e)) => {
                tracing::warn!(error = %e, "chart frame failed");
                false
            }
            None => false,
        }
    }

    /// Light or dark colours.
    pub fn set_dark(&self, dark: bool) {
        lock(&self.state).chart.set_theme(if dark {
            ThemeKind::Dark
        } else {
            ThemeKind::Light
        });
    }

    /// What the app shows around the chart.
    pub fn status(&self) -> ChartStatus {
        lock(&self.state).status.clone()
    }

    // ----- input (points, from the view's top left) -----------------------------

    /// A finger or button went down. `time_ms`: a monotonic clock.
    pub fn pointer_down(
        &self,
        id: u64,
        source: PointerSource,
        x: f64,
        y: f64,
        time_ms: f64,
        mods: KeyMods,
    ) {
        lock(&self.state)
            .chart
            .pointer_down(pointer(id, source, x, y, time_ms, mods));
    }

    /// It moved (also hover with a mouse, without a button).
    pub fn pointer_move(
        &self,
        id: u64,
        source: PointerSource,
        x: f64,
        y: f64,
        time_ms: f64,
        mods: KeyMods,
    ) {
        lock(&self.state)
            .chart
            .pointer_move(pointer(id, source, x, y, time_ms, mods));
    }

    /// It went up.
    pub fn pointer_up(
        &self,
        id: u64,
        source: PointerSource,
        x: f64,
        y: f64,
        time_ms: f64,
        mods: KeyMods,
    ) {
        lock(&self.state)
            .chart
            .pointer_up(pointer(id, source, x, y, time_ms, mods));
    }

    /// The system took the touch (a scroll view, a gesture): forget it.
    pub fn pointer_cancel(&self, id: u64) {
        lock(&self.state).chart.pointer_cancel(id);
    }

    /// The mouse left the view.
    pub fn pointer_leave(&self) {
        lock(&self.state).chart.pointer_leave();
    }

    /// Scroll wheel or trackpad scroll, in points.
    pub fn wheel(&self, x: f64, y: f64, dx: f64, dy: f64, mods: KeyMods) {
        lock(&self.state).chart.wheel(x, y, dx, dy, mods.into());
    }

    /// A pinch step: `scale` relative to the previous step, around `x`, `y`.
    pub fn pinch(&self, x: f64, y: f64, scale: f64) {
        lock(&self.state).chart.pinch(x, y, scale);
    }

    /// A key: `left`, `right`, `up`, `down`, `escape`, `delete`, `backspace`
    /// or one character. Returns `true` when the chart used it.
    pub fn key(&self, key: String, mods: KeyMods) -> bool {
        let key = match key.as_str() {
            "left" => Key::ArrowLeft,
            "right" => Key::ArrowRight,
            "up" => Key::ArrowUp,
            "down" => Key::ArrowDown,
            "escape" => Key::Escape,
            "delete" => Key::Delete,
            "backspace" => Key::Backspace,
            other => match other.chars().next() {
                Some(c) if other.chars().count() == 1 => Key::Character(c.to_ascii_lowercase()),
                _ => return false,
            },
        };
        lock(&self.state).chart.key(key, mods.into())
    }

    /// The CSS-like cursor for a mouse at `x`, `y` (`default`, `pointer`,
    /// `crosshair`, `move`, `ns-resize`, …).
    pub fn cursor_at(&self, x: f64, y: f64) -> String {
        lock(&self.state).chart.cursor_at(x, y).css().to_owned()
    }

    // ----- view -----------------------------------------------------------------

    /// Back to the latest bars with auto-scale (`Alt+R`).
    pub fn reset_view(&self) {
        lock(&self.state).chart.reset_view();
    }

    /// Shows the bars from `from_ms` to the latest (range buttons).
    pub fn show_since(&self, from_ms: i64) {
        lock(&self.state).chart.show_since(from_ms);
    }

    /// The price scale.
    pub fn scale_state(&self) -> ScaleState {
        let s = lock(&self.state).chart.price_scale_state();
        ScaleState {
            mode: match s.mode {
                PriceScaleMode::Logarithmic => ScaleMode::Log,
                PriceScaleMode::Percentage => ScaleMode::Percent,
                _ => ScaleMode::Normal,
            },
            inverted: s.inverted,
            auto_scale: s.auto_scale,
        }
    }

    /// Sets the price scale mode.
    pub fn set_scale_mode(&self, mode: ScaleMode) {
        lock(&self.state).chart.set_price_scale_mode(match mode {
            ScaleMode::Normal => PriceScaleMode::Normal,
            ScaleMode::Log => PriceScaleMode::Logarithmic,
            ScaleMode::Percent => PriceScaleMode::Percentage,
        });
    }

    /// Turns auto-scale of the price pane on or off.
    pub fn set_auto_scale(&self, enabled: bool) {
        lock(&self.state).chart.set_auto_scale(enabled);
    }

    // ----- indicators -------------------------------------------------------------

    /// Adds the built-in script `id` with its default inputs.
    pub fn add_builtin(&self, id: String) -> FfiResult<u32> {
        let script = candela_pine::builtin_script(&id)
            .ok_or_else(|| FfiError::invalid(format!("no built-in script “{id}”")))?;
        self.add_script(script.source.to_owned())
    }

    /// Adds a Pine script with its default inputs.
    pub fn add_script(&self, source: String) -> FfiResult<u32> {
        lock(&self.state)
            .chart
            .add_indicator(&source, BTreeMap::new())
            .map(|id| id.0)
            .map_err(|errors| {
                FfiError::chart(
                    errors
                        .first()
                        .map(|e| e.message.clone())
                        .unwrap_or_else(|| "The script does not compile.".into()),
                )
            })
    }

    /// Removes indicator `id`.
    pub fn remove_indicator(&self, id: u32) -> bool {
        lock(&self.state).chart.remove_indicator(IndicatorId(id))
    }

    /// Shows or hides indicator `id`.
    pub fn set_indicator_visible(&self, id: u32, visible: bool) -> bool {
        lock(&self.state)
            .chart
            .set_indicator_visible(IndicatorId(id), visible)
    }

    /// The indicators on the chart, in the order they were added.
    pub fn indicators(&self) -> Vec<ChartIndicator> {
        lock(&self.state)
            .chart
            .indicators()
            .iter()
            .map(|i| ChartIndicator {
                id: i.id().0,
                title: i.info().title.clone(),
                short_title: i.info().shorttitle.clone(),
                visible: i.visible(),
                error: i.error().map(|e| e.message.clone()),
            })
            .collect()
    }

    /// The indicator whose status line is at `x`, `y` (a tap there opens its menu).
    pub fn indicator_at(&self, x: f64, y: f64) -> Option<u32> {
        lock(&self.state).chart.indicator_at(x, y).map(|id| id.0)
    }

    // ----- drawing tools ------------------------------------------------------------

    /// Picks a drawing tool by its wire name (`trend_line`, `horizontal_line`,
    /// `fib_retracement`, `measure`, …); `None` = the cursor.
    pub fn set_drawing_tool(&self, tool: Option<String>) -> FfiResult<()> {
        let tool = match tool {
            None => None,
            Some(name) => Some(
                ToolKind::parse(&name)
                    .ok_or_else(|| FfiError::invalid(format!("no drawing tool “{name}”")))?,
            ),
        };
        lock(&self.state).chart.set_drawing_tool(tool);
        Ok(())
    }

    /// The active drawing tool, `None` = the cursor (the chart goes back to it
    /// after a drawing).
    pub fn drawing_tool(&self) -> Option<String> {
        lock(&self.state)
            .chart
            .drawing_tool()
            .map(|t| t.as_str().to_owned())
    }

    /// Deletes the selected drawing (unless it is locked).
    pub fn delete_selected_drawing(&self) -> bool {
        lock(&self.state).chart.delete_selected_drawing()
    }

    /// The drawings as JSON (`DrawingJson[]`, see `crates/AGENTS.md`).
    pub fn drawings_json(&self) -> String {
        serde_json::to_string(&lock(&self.state).chart.drawings()).unwrap_or_else(|_| "[]".into())
    }

    /// Replaces the drawings (`DrawingJson[]`); entries this version cannot read are skipped.
    pub fn set_drawings_json(&self, json: String) -> FfiResult<()> {
        let values: Vec<serde_json::Value> =
            serde_json::from_str(&json).map_err(|e| FfiError::invalid(e.to_string()))?;
        let drawings = values
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect();
        lock(&self.state).chart.set_drawings(drawings);
        Ok(())
    }

    /// What the user changed since the last call (take semantics).
    pub fn take_drawing_changes(&self) -> DrawingChangeFlags {
        let c = lock(&self.state).chart.take_drawing_changes();
        DrawingChangeFlags {
            drawings: !(c.created.is_empty() && c.updated.is_empty() && c.removed.is_empty()),
            selection: c.selection,
            tool: c.tool,
        }
    }

    /// The settings of drawing `id`; `None` = no such drawing.
    pub fn drawing_settings(&self, id: String) -> Option<DrawingSettings> {
        let state = lock(&self.state);
        let d = state.chart.drawing(&id)?;
        Some(drawing_settings(&state.chart, d))
    }

    /// Merges a JSON merge patch into drawing `id`
    /// (`{"style":{"color":"#F23645FF","extendRight":true},"locked":true}`; `null`
    /// removes a field, e.g. `{"style":{"color":null}}` follows the theme again).
    /// `false` = no such drawing.
    pub fn update_drawing(&self, id: String, patch_json: String) -> FfiResult<bool> {
        let mut state = lock(&self.state);
        let Some(current) = state.chart.drawing(&id) else {
            return Ok(false);
        };
        let d = patched_drawing(current, &patch_json)?;
        state
            .chart
            .update_drawing(&id, d)
            .map_err(|e| FfiError::invalid(e.to_string()))
    }

    /// A copy of drawing `id`, a little later in time, selected; its new id.
    pub fn clone_drawing(&self, id: String) -> Option<String> {
        let mut state = lock(&self.state);
        let mut d = state.chart.drawing(&id)?.clone();
        let shift = state
            .chart
            .bars()
            .windows(2)
            .last()
            .map_or(0, |w| (w[1].time - w[0].time) * 5);
        for p in &mut d.points {
            p.time += shift;
        }
        d.id = String::new();
        d.locked = false;
        let new = state.chart.add_drawing(d).ok()?;
        state.chart.select_drawing(Some(&new));
        Some(new)
    }

    /// Snapping to the bars' open, high, low and close: `off`, `weak` or `strong`.
    pub fn set_magnet(&self, mode: String) -> FfiResult<()> {
        let m = MagnetMode::parse(&mode)
            .ok_or_else(|| FfiError::invalid(format!("no magnet mode “{mode}”")))?;
        lock(&self.state).chart.set_magnet(m);
        Ok(())
    }

    /// The magnet mode: `off`, `weak` or `strong`.
    pub fn magnet(&self) -> String {
        lock(&self.state).chart.magnet().as_str().to_owned()
    }

    /// Lines and fibs snap to 45° steps (what `Shift` does with a keyboard).
    pub fn set_angle_snap(&self, on: bool) {
        lock(&self.state).chart.set_angle_snap(on);
    }

    /// Whether angles snap to 45° steps.
    pub fn angle_snap(&self) -> bool {
        lock(&self.state).chart.angle_snap()
    }

    /// Fingers move the chart freely in time and price, like a map (phones): the first
    /// drag or pinch turns auto-scale off where the range is.
    pub fn set_free_touch_scroll(&self, on: bool) {
        lock(&self.state).chart.set_free_touch_scroll(on);
    }

    /// A dragged order, take profit or stop loss (and one dragged out of a position) waits
    /// at its new price with a "✓" and a "×" instead of being sent at once (phones, where
    /// a finger slips). The order ticket's draft lines never wait.
    pub fn set_confirm_line_moves(&self, on: bool) {
        lock(&self.state).chart.set_confirm_line_moves(on);
    }

    /// Keeps the tool after a drawing instead of going back to selecting.
    pub fn set_stay_in_drawing_mode(&self, stay: bool) {
        lock(&self.state).chart.set_stay_in_drawing_mode(stay);
    }

    /// Whether the tool stays after a drawing.
    pub fn stay_in_drawing_mode(&self) -> bool {
        lock(&self.state).chart.stay_in_drawing_mode()
    }

    /// Removes one drawing by its id; `false` = no such drawing.
    pub fn remove_drawing(&self, id: String) -> bool {
        lock(&self.state).chart.remove_drawing(&id)
    }

    /// The selected drawing's id.
    pub fn selected_drawing(&self) -> Option<String> {
        lock(&self.state)
            .chart
            .selected_drawing()
            .map(str::to_owned)
    }

    /// Selects a drawing (`None`: none).
    pub fn select_drawing(&self, id: Option<String>) {
        lock(&self.state).chart.select_drawing(id.as_deref());
    }

    /// Hides or shows every drawing.
    pub fn set_drawings_hidden(&self, hidden: bool) {
        lock(&self.state).chart.set_drawings_hidden(hidden);
    }

    /// Whether the drawings are hidden.
    pub fn drawings_hidden(&self) -> bool {
        lock(&self.state).chart.drawings_hidden()
    }

    // ----- chart type ---------------------------------------------------------------

    /// How the bars are drawn, by the `type` of `ChartTypeJson` (`candles`,
    /// `hollowCandles`, `bars`, `line`, `area`, `baseline`, `heikinAshi`, `renko`, …),
    /// with that type's default settings.
    pub fn set_chart_type(&self, kind: String) -> FfiResult<()> {
        let chart_type = chart_type_named(&kind)?;
        lock(&self.state).chart.set_chart_type(chart_type);
        Ok(())
    }

    /// The `type` of the current chart type.
    pub fn chart_type(&self) -> String {
        chart_type_name(lock(&self.state).chart.chart_type())
    }

    // ----- trading lines ------------------------------------------------------------

    /// Shows `account`'s position and orders in the chart's symbol as trading
    /// lines (none: no lines). Call again with every new state.
    pub fn set_account_lines(&self, account: Option<crate::PaperAccountInfo>) {
        let mut state = lock(&self.state);
        state.account = account;
        state.apply_trading_lines();
    }

    /// Shows the open order ticket's draft as preview lines (`None`: the ticket
    /// closed). Call again whenever its fields or the last price change; route
    /// actions on its lines (`isDraftLine`) through `draftEdit` back to the ticket.
    pub fn set_ticket_draft(&self, draft: Option<crate::TicketDraft>) {
        let mut state = lock(&self.state);
        if state.ticket != draft {
            state.ticket = draft;
            state.apply_trading_lines();
        }
    }

    /// Replaces the trading lines (`TradingLineJson[]`, see `crates/AGENTS.md`).
    pub fn set_trading_lines_json(&self, json: String) -> FfiResult<()> {
        let lines: Vec<TradingLine> =
            serde_json::from_str(&json).map_err(|e| FfiError::invalid(e.to_string()))?;
        lock(&self.state).chart.set_trading_lines(lines);
        Ok(())
    }

    /// What the user did to trading lines since the last call, oldest first.
    pub fn take_trade_line_actions(&self) -> Vec<TradeLineAction> {
        lock(&self.state)
            .chart
            .take_trading_line_events()
            .into_iter()
            .map(|e| match e {
                TradingLineEvent::Move { id, price } => TradeLineAction::Move { id, price },
                TradingLineEvent::Cancel { id } => TradeLineAction::Cancel { id },
                TradingLineEvent::CreateBracket { id, kind, price } => {
                    TradeLineAction::CreateBracket {
                        id,
                        take_profit: matches!(kind, BracketKind::TakeProfit),
                        price,
                    }
                }
            })
            .collect()
    }

    // ----- data -----------------------------------------------------------------------

    /// Shows `symbol` in `timeframe` (Pine notation) from `core`'s server:
    /// details and the latest bars, then live bars. Replaces what was shown.
    pub fn show(&self, core: Arc<CandelaCore>, symbol: String, timeframe: String) -> FfiResult<()> {
        let parsed_symbol = parse_symbol(&symbol)?;
        let parsed_timeframe = parse_timeframe(&timeframe)?;
        let client = core.client().clone();
        let generation = {
            let mut state = lock(&self.state);
            state.generation += 1;
            if let Some(history) = state.history.take() {
                history.abort();
            }
            state.symbol = Some(parsed_symbol.clone());
            state.timeframe = Some(parsed_timeframe);
            state.client = Some(client.clone());
            state.set_status(|s| {
                let same_symbol = s.symbol == symbol;
                s.symbol = symbol.clone();
                s.timeframe = timeframe.clone();
                s.loading = true;
                s.error = None;
                s.live = false;
                if !same_symbol {
                    s.name.clear();
                    s.exchange.clear();
                    s.last_price = None;
                    s.change = None;
                }
            });
            // The account's and the ticket's lines follow the symbol (after
            // the last price of the old one is gone).
            state.apply_trading_lines();
            state.generation
        };
        let feed = crate::runtime::spawn(run_feed(
            Arc::clone(&self.state),
            client,
            parsed_symbol,
            parsed_timeframe,
            generation,
        ));
        if let Some(old) = lock_or_recover(&self.feed).replace(feed) {
            old.abort();
        }
        Ok(())
    }

    /// Loads the latest bars again (pull to refresh, back from the background).
    pub fn reload(&self, core: Arc<CandelaCore>) -> FfiResult<()> {
        let (symbol, timeframe) = {
            let state = lock(&self.state);
            (state.status.symbol.clone(), state.status.timeframe.clone())
        };
        if symbol.is_empty() {
            return Ok(());
        }
        self.show(core, symbol, timeframe)
    }
}

impl ChartView {
    fn load_older(&self, state: &mut State, before: i64) {
        let (Some(client), Some(symbol), Some(timeframe)) =
            (state.client.clone(), state.symbol.clone(), state.timeframe)
        else {
            state.chart.history_request_failed();
            return;
        };
        let generation = state.generation;
        let shared = Arc::clone(&self.state);
        state.history = Some(crate::runtime::spawn(async move {
            let request = BarsRequest {
                to: Some(before - 1),
                ..latest(symbol, timeframe)
            };
            let result = client.bars(request).await;
            if !result.as_ref().is_ok_and(|_| true) {
                tokio::time::sleep(PAGE_RETRY).await;
            }
            let mut state = lock(&shared);
            if state.generation != generation {
                return;
            }
            match result {
                // None at all means that the history starts here.
                Ok(older) => {
                    state.chart.prepend_bars(older.bars);
                }
                Err(e) if e.is_transient() => state.chart.history_request_failed(),
                // The chart does not ask again before it gets new bars.
                Err(e) => {
                    let message = e.user_message();
                    state.set_status(|s| s.error = Some(message));
                }
            }
        }));
    }
}

fn latest(symbol: Symbol, timeframe: Timeframe) -> BarsRequest {
    BarsRequest {
        symbol,
        timeframe,
        from: None,
        to: None,
        limit: Some(PAGE),
    }
}

/// Details and bars, then live bars until the subscription ends; reloads after
/// lost updates and retries transient failures with a growing pause.
async fn run_feed(
    state: Arc<Mutex<State>>,
    client: Client,
    symbol: Symbol,
    timeframe: Timeframe,
    generation: u64,
) {
    let current = |state: &State| state.generation == generation;
    let mut failures: u32 = 0;
    loop {
        let info = client.resolve_symbol(symbol.clone());
        let bars = client.bars(latest(symbol.clone(), timeframe));
        let (info, bars) = tokio::join!(info, bars);
        let loaded = info.and_then(|info| bars.map(|bars| (info, bars)));
        let (info, bars) = match loaded {
            Ok(loaded) => loaded,
            Err(e) => {
                let transient = e.is_transient();
                let message = e.user_message();
                {
                    let mut guard = lock(&state);
                    if !current(&guard) {
                        return;
                    }
                    guard.set_status(|s| {
                        s.error = Some(message);
                        s.loading = transient;
                    });
                }
                if !transient {
                    return;
                }
                failures += 1;
                tokio::time::sleep(backoff(failures)).await;
                continue;
            }
        };
        {
            let mut guard = lock(&state);
            if !current(&guard) {
                return;
            }
            let instrument = info.instrument.clone();
            guard
                .chart
                .set_script_context(sym_info(&instrument), timeframe.to_string());
            guard.chart.set_tick_size(Some(instrument.tick_size));
            guard.chart.set_bars(bars.bars);
            let delay = match info.realtime {
                candela_client::Realtime::Live => None,
                candela_client::Realtime::Delayed { minutes } => Some(minutes),
            };
            guard.set_status(|s| {
                s.name = instrument.name.clone();
                s.exchange = instrument.exchange.clone();
                s.price_decimals = decimals_for_tick(instrument.tick_size);
                s.loading = false;
                s.error = None;
                s.delay_minutes = delay;
            });
            guard.refresh_price();
        }
        let live = client.stream().subscribe(symbol.clone(), Some(timeframe));
        while let Some(event) = live.next().await {
            let lagged = matches!(event, MarketEvent::Lagged);
            {
                let mut guard = lock(&state);
                if !current(&guard) {
                    return;
                }
                match event {
                    MarketEvent::Subscribed { .. } => guard.set_status(|s| s.live = true),
                    MarketEvent::Bar { bar, closed } => {
                        guard.chart.update_bar(bar, closed);
                        guard.refresh_price();
                        guard.set_status(|s| s.live = true);
                    }
                    MarketEvent::Status { status } => {
                        let flowing = matches!(status, StreamStatus::Live);
                        guard.set_status(|s| s.live = flowing);
                    }
                    MarketEvent::Error { message, .. } => {
                        guard.set_status(|s| {
                            s.error = Some(message);
                            s.live = false;
                        });
                    }
                    _ => {}
                }
            }
            if lagged {
                reload_latest(&state, &client, &symbol, timeframe, generation).await;
            }
        }
        // The session ended (signed out) or the client was shut down.
        let mut guard = lock(&state);
        if current(&guard) {
            guard.set_status(|s| s.live = false);
        }
        return;
    }
}

/// After lost updates: the latest bars, keeping the place the user scrolled to.
async fn reload_latest(
    state: &Arc<Mutex<State>>,
    client: &Client,
    symbol: &Symbol,
    timeframe: Timeframe,
    generation: u64,
) {
    let Ok(bars) = client.bars(latest(symbol.clone(), timeframe)).await else {
        return;
    };
    let mut guard = lock(state);
    if guard.generation != generation {
        return;
    }
    let end = guard.chart.view_end();
    guard.chart.set_bars(bars.bars);
    if let Some(end) = end.filter(|e| !e.live) {
        guard.chart.scroll_to_view_end(end.time);
    }
    guard.refresh_price();
}

fn backoff(failures: u32) -> Duration {
    Duration::from_secs(1u64 << failures.min(5)).min(Duration::from_secs(30))
}

fn pixels(width: f64, height: f64, scale: f64) -> (u32, u32) {
    let px = |v: f64| (v * scale).round().clamp(1.0, 16384.0) as u32;
    (px(width), px(height))
}

fn pointer(
    id: u64,
    source: PointerSource,
    x: f64,
    y: f64,
    time_ms: f64,
    mods: KeyMods,
) -> PointerEvent {
    PointerEvent {
        id,
        kind: match source {
            PointerSource::Touch => PointerKind::Touch,
            PointerSource::Pen => PointerKind::Pen,
            PointerSource::Mouse | PointerSource::MouseSecondary => PointerKind::Mouse,
        },
        button: match source {
            PointerSource::MouseSecondary => PointerButton::Secondary,
            _ => PointerButton::Primary,
        },
        x,
        y,
        time_ms,
        mods: mods.into(),
    }
}

/// What scripts see as `syminfo.*` (the same mapping as the Linux app).
fn sym_info(i: &Instrument) -> SymInfo {
    let kind = match i.kind {
        InstrumentKind::Stock => "stock",
        InstrumentKind::Fund => "fund",
        InstrumentKind::Index => "index",
        InstrumentKind::Futures => "futures",
        InstrumentKind::Forex => "forex",
        InstrumentKind::Crypto | InstrumentKind::Perpetual => "crypto",
        _ => "other",
    };
    SymInfo {
        ticker: i.symbol.ticker().to_owned(),
        prefix: i.exchange.clone(),
        description: i.name.clone(),
        currency: i.currency.clone(),
        basecurrency: i.base_currency.clone().unwrap_or_default(),
        kind: kind.to_owned(),
        mintick: i.tick_size,
        pointvalue: 1.0,
        timezone: i.timezone.name().to_owned(),
        session: i.session.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_to_thirty_seconds() {
        assert_eq!(backoff(1), Duration::from_secs(2));
        assert_eq!(backoff(3), Duration::from_secs(8));
        assert_eq!(backoff(9), Duration::from_secs(30));
    }

    #[test]
    fn pixels_round_and_never_reach_zero() {
        assert_eq!(pixels(100.4, 50.0, 3.0), (301, 150));
        assert_eq!(pixels(0.0, 0.0, 2.0), (1, 1));
    }

    #[test]
    fn secondary_mouse_button_maps() {
        let p = pointer(
            1,
            PointerSource::MouseSecondary,
            1.0,
            2.0,
            3.0,
            KeyMods::default(),
        );
        assert_eq!(p.button, PointerButton::Secondary);
        assert_eq!(p.kind, PointerKind::Mouse);
        let t = pointer(2, PointerSource::Touch, 1.0, 2.0, 3.0, KeyMods::default());
        assert_eq!(t.kind, PointerKind::Touch);
    }

    #[test]
    fn chart_types_go_by_their_json_names() {
        for name in [
            "candles",
            "hollowCandles",
            "bars",
            "line",
            "area",
            "heikinAshi",
            "renko",
        ] {
            assert_eq!(chart_type_name(chart_type_named(name).unwrap()), name);
        }
        assert!(matches!(
            chart_type_named("renko").unwrap(),
            ChartType::Renko { .. }
        ));
        assert!(chart_type_named("pie").is_err());
    }

    #[test]
    fn drawing_patches_merge_and_keep_the_id() {
        let d: Drawing = serde_json::from_str(
            r##"{"id":"d1","kind":"rectangle","points":[{"time":0,"price":1},{"time":60000,"price":2}],
                "style":{"color":"#2962FFFF","width":2}}"##,
        )
        .unwrap();
        let p = patched_drawing(
            &d,
            r#"{"id":"x","style":{"extendRight":true,"color":null,"lineStyle":"dashed"},"locked":true}"#,
        )
        .unwrap();
        assert_eq!(p.id, "d1");
        assert!(p.style.extend_right && !p.style.extend_left);
        assert_eq!(p.style.color, None);
        assert_eq!(p.style.width, 2.0);
        assert!(p.locked);
        assert!(patched_drawing(&d, "nope").is_err());
        assert_eq!(color_hex(Color::hex(0x2962FF)), "#2962FFFF");
    }

    #[test]
    fn settings_resolve_colours_and_levels() {
        let chart = Chart::new(800.0, 600.0, 1.0);
        let d: Drawing = serde_json::from_str(
            r#"{"id":"f","kind":"fib_retracement","points":[{"time":0,"price":1},{"time":60000,"price":2}],"style":{}}"#,
        )
        .unwrap();
        let s = drawing_settings(&chart, &d);
        assert_eq!(s.color, color_hex(chart.theme().accent));
        assert_eq!(s.line_style, "solid");
        assert!(s.options.contains(&"extend".to_owned()));
        assert!(s.levels.iter().any(|l| l.value == 0.618 && l.visible));
    }

    #[test]
    fn builtins_are_listed() {
        let list = builtin_scripts();
        assert!(list.iter().any(|s| s.id == "rsi"));
    }
}
