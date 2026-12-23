//! Browser bindings (only compiled for `wasm32`).

use candela_chart::{
    Bar, Chart, ChartSurface, IndicatorId, Key, Modifiers, PointerButton, PointerEvent,
    PointerKind, ThemeKind,
};
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

/// Number of `f64` values per bar in [`CandelaChart::set_bars`].
const BAR_STRIDE: usize = 6;

pub(crate) fn js_err(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

/// Hands JSON built by [`crate::api`] to JavaScript as a plain object.
pub(crate) fn to_js(v: &serde_json::Value) -> JsValue {
    js_sys::JSON::parse(&v.to_string()).unwrap_or(JsValue::NULL)
}

pub(crate) fn bars_from_flat(data: &[f64]) -> Result<Vec<Bar>, JsError> {
    let (chunks, rest) = data.as_chunks::<BAR_STRIDE>();
    if !rest.is_empty() {
        return Err(JsError::new("bar data length must be a multiple of 6"));
    }
    Ok(chunks
        .iter()
        .map(|&[time, open, high, low, close, volume]| Bar {
            time: time as i64,
            open,
            high,
            low,
            close,
            volume,
        })
        .collect())
}

/// Compiles Pine source without running it (for the editor and the indicator dialog).
/// Returns a `PineCompileResult`: `{ ok, diagnostics, title, shortTitle, overlay, precision,
/// format, inputs, outputs }`. Never throws.
#[wasm_bindgen(js_name = compilePine)]
pub fn compile_pine_js(source: &str) -> JsValue {
    to_js(&crate::api::compile_pine(source))
}

/// Sets the library sources `import` statements resolve to, for every later
/// compile (`compilePine`, `addIndicator`, `runStrategy`, `runPineAlerts`):
/// `{ "owner/Name/version": source }`, e.g. from `POST /api/v1/libraries/resolve`.
/// Replaces the previous set; returns how many were loaded. Throws for
/// malformed JSON or paths.
#[wasm_bindgen(js_name = setPineLibraries)]
pub fn set_pine_libraries_js(json: &str) -> Result<usize, JsError> {
    crate::api::set_pine_libraries(json).map_err(|e| JsError::new(&e))
}

/// The `import` statements of a source (also one that does not compile):
/// `{ path, owner, name, version, alias, line, column, from, to }[]`.
#[wasm_bindgen(js_name = pineImports)]
pub fn pine_imports_js(source: &str) -> JsValue {
    to_js(&crate::api::pine_imports(source))
}

/// Upgrades a Pine v4/v5 source to v6 (what `compilePine` and `addIndicator` do
/// implicitly): `{ ok: true, fromVersion, changed, source, changes }` or
/// `{ ok: false, diagnostics }`. Never throws.
#[wasm_bindgen(js_name = upgradePine)]
pub fn upgrade_pine_js(source: &str) -> JsValue {
    to_js(&crate::api::upgrade_pine(source))
}

/// The built-in indicators: `{ id, title, shortTitle, category }[]`.
#[wasm_bindgen(js_name = listBuiltinIndicators)]
pub fn list_builtin_indicators() -> JsValue {
    to_js(&crate::api::builtin_list())
}

/// Pine source of the built-in indicator `id`, or `undefined`.
#[wasm_bindgen(js_name = builtinIndicatorSource)]
pub fn builtin_indicator_source(id: &str) -> Option<String> {
    candela_pine::builtin_script(id).map(|s| s.source.to_owned())
}

fn device_pixel_ratio() -> f64 {
    web_sys::window().map_or(1.0, |w| w.device_pixel_ratio())
}

/// Sets the canvas backing store to `css * dpr` physical pixels; returns that size.
fn size_canvas(canvas: &HtmlCanvasElement, css_w: f64, css_h: f64, dpr: f64) -> (u32, u32) {
    let w = (css_w * dpr).round().max(1.0) as u32;
    let h = (css_h * dpr).round().max(1.0) as u32;
    canvas.set_width(w);
    canvas.set_height(h);
    (w, h)
}

/// Creates a chart that draws into `canvas`, using WebGPU when available and WebGL2
/// otherwise. The canvas' CSS size (`clientWidth` x `clientHeight`) and
/// `window.devicePixelRatio` determine the backing store size. Resolves to a
/// [`CandelaChart`].
#[wasm_bindgen(js_name = createChart)]
pub async fn create_chart(canvas: HtmlCanvasElement) -> Result<CandelaChart, JsError> {
    let dpr = device_pixel_ratio();
    let (css_w, css_h) = (
        f64::from(canvas.client_width()),
        f64::from(canvas.client_height()),
    );
    let (w, h) = size_canvas(&canvas, css_w, css_h, dpr);
    let surface = ChartSurface::new(wgpu::SurfaceTarget::Canvas(canvas.clone()), w, h)
        .await
        .map_err(js_err)?;
    let mut chart = Chart::new(css_w, css_h, dpr);
    // Lets the Pine time budget (`Limits`) stop runaway scripts.
    chart.set_indicator_clock(Some(js_sys::Date::now));
    Ok(CandelaChart {
        chart,
        surface,
        canvas,
    })
}

/// A chart bound to a canvas. All coordinates are CSS pixels relative to the canvas
/// (`PointerEvent.offsetX/offsetY`); times are milliseconds (`event.timeStamp`).
///
/// Rendering is on demand: call [`CandelaChart::render`] from `requestAnimationFrame`; it
/// returns immediately when nothing changed.
#[wasm_bindgen]
pub struct CandelaChart {
    pub(crate) chart: Chart,
    surface: ChartSurface,
    canvas: HtmlCanvasElement,
}

fn pointer_kind(pointer_type: &str) -> PointerKind {
    match pointer_type {
        "touch" => PointerKind::Touch,
        "pen" => PointerKind::Pen,
        _ => PointerKind::Mouse,
    }
}

fn pointer_button(button: i16) -> PointerButton {
    match button {
        1 => PointerButton::Middle,
        2 => PointerButton::Secondary,
        _ => PointerButton::Primary,
    }
}

/// Maps `KeyboardEvent.code` to a chart key. Letters come from the physical key so that
/// `Alt+R` works on macOS (where `KeyboardEvent.key` is `®`).
fn map_key(code: &str) -> Option<Key> {
    Some(match code {
        "ArrowLeft" => Key::ArrowLeft,
        "ArrowRight" => Key::ArrowRight,
        "ArrowUp" => Key::ArrowUp,
        "ArrowDown" => Key::ArrowDown,
        "Escape" => Key::Escape,
        "Delete" => Key::Delete,
        "Backspace" => Key::Backspace,
        _ => {
            let c = code.strip_prefix("Key")?;
            let mut chars = c.chars();
            let ch = chars.next()?.to_ascii_lowercase();
            if chars.next().is_some() {
                return None;
            }
            Key::Character(ch)
        }
    })
}

#[wasm_bindgen]
impl CandelaChart {
    /// Replaces all bars. `data` is flat: `[time, open, high, low, close, volume, ...]`
    /// (time in UTC milliseconds).
    #[wasm_bindgen(js_name = setBars)]
    pub fn set_bars(&mut self, data: &[f64]) -> Result<(), JsError> {
        self.chart.set_bars(bars_from_flat(data)?);
        Ok(())
    }

    /// Adds older bars (same flat layout as `setBars`, oldest first) in front of the
    /// current ones, keeping the visible range where it is, and answers the pending history
    /// request. Bars not older than the current first bar are dropped. Returns how many were
    /// added; `0` (e.g. an empty array) marks the start of the history, after which
    /// `wantsHistoryBefore` stays `undefined` until the next `setBars`.
    #[wasm_bindgen(js_name = prependBars)]
    pub fn prepend_bars(&mut self, data: &[f64]) -> Result<u32, JsError> {
        Ok(self.chart.prepend_bars(bars_from_flat(data)?) as u32)
    }

    /// Whether older bars are needed, as the time (UTC ms) of the current first bar: fetch
    /// bars before it, then call `prependBars` (or `historyRequestFailed`). Returns a time
    /// once per request: `undefined` while that request is in flight. Poll it after
    /// `render`.
    #[wasm_bindgen(js_name = wantsHistoryBefore)]
    pub fn wants_history_before(&mut self) -> Option<f64> {
        self.chart.take_history_request().map(|t| t as f64)
    }

    /// The pending history request failed; the chart asks again when still needed.
    #[wasm_bindgen(js_name = historyRequestFailed)]
    pub fn history_request_failed(&mut self) {
        self.chart.history_request_failed();
    }

    /// Symbol and timeframe seen by Pine scripts (`syminfo.*`, `timeframe.period`):
    /// `{ ticker, prefix, description, currency, baseCurrency, type, mintick, pointValue,
    /// timezone, session, timeframe }`, all optional. Recomputes the indicators.
    #[wasm_bindgen(js_name = setScriptContext)]
    pub fn set_script_context(&mut self, json: &str) -> Result<(), JsError> {
        let (syminfo, timeframe) = crate::api::script_context(json).map_err(js_err)?;
        self.chart.set_script_context(syminfo, timeframe);
        Ok(())
    }

    /// Compiles and adds a Pine indicator. `inputs` is a JSON object keyed by input id
    /// (`'{"0": 20}'`; `""` = defaults). Returns `{ ok: true, id }` or
    /// `{ ok: false, diagnostics }`. Throws only for malformed `inputs`. Runtime errors do
    /// not fail the call: they show up in `indicators()[i].error`.
    #[wasm_bindgen(js_name = addIndicator)]
    pub fn add_indicator(&mut self, source: &str, inputs: &str) -> Result<JsValue, JsError> {
        crate::api::add_indicator(&mut self.chart, source, inputs)
            .map(|v| to_js(&v))
            .map_err(js_err)
    }

    /// Removes an indicator (and its pane). Returns `false` for an unknown id.
    #[wasm_bindgen(js_name = removeIndicator)]
    pub fn remove_indicator(&mut self, id: u32) -> bool {
        self.chart.remove_indicator(IndicatorId(id))
    }

    /// Replaces an indicator's input overrides (same JSON as `addIndicator`) and
    /// recomputes it. Returns `false` for an unknown id; throws for malformed `inputs`.
    #[wasm_bindgen(js_name = setIndicatorInputs)]
    pub fn set_indicator_inputs(&mut self, id: u32, inputs: &str) -> Result<bool, JsError> {
        crate::api::set_indicator_inputs(&mut self.chart, id, inputs).map_err(js_err)
    }

    /// Shows or hides an indicator (a hidden one keeps its pane and status line).
    #[wasm_bindgen(js_name = setIndicatorVisible)]
    pub fn set_indicator_visible(&mut self, id: u32, visible: bool) -> bool {
        self.chart.set_indicator_visible(IndicatorId(id), visible)
    }

    /// All indicators: `IndicatorState[]` (script metadata plus `id`, `pane`, `visible`,
    /// `inputValues`, `inputsSummary`, `error`).
    pub fn indicators(&self) -> JsValue {
        to_js(&crate::api::indicators(&self.chart))
    }

    /// `log.*()` messages of an indicator: `PineLog[]`, oldest first (`null` if unknown).
    #[wasm_bindgen(js_name = indicatorLogs)]
    pub fn indicator_logs(&self, id: u32) -> JsValue {
        to_js(&crate::api::indicator_logs(&self.chart, id))
    }

    /// The Pine drawing objects of an indicator after its last update (`PineDrawings`,
    /// `null` for an unknown id). The chart draws them itself; this is for listing/export.
    #[wasm_bindgen(js_name = indicatorDrawings)]
    pub fn indicator_drawings(&self, id: u32) -> JsValue {
        to_js(&crate::api::indicator_drawings(&self.chart, id))
    }

    /// Tooltip of the Pine label or table cell at (x, y) (CSS px), if any. The chart shows
    /// it itself on hover and tap; hosts can use this for an accessible description.
    #[wasm_bindgen(js_name = pineTooltipAt)]
    pub fn pine_tooltip_at(&self, x: f64, y: f64) -> Option<String> {
        self.chart.pine_tooltip_at(x, y)
    }

    /// The indicator whose status line is at (x, y), e.g. to open its menu on click.
    #[wasm_bindgen(js_name = indicatorAt)]
    pub fn indicator_at(&self, x: f64, y: f64) -> Option<u32> {
        self.chart.indicator_at(x, y).map(|id| id.0)
    }

    /// The CSS `cursor` for (x, y) (crosshair, resize cursors over axes and separators).
    #[wasm_bindgen(js_name = cursorAt)]
    pub fn cursor_at(&self, x: f64, y: f64) -> String {
        self.chart.cursor_at(x, y).css().to_owned()
    }

    /// Updates the latest bar (same time) or appends a newer one. `closed` (default
    /// `false`) marks the bar's final update, which indicators run as the bar's
    /// confirmed close. Returns `false` if the bar is older than the latest bar, or the
    /// latest bar already closed, and was ignored.
    #[wasm_bindgen(js_name = updateLastBar)]
    #[allow(clippy::too_many_arguments)]
    pub fn update_last_bar(
        &mut self,
        time: f64,
        open: f64,
        high: f64,
        low: f64,
        close: f64,
        volume: f64,
        closed: Option<bool>,
    ) -> bool {
        self.chart.update_bar(
            Bar {
                time: time as i64,
                open,
                high,
                low,
                close,
                volume,
            },
            closed.unwrap_or(false),
        )
    }

    /// Series requested by indicators (`request.security`) that are not loaded yet:
    /// `DataRequest[]`, one per series. Load each and push it with `setRequestBars` (or
    /// `setRequestError`); poll after changes to the indicators, bars or script context.
    #[wasm_bindgen(js_name = pendingRequests)]
    pub fn pending_requests(&self) -> JsValue {
        to_js(&crate::requests::pending_requests(&self.chart))
    }

    /// Every series the indicators request (`DataRequest[]`): keep them live with
    /// `updateRequestBar`.
    #[wasm_bindgen(js_name = requestedSeries)]
    pub fn requested_series(&self) -> JsValue {
        to_js(&crate::requests::requested_series(&self.chart))
    }

    /// Sets the bars of a requested series (flat layout as `setBars`, oldest first; with
    /// `lastForming` the last bar is still forming) and recalculates the indicators that
    /// use it. Returns `false` for an invalid timeframe; throws for bad bar data.
    #[wasm_bindgen(js_name = setRequestBars)]
    pub fn set_request_bars(
        &mut self,
        symbol: &str,
        timeframe: &str,
        data: &[f64],
        last_forming: bool,
    ) -> Result<bool, JsError> {
        crate::requests::set_request_bars(&mut self.chart, symbol, timeframe, data, last_forming)
            .map_err(js_err)
    }

    /// A live bar of a requested series (`confirmed`: the bar closed). Push it before the
    /// chart's own `updateLastBar` for the same moment. Returns `false` when dropped
    /// (series not set yet, or an older bar).
    #[allow(clippy::too_many_arguments)]
    #[wasm_bindgen(js_name = updateRequestBar)]
    pub fn update_request_bar(
        &mut self,
        symbol: &str,
        timeframe: &str,
        time: f64,
        open: f64,
        high: f64,
        low: f64,
        close: f64,
        volume: f64,
        confirmed: bool,
    ) -> bool {
        let bar = Bar {
            time: time as i64,
            open,
            high,
            low,
            close,
            volume,
        };
        self.chart
            .update_request_bar(symbol, timeframe, bar, confirmed)
    }

    /// Marks a requested series as unavailable; scripts needing it stop with `message`
    /// (or get `na` with `ignore_invalid_symbol = true`).
    #[wasm_bindgen(js_name = setRequestError)]
    pub fn set_request_error(&mut self, symbol: &str, timeframe: &str, message: &str) -> bool {
        self.chart.set_request_error(symbol, timeframe, message)
    }

    /// `syminfo.*` of a requested symbol (same JSON as `setScriptContext`, without
    /// `timeframe`); its session and time zone decide when its bars close.
    #[wasm_bindgen(js_name = setRequestSymbolInfo)]
    pub fn set_request_symbol_info(&mut self, symbol: &str, json: &str) -> Result<(), JsError> {
        crate::requests::set_request_symbol_info(&mut self.chart, symbol, json).map_err(js_err)
    }

    /// Drops all requested data, e.g. before switching symbols (the next `setBars` lists
    /// the series again in `pendingRequests`).
    #[wasm_bindgen(js_name = clearRequestData)]
    pub fn clear_request_data(&mut self) {
        self.chart.clear_request_data();
    }

    /// Resizes to `css_width` x `css_height` CSS pixels at `device_pixel_ratio`.
    pub fn resize(&mut self, css_width: f64, css_height: f64, device_pixel_ratio: f64) {
        let dpr = if device_pixel_ratio > 0.0 {
            device_pixel_ratio
        } else {
            1.0
        };
        let (w, h) = size_canvas(&self.canvas, css_width, css_height, dpr);
        self.surface.resize(w, h);
        self.chart.resize(css_width, css_height, dpr);
    }

    /// Switches the theme: `"dark"` or `"light"`.
    #[wasm_bindgen(js_name = setTheme)]
    pub fn set_theme(&mut self, theme: &str) -> Result<(), JsError> {
        let kind = match theme {
            "dark" => ThemeKind::Dark,
            "light" => ThemeKind::Light,
            other => return Err(JsError::new(&format!("unknown theme {other:?}"))),
        };
        self.chart.set_theme(kind);
        Ok(())
    }

    /// Status line title (e.g. `BTCUSDT · 1h · BINANCE`).
    #[wasm_bindgen(js_name = setTitle)]
    pub fn set_title(&mut self, title: &str) {
        self.chart.set_title(title);
    }

    /// Fixed price decimals from the instrument's tick size; `undefined` = automatic.
    #[wasm_bindgen(js_name = setPricePrecision)]
    pub fn set_price_precision(&mut self, decimals: Option<u32>) {
        self.chart.set_price_precision(decimals);
    }

    /// Use ⌘ (true) or Ctrl (false) as `Mod` in shortcuts.
    #[wasm_bindgen(js_name = setAppleKeymap)]
    pub fn set_apple_keymap(&mut self, apple: bool) {
        self.chart.set_apple_keymap(apple);
    }

    /// Fits all bars into view.
    pub fn fit(&mut self) {
        self.chart.fit();
    }

    /// Shows the bars from `from_ms` (UTC milliseconds) up to the latest one, as the
    /// range buttons do ("1M", "YTD", ...). Fits everything if `from_ms` is before the
    /// first loaded bar.
    #[wasm_bindgen(js_name = showSince)]
    pub fn show_since(&mut self, from_ms: f64) {
        if from_ms.is_finite() {
            self.chart.show_since(from_ms as i64);
        }
    }

    /// Resets the view (same as `Alt+R`).
    #[wasm_bindgen(js_name = resetView)]
    pub fn reset_view(&mut self) {
        self.chart.reset_view();
    }

    /// `pointerdown`: `pointer_type` is `PointerEvent.pointerType`, `button` is
    /// `PointerEvent.button`. The optional trailing flags are `shiftKey`, `ctrlKey`,
    /// `altKey`, `metaKey` (drawings: `Shift` constrains, `Mod` toggles the magnet).
    #[allow(clippy::too_many_arguments)]
    #[wasm_bindgen(js_name = pointerDown)]
    pub fn pointer_down(
        &mut self,
        id: i32,
        pointer_type: &str,
        button: i16,
        x: f64,
        y: f64,
        time_ms: f64,
        shift: Option<bool>,
        ctrl: Option<bool>,
        alt: Option<bool>,
        meta: Option<bool>,
    ) {
        let mods = modifiers(shift, ctrl, alt, meta);
        self.chart
            .pointer_down(event(id, pointer_type, button, x, y, time_ms, mods));
    }

    /// `pointermove` (optional modifier flags as in `pointerDown`).
    #[allow(clippy::too_many_arguments)]
    #[wasm_bindgen(js_name = pointerMove)]
    pub fn pointer_move(
        &mut self,
        id: i32,
        pointer_type: &str,
        x: f64,
        y: f64,
        time_ms: f64,
        shift: Option<bool>,
        ctrl: Option<bool>,
        alt: Option<bool>,
        meta: Option<bool>,
    ) {
        let mods = modifiers(shift, ctrl, alt, meta);
        self.chart
            .pointer_move(event(id, pointer_type, 0, x, y, time_ms, mods));
    }

    /// `pointerup` (optional modifier flags as in `pointerDown`).
    #[allow(clippy::too_many_arguments)]
    #[wasm_bindgen(js_name = pointerUp)]
    pub fn pointer_up(
        &mut self,
        id: i32,
        pointer_type: &str,
        button: i16,
        x: f64,
        y: f64,
        time_ms: f64,
        shift: Option<bool>,
        ctrl: Option<bool>,
        alt: Option<bool>,
        meta: Option<bool>,
    ) {
        let mods = modifiers(shift, ctrl, alt, meta);
        self.chart
            .pointer_up(event(id, pointer_type, button, x, y, time_ms, mods));
    }

    /// `pointercancel`.
    #[wasm_bindgen(js_name = pointerCancel)]
    pub fn pointer_cancel(&mut self, id: i32) {
        self.chart.pointer_cancel(u64::from(id.unsigned_abs()));
    }

    /// `pointerleave` (mouse left the canvas).
    #[wasm_bindgen(js_name = pointerLeave)]
    pub fn pointer_leave(&mut self) {
        self.chart.pointer_leave();
    }

    /// Time of the bar under this chart's own crosshair (UTC ms), if there is one.
    #[wasm_bindgen(js_name = crosshairTime)]
    pub fn crosshair_time(&self) -> Option<f64> {
        self.chart.crosshair()?.time.map(|t| t as f64)
    }

    /// Marks the time under another chart's crosshair; `undefined` removes the mark.
    #[wasm_bindgen(js_name = linkCrosshair)]
    pub fn link_crosshair(&mut self, time: Option<f64>) {
        self.chart.link_crosshair(time.map(|t| t as i64));
    }

    /// `wheel`, with deltas converted to pixels (`deltaMode` 1 = lines: multiply by ~40).
    #[allow(clippy::too_many_arguments)]
    pub fn wheel(
        &mut self,
        x: f64,
        y: f64,
        dx: f64,
        dy: f64,
        shift: bool,
        ctrl: bool,
        alt: bool,
        meta: bool,
    ) {
        let mods = Modifiers {
            shift,
            ctrl,
            alt,
            meta,
        };
        self.chart.wheel(x, y, dx, dy, mods);
    }

    /// Native pinch (e.g. Safari `gesturechange`): zoom by `scale` around (cx, cy).
    pub fn pinch(&mut self, cx: f64, cy: f64, scale: f64) {
        self.chart.pinch(cx, cy, scale);
    }

    /// `keydown` with `KeyboardEvent.code`. Returns `true` if handled (then call
    /// `preventDefault`).
    pub fn key(&mut self, code: &str, shift: bool, ctrl: bool, alt: bool, meta: bool) -> bool {
        let Some(key) = map_key(code) else {
            return false;
        };
        self.chart.key(
            key,
            Modifiers {
                shift,
                ctrl,
                alt,
                meta,
            },
        )
    }

    /// Advances timers (touch long press) to `now_ms` (same clock as `event.timeStamp`).
    pub fn tick(&mut self, now_ms: f64) {
        self.chart.tick(now_ms);
    }

    /// When `tick` should be called next, if a timer is pending.
    #[wasm_bindgen(js_name = nextDeadline)]
    pub fn next_deadline(&self) -> Option<f64> {
        self.chart.next_deadline()
    }

    /// Whether the next `render` call will draw.
    #[wasm_bindgen(js_name = needsRender)]
    pub fn needs_render(&self) -> bool {
        self.chart.is_dirty()
    }

    /// Draws if something changed. Returns `true` if a frame was drawn.
    pub fn render(&mut self) -> Result<bool, JsError> {
        self.surface.render(&mut self.chart).map_err(js_err)
    }

    /// Draws even if nothing changed, so that the canvas can be copied (`drawImage`) in the
    /// same task; later the browser may have dropped its content. `false` if the surface
    /// was not ready.
    pub fn redraw(&mut self) -> Result<bool, JsError> {
        self.chart.mark_dirty();
        self.render()
    }

    /// Name of the graphics backend in use (`"BrowserWebGpu"` or `"Gl"`).
    pub fn backend(&self) -> String {
        format!("{:?}", self.surface.adapter_info().backend)
    }
}

fn modifiers(
    shift: Option<bool>,
    ctrl: Option<bool>,
    alt: Option<bool>,
    meta: Option<bool>,
) -> Modifiers {
    Modifiers {
        shift: shift.unwrap_or(false),
        ctrl: ctrl.unwrap_or(false),
        alt: alt.unwrap_or(false),
        meta: meta.unwrap_or(false),
    }
}

fn event(
    id: i32,
    pointer_type: &str,
    button: i16,
    x: f64,
    y: f64,
    time_ms: f64,
    mods: Modifiers,
) -> PointerEvent {
    PointerEvent {
        id: u64::from(id.unsigned_abs()),
        kind: pointer_kind(pointer_type),
        button: pointer_button(button),
        x,
        y,
        time_ms,
        mods,
    }
}
