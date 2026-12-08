//! Browser bindings (only compiled for `wasm32`).

use candela_chart::{
    Bar, Chart, ChartSurface, Key, Modifiers, PointerButton, PointerEvent, PointerKind, ThemeKind,
};
use wasm_bindgen::prelude::*;
use web_sys::HtmlCanvasElement;

/// Number of `f64` values per bar in [`CandelaChart::set_bars`].
const BAR_STRIDE: usize = 6;

fn js_err(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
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
    Ok(CandelaChart {
        chart: Chart::new(css_w, css_h, dpr),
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
    chart: Chart,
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
        let (chunks, rest) = data.as_chunks::<BAR_STRIDE>();
        if !rest.is_empty() {
            return Err(JsError::new("bar data length must be a multiple of 6"));
        }
        let bars = chunks
            .iter()
            .map(|&[time, open, high, low, close, volume]| Bar {
                time: time as i64,
                open,
                high,
                low,
                close,
                volume,
            })
            .collect();
        self.chart.set_bars(bars);
        Ok(())
    }

    /// Updates the latest bar (same time) or appends a newer one. Returns `false` if the bar
    /// is older than the latest bar and was ignored.
    #[wasm_bindgen(js_name = updateLastBar)]
    pub fn update_last_bar(
        &mut self,
        time: f64,
        open: f64,
        high: f64,
        low: f64,
        close: f64,
        volume: f64,
    ) -> bool {
        self.chart.update_last_bar(Bar {
            time: time as i64,
            open,
            high,
            low,
            close,
            volume,
        })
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

    /// Resets the view (same as `Alt+R`).
    #[wasm_bindgen(js_name = resetView)]
    pub fn reset_view(&mut self) {
        self.chart.reset_view();
    }

    /// `pointerdown`: `pointer_type` is `PointerEvent.pointerType`, `button` is
    /// `PointerEvent.button`.
    #[wasm_bindgen(js_name = pointerDown)]
    pub fn pointer_down(
        &mut self,
        id: i32,
        pointer_type: &str,
        button: i16,
        x: f64,
        y: f64,
        time_ms: f64,
    ) {
        self.chart
            .pointer_down(event(id, pointer_type, button, x, y, time_ms));
    }

    /// `pointermove`.
    #[wasm_bindgen(js_name = pointerMove)]
    pub fn pointer_move(&mut self, id: i32, pointer_type: &str, x: f64, y: f64, time_ms: f64) {
        self.chart
            .pointer_move(event(id, pointer_type, 0, x, y, time_ms));
    }

    /// `pointerup`.
    #[wasm_bindgen(js_name = pointerUp)]
    pub fn pointer_up(
        &mut self,
        id: i32,
        pointer_type: &str,
        button: i16,
        x: f64,
        y: f64,
        time_ms: f64,
    ) {
        self.chart
            .pointer_up(event(id, pointer_type, button, x, y, time_ms));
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

    /// Name of the graphics backend in use (`"BrowserWebGpu"` or `"Gl"`).
    pub fn backend(&self) -> String {
        format!("{:?}", self.surface.adapter_info().backend)
    }
}

fn event(id: i32, pointer_type: &str, button: i16, x: f64, y: f64, time_ms: f64) -> PointerEvent {
    PointerEvent {
        id: u64::from(id.unsigned_abs()),
        kind: pointer_kind(pointer_type),
        button: pointer_button(button),
        x,
        y,
        time_ms,
    }
}
