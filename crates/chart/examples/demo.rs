//! Chart demo window for local iteration: `cargo run -p candela-chart --example demo`.
//!
//! Generated hourly bars with a simulated live last bar (updated every second).
//! Mouse: hover = crosshair, drag = pan, wheel = zoom, drag the axes to scale.
//! Trackpad pinch and touch screens work too. Keys: the shared keymap (arrows, `Mod+↑/↓`,
//! `Alt+R/I/L/P`, `Esc`) plus `T` to switch between the dark and light theme and `I` to
//! show or hide the indicators (built-in Pine scripts: BB and EMA on the price pane, RSI,
//! MACD and Volume in their own panes; drag the separators to resize them). Scrolling back
//! past the first bar loads older generated history in pages, like the apps do.
//!
//! Drawings: `1`..`9` pick a tool (trend line, ray, extended line, horizontal line,
//! horizontal ray, vertical line, fib retracement, rectangle, text), `0` the measure tool
//! (or `Shift`+drag), `M` cycles the magnet (off/weak/strong), `S` toggles "stay in drawing
//! mode", `K` locks/unlocks all drawings, `H` hides/shows them; the shared shortcuts
//! (`Alt+T/H/J/V/F`, `Alt+Shift+R`, `Delete`, `Esc`) work too. Changes are printed as JSON,
//! the way a host would store them.
//!
//! Paper trading: a fake long position with a buy limit order below it. Drag the order to
//! move it, drag the position up/down to add a take profit or stop loss, click a "×" to
//! cancel an order or close the position; the demo plays the host and confirms every
//! action (printed), and re-sets the lines on every live tick with the new P&L. Strategy
//! markers (fake fills every 40 bars) sit on the recent bars; `C` toggles their
//! connecting lines.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use candela_chart::{
    Bar, BracketKind, Chart, ChartSurface, DrawingKind, Key, MagnetMode, MarkerKind, Modifiers,
    PointerButton, PointerEvent, PointerKind, ThemeKind, ToolKind, TradeMarker, TradeSide,
    TradingLine, TradingLineEvent, TradingLineKind,
};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};

