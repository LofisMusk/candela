//! Chart demo window for local iteration: `cargo run -p candela-chart --example demo`.
//!
//! Generated hourly bars with a simulated live last bar (updated every second).
//! Mouse: hover = crosshair, drag = pan, wheel = zoom, drag the axes to scale.
//! Trackpad pinch and touch screens work too. Keys: the shared keymap (arrows, `Mod+↑/↓`,
//! `Alt+R/I/L/P`, `Esc`) plus `T` to switch between the dark and light theme.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use candela_chart::{
    Bar, Chart, ChartSurface, Key, Modifiers, PointerButton, PointerEvent, PointerKind, ThemeKind,
};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

const HOUR: i64 = 3_600_000;
const LIVE_INTERVAL: Duration = Duration::from_secs(1);

/// Deterministic xorshift generator, so the demo looks the same on every run.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    fn signed(&mut self) -> f64 {
        self.next() * 2.0 - 1.0
    }
}

fn sample_bars(rng: &mut Rng, n: usize) -> Vec<Bar> {
    let start = 1_735_689_600_000 - n as i64 * HOUR; // ends at 2025-01-01T00:00Z
    let mut price = 100.0f64;
    (0..n)
        .map(|i| {
            let open = price;
            let close = (open * (1.0 + rng.signed() * 0.012)).max(0.01);
            let high = open.max(close) * (1.0 + rng.next() * 0.006);
            let low = open.min(close) * (1.0 - rng.next() * 0.006);
            price = close;
            Bar {
                time: start + i as i64 * HOUR,
                open,
                high,
                low,
                close,
                volume: 500.0 + rng.next() * 1500.0 * (1.0 + (close - open).abs() / open * 50.0),
            }
        })
        .collect()
}

struct State {
    window: Arc<Window>,
    surface: ChartSurface,
    chart: Chart,
    cursor: (f64, f64),
    mods: Modifiers,
    live_ticks: u32,
}

struct App {
    started: Instant,
    rng: Rng,
    state: Option<State>,
    next_live: Instant,
}

impl App {
    fn now_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }

    fn live_update(&mut self) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        let Some(mut bar) = state.chart.bars().last().copied() else {
            return;
        };
        state.live_ticks += 1;
        if state.live_ticks % 10 == 0 {
            // Start a new bar every ten updates.
            bar = Bar {
                time: bar.time + HOUR,
                open: bar.close,
                high: bar.close,
                low: bar.close,
                close: bar.close,
                volume: 0.0,
            };
        }
        bar.close *= 1.0 + self.rng.signed() * 0.003;
        bar.high = bar.high.max(bar.close);
        bar.low = bar.low.min(bar.close);
        bar.volume += self.rng.next() * 200.0;
        state.chart.update_last_bar(bar);
    }
}

fn pointer(
    id: u64,
    kind: PointerKind,
    button: PointerButton,
    pos: (f64, f64),
    t: f64,
) -> PointerEvent {
    PointerEvent {
        id,
        kind,
        button,
        x: pos.0,
        y: pos.1,
        time_ms: t,
    }
}

fn logical(p: PhysicalPosition<f64>, scale: f64) -> (f64, f64) {
    (p.x / scale, p.y / scale)
}