const HOUR: i64 = 3_600_000;
const LIVE_INTERVAL: Duration = Duration::from_secs(1);
/// Built-in indicators added at start-up.
const INDICATORS: [&str; 5] = ["bb", "ema", "rsi", "macd", "volume"];
/// Our own script showing Pine drawing objects: pivot labels (hover for a tooltip), a
/// box that moves with every bar and a table.
const OBJECTS_DEMO: &str = r##"//@version=6
indicator("Pine objects", overlay = true, max_labels_count = 100)
ph = ta.pivothigh(high, 5, 5)
pl = ta.pivotlow(low, 5, 5)
if not na(ph)
    label.new(bar_index - 5, ph, str.tostring(ph, "#.##"), color = #F23645, textcolor = #FFFFFF, size = size.small, tooltip = "Pivot high")
if not na(pl)
    label.new(bar_index - 5, pl, str.tostring(pl, "#.##"), style = label.style_label_up, color = #089981, textcolor = #FFFFFF, size = size.small, tooltip = "Pivot low")
var rng = box.new(bar_index, high, bar_index, low, border_color = #2962FF, bgcolor = #2962FF1A, text = "30-bar range", text_size = size.small, text_color = #2962FF, text_halign = text.align_right, text_valign = text.align_top)
box.set_lefttop(rng, bar_index - 30, ta.highest(high, 30))
box.set_rightbottom(rng, bar_index, ta.lowest(low, 30))
var t = table.new(position.bottom_right, 2, 2, bgcolor = #1E222DCC, border_width = 1, border_color = #434651)
table.cell(t, 0, 0, "Close", text_color = #B2B5BE)
table.cell(t, 1, 0, str.tostring(close, "#.##"), text_color = close >= open ? #089981 : #F23645)
table.cell(t, 0, 1, "RSI 14", text_color = #B2B5BE)
table.cell(t, 1, 1, str.tostring(ta.rsi(close, 14), "#.0"), text_color = #D1D4DC, tooltip = "Relative strength index")
"##;
/// Older bars generated per history request, and the total available.
const HISTORY_PAGE: usize = 1000;
const HISTORY_LIMIT: usize = 20_000;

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

/// `n` bars ending just before `first`, walking the price backwards.
fn older_bars(rng: &mut Rng, first: &Bar, n: usize) -> Vec<Bar> {
    let mut price = first.open;
    let mut bars: Vec<Bar> = (1..=n as i64)
        .map(|i| {
            let close = price;
            let open = (close * (1.0 + rng.signed() * 0.012)).max(0.01);
            let high = open.max(close) * (1.0 + rng.next() * 0.006);
            let low = open.min(close) * (1.0 - rng.next() * 0.006);
            price = open;
            Bar {
                time: first.time - i * HOUR,
                open,
                high,
                low,
                close,
                volume: 500.0 + rng.next() * 1500.0,
            }
        })
        .collect();
    bars.reverse();
    bars
}

/// A fake paper account playing the host: one long position, a buy limit order and
/// optional bracket legs. It confirms every action the chart reports.
#[derive(Default)]
struct Broker {
    position: Option<(f64, f64)>,
    order: Option<f64>,
    take_profit: Option<f64>,
    stop_loss: Option<f64>,
}

impl Broker {
    fn new(last: f64) -> Self {
        Self {
            position: Some((last * 0.99, 2.0)),
            order: Some(last * 0.97),
            ..Self::default()
        }
    }

    fn lines(&self, last: f64) -> Vec<TradingLine> {
        let line = |id: &str, kind, side, price, qty| TradingLine {
            id: id.into(),
            kind,
            side,
            price,
            qty,
            label: None,
            pnl: None,
            draggable: true,
            cancellable: true,
            preview: false,
            pnl_from: None,
        };
        let mut out = Vec::new();
        if let Some((avg, qty)) = self.position {
            let mut p = line("pos", TradingLineKind::Position, TradeSide::Buy, avg, qty);
            p.pnl = Some((last - avg) * qty);
            out.push(p);
            if let Some(tp) = self.take_profit {
                out.push(line(
                    "tp",
                    TradingLineKind::TakeProfit,
                    TradeSide::Sell,
                    tp,
                    qty,
                ));
            }
            if let Some(sl) = self.stop_loss {
                out.push(line(
                    "sl",
                    TradingLineKind::StopLoss,
                    TradeSide::Sell,
                    sl,
                    qty,
                ));
            }
        }
        if let Some(price) = self.order {
            let mut o = line("ord", TradingLineKind::Order, TradeSide::Buy, price, 1.0);
            o.label = Some("BUY LMT".into());
            out.push(o);
        }
        out
    }

    /// Applies the chart's events; returns whether anything changed.
    fn apply(&mut self, events: Vec<TradingLineEvent>) -> bool {
        let changed = !events.is_empty();
        for e in events {
            println!("trading: {e:?}");
            match e {
                TradingLineEvent::Move { id, price } => match id.as_str() {
                    "ord" => self.order = Some(price),
                    "tp" => self.take_profit = Some(price),
                    "sl" => self.stop_loss = Some(price),
                    _ => {}
                },
                TradingLineEvent::Cancel { id } => match id.as_str() {
                    "ord" => self.order = None,
                    "tp" => self.take_profit = None,
                    "sl" => self.stop_loss = None,
                    _ => {
                        *self = Self {
                            order: self.order,
                            ..Self::default()
                        }
                    }
                },
                TradingLineEvent::CreateBracket { kind, price, .. } => match kind {
                    BracketKind::TakeProfit => self.take_profit = Some(price),
                    BracketKind::StopLoss => self.stop_loss = Some(price),
                },
            }
        }
        changed
    }
}

/// Fake strategy fills: a long entry and exit every 40 bars over the last 400 bars.
fn demo_markers(bars: &[Bar]) -> Vec<TradeMarker> {
    let start = bars.len().saturating_sub(400);
    (start..bars.len())
        .step_by(20)
        .enumerate()
        .map(|(k, i)| {
            let entry = k % 2 == 0;
            TradeMarker {
                time: bars[i].time,
                price: bars[i].close,
                side: if entry {
                    TradeSide::Buy
                } else {
                    TradeSide::Sell
                },
                kind: if entry {
                    MarkerKind::Entry
                } else {
                    MarkerKind::Exit
                },
                label: if entry { "Long" } else { "Close" }.into(),
                qty: 1.0,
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
    broker: Broker,
}

impl State {
    fn sync_trading(&mut self) {
        let last = self.chart.bars().last().map_or(0.0, |b| b.close);
        self.chart.set_trading_lines(self.broker.lines(last));
    }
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
        // A host re-sets the lines whenever the account changes (here: the P&L).
        state.sync_trading();
    }
}

fn pointer(
    id: u64,
    kind: PointerKind,
    button: PointerButton,
    pos: (f64, f64),
    t: f64,
    mods: Modifiers,
) -> PointerEvent {
    PointerEvent {
        id,
        kind,
        button,
        x: pos.0,
        y: pos.1,
        time_ms: t,
        mods,
    }
}

/// Demo-only hotkeys without modifiers; `true` if handled.
fn demo_drawing_key(chart: &mut Chart, code: KeyCode) -> bool {
    let digits = [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
    ];
    if let Some(i) = digits.iter().position(|&d| d == code) {
        chart.set_drawing_tool(Some(ToolKind::Draw(DrawingKind::ALL[i])));
        println!("tool: {}", DrawingKind::ALL[i].as_str());
        return true;
    }
    match code {
        KeyCode::Digit0 => {
            chart.set_drawing_tool(Some(ToolKind::Measure));
            println!("tool: measure");
        }
        KeyCode::KeyM => {
            let next = match chart.magnet() {
                MagnetMode::Off => MagnetMode::Weak,
                MagnetMode::Weak => MagnetMode::Strong,
                MagnetMode::Strong => MagnetMode::Off,
            };
            chart.set_magnet(next);
            println!("magnet: {}", next.as_str());
        }
        KeyCode::KeyS => {
            chart.set_stay_in_drawing_mode(!chart.stay_in_drawing_mode());
            println!("stay in drawing mode: {}", chart.stay_in_drawing_mode());
        }
        KeyCode::KeyK => {
            chart.set_drawings_locked(!chart.drawings_locked());
            println!("all drawings locked: {}", chart.drawings_locked());
        }
        KeyCode::KeyH => chart.set_drawings_hidden(!chart.drawings_hidden()),
        _ => return false,
    }
    true
}

/// Prints what the user changed, like a host persisting drawings would.
fn print_drawing_changes(chart: &mut Chart) {
    let changes = chart.take_drawing_changes();
    if changes.is_empty() {
        return;
    }
    for id in changes.created.iter().chain(&changes.updated) {
        if let Some(d) = chart.drawing(id) {
            println!("save {}", d.to_json());
        }
    }
    for id in &changes.removed {
        println!("delete {id}");
    }
    if changes.tool {
        let tool = chart.drawing_tool().map_or("cursor", |t| t.as_str());
        println!("tool: {tool}");
    }
    if let Some(m) = chart.measurement().filter(|m| !m.active) {
        println!(
            "measure: {:+.2} ({:+.2}%), {} bars",
            m.price_change, m.percent, m.bars
        );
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
        KeyCode::Delete => Key::Delete,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::KeyT => Key::Character('t'),
        KeyCode::KeyH => Key::Character('h'),
        KeyCode::KeyJ => Key::Character('j'),
        KeyCode::KeyV => Key::Character('v'),
        KeyCode::KeyF => Key::Character('f'),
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
        for id in INDICATORS {
            let Some(script) = candela_pine::builtin_script(id) else {
                continue;
            };
            if let Err(errors) = chart.add_indicator(script.source, BTreeMap::new()) {
                eprintln!("{id}: {errors:?}");
            }
        }
        if let Err(errors) = chart.add_indicator(OBJECTS_DEMO, BTreeMap::new()) {
            eprintln!("objects demo: {errors:?}");
        }
        chart.set_tick_size(Some(0.01));
        chart.set_trade_markers(demo_markers(chart.bars()));
        let broker = Broker::new(chart.bars().last().map_or(100.0, |b| b.close));
        window.request_redraw();
        let mut state = State {
            window,
            surface,
            chart,
            cursor: (0.0, 0.0),
            mods: Modifiers::default(),
            live_ticks: 0,
            broker,
        };
        state.sync_trading();
        self.state = Some(state);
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
                    state.mods,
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
                let ev = pointer(0, PointerKind::Mouse, button, state.cursor, now, state.mods);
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
                    state.mods,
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
                    } else if code == KeyCode::KeyI && state.mods == Modifiers::default() {
                        let ids: Vec<_> = chart
                            .indicators()
                            .iter()
                            .map(|i| (i.id(), !i.visible()))
                            .collect();
                        for (id, visible) in ids {
                            chart.set_indicator_visible(id, visible);
                        }
                    } else if code == KeyCode::KeyC && state.mods == Modifiers::default() {
                        chart.set_trade_marker_connectors(!chart.trade_marker_connectors());
                    } else if state.mods == Modifiers::default() && demo_drawing_key(chart, code) {
                        // handled
                    } else if let Some(key) = map_key(code) {
                        chart.key(key, state.mods);
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                if chart.take_history_request().is_some() {
                    // The apps fetch from the server here; the demo generates bars.
                    let page = if chart.bars().len() >= HISTORY_LIMIT {
                        Vec::new() // empty = start of history
                    } else {
                        older_bars(&mut self.rng, &chart.bars()[0], HISTORY_PAGE)
                    };
                    chart.prepend_bars(page);
                }
                print_drawing_changes(chart);
                let events = chart.take_trading_line_events();
                if state.broker.apply(events) {
                    state.sync_trading();
                }
                if let Err(e) = state.surface.render(&mut state.chart) {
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