fn map_key(code: KeyCode) -> Option<Key> {
    Some(match code {
        KeyCode::ArrowLeft => Key::ArrowLeft,
        KeyCode::ArrowRight => Key::ArrowRight,
        KeyCode::ArrowUp => Key::ArrowUp,
        KeyCode::ArrowDown => Key::ArrowDown,
        KeyCode::Escape => Key::Escape,
        KeyCode::KeyR => Key::Character('r'),
        KeyCode::KeyI => Key::Character('i'),
        KeyCode::KeyL => Key::Character('l'),
        KeyCode::KeyP => Key::Character('p'),
        _ => return None,
    })
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Candela chart demo")
            .with_inner_size(LogicalSize::new(1100.0, 650.0));
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                eprintln!("cannot create window: {e}");
                event_loop.exit();
                return;
            }
        };
        let size = window.inner_size();
        let scale = window.scale_factor();
        let surface =
            match pollster::block_on(ChartSurface::new(window.clone(), size.width, size.height)) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("cannot create chart surface: {e}");
                    event_loop.exit();
                    return;
                }
            };
        println!("rendering with {:?}", surface.adapter_info().backend);
        let mut chart = Chart::new(
            f64::from(size.width) / scale,
            f64::from(size.height) / scale,
            scale,
        );
        chart.set_apple_keymap(cfg!(target_os = "macos"));
        chart.set_title("DEMO:SAMPLE · 1h");
        chart.set_bars(sample_bars(&mut self.rng, 5000));
        window.request_redraw();
        self.state = Some(State {
            window,
            surface,
            chart,
            cursor: (0.0, 0.0),
            mods: Modifiers::default(),
            live_ticks: 0,
        });
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let now = self.now_ms();
        let Some(state) = self.state.as_mut() else {
            return;
        };
        let scale = state.window.scale_factor();
        let chart = &mut state.chart;
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => {
                state.surface.resize(size.width, size.height);
                chart.resize(
                    f64::from(size.width) / scale,
                    f64::from(size.height) / scale,
                    scale,
                );
            }
            WindowEvent::ModifiersChanged(m) => {
                let s = m.state();
                state.mods = Modifiers {
                    shift: s.shift_key(),
                    ctrl: s.control_key(),
                    alt: s.alt_key(),
                    meta: s.super_key(),
                };
            }
            WindowEvent::CursorMoved { position, .. } => {
                state.cursor = logical(position, scale);
                let ev = pointer(
                    0,
                    PointerKind::Mouse,
                    PointerButton::Primary,
                    state.cursor,
                    now,
                );
                chart.pointer_move(ev);
            }
            WindowEvent::CursorLeft { .. } => chart.pointer_leave(),
            WindowEvent::MouseInput {
                state: pressed,
                button,
                ..
            } => {
                let button = match button {
                    MouseButton::Left => PointerButton::Primary,
                    MouseButton::Right => PointerButton::Secondary,
                    _ => PointerButton::Middle,
                };
                let ev = pointer(0, PointerKind::Mouse, button, state.cursor, now);
                match pressed {
                    ElementState::Pressed => chart.pointer_down(ev),
                    ElementState::Released => chart.pointer_up(ev),
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (f64::from(x) * 40.0, f64::from(y) * 40.0),
                    MouseScrollDelta::PixelDelta(p) => (p.x / scale, p.y / scale),
                };
                // winit: positive = scroll up/left; the chart expects positive = down/right.
                chart.wheel(state.cursor.0, state.cursor.1, -dx, -dy, state.mods);
            }
            WindowEvent::PinchGesture { delta, .. } => {
                chart.pinch(state.cursor.0, state.cursor.1, 1.0 + delta);
            }
            WindowEvent::Touch(touch) => {
                let pos = logical(touch.location, scale);
                let ev = pointer(
                    touch.id + 1,
                    PointerKind::Touch,
                    PointerButton::Primary,
                    pos,
                    now,
                );
                match touch.phase {
                    TouchPhase::Started => chart.pointer_down(ev),
                    TouchPhase::Moved => chart.pointer_move(ev),
                    TouchPhase::Ended => chart.pointer_up(ev),
                    TouchPhase::Cancelled => chart.pointer_cancel(ev.id),
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if let PhysicalKey::Code(code) = event.physical_key {
                    if code == KeyCode::KeyT && state.mods == Modifiers::default() {
                        let next = match chart.theme().kind {
                            ThemeKind::Dark => ThemeKind::Light,
                            ThemeKind::Light => ThemeKind::Dark,
                        };
                        chart.set_theme(next);
                    } else if let Some(key) = map_key(code) {
                        chart.key(key, state.mods);
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                if let Err(e) = state.surface.render(chart) {
                    eprintln!("render error: {e}");
                }
            }
            _ => {}
        }
        if state.chart.is_dirty() {
            state.window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = self.now_ms();
        if Instant::now() >= self.next_live {
            self.next_live = Instant::now() + LIVE_INTERVAL;
            self.live_update();
        }
        let mut wake = self.next_live;
        if let Some(state) = self.state.as_mut() {
            state.chart.tick(now);
            if let Some(deadline) = state.chart.next_deadline() {
                let at = self.started + Duration::from_secs_f64(deadline.max(0.0) / 1000.0);
                wake = wake.min(at);
            }
            if state.chart.is_dirty() {
                state.window.request_redraw();
            }
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(wake));
    }
}

fn main() -> Result<()> {
    let event_loop = EventLoop::new()?;
    let mut app = App {
        started: Instant::now(),
        rng: Rng(0x2545_F491_4F6C_DD1D),
        state: None,
        next_live: Instant::now() + LIVE_INTERVAL,
    };
    event_loop.run_app(&mut app)?;
    Ok(())
}
