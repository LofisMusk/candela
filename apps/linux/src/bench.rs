//! `--bench SECONDS`: pans the chart, one drag step per frame like a hand would, and prints
//! what a frame costs. For checking `host/` after an update of wgpu or GTK; the numbers it
//! was chosen by are in docs/roadmap.md (open decision #2).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use candela_chart::{Modifiers, PointerButton, PointerEvent, PointerKind};
use gtk::glib;
use gtk::prelude::*;

use crate::chart_view::{ChartView, SharedChart};

/// Frames ignored at the start (pipelines, glyphs, the window opening).
const WARM_UP: usize = 60;

/// Measures for `time`, prints the result and closes the window.
pub fn run(view: &ChartView, chart: SharedChart, time: Duration) {
    let frames = Rc::new(RefCell::new(Vec::<Duration>::new()));
    let log = frames.clone();
    let connected = Cell::new(false);
    let n = Cell::new(0);
    let started = Cell::new(Instant::now());
    view.add_tick_callback(move |view, clock| {
        if !connected.replace(true) {
            // The main thread's time from the start of a frame to the end of its paint.
            let start = Rc::new(Cell::new(Instant::now()));
            let end = start.clone();
            clock.connect_before_paint(move |_| start.set(Instant::now()));
            let log = log.clone();
            clock.connect_after_paint(move |_| log.borrow_mut().push(end.get().elapsed()));
        }
        step(&mut chart.borrow_mut(), n.replace(n.get() + 1));
        view.queue_draw();
        if n.get() == WARM_UP {
            frames.borrow_mut().clear();
            started.set(Instant::now());
        }
        if n.get() < WARM_UP * 2 || started.get().elapsed() < time {
            return glib::ControlFlow::Continue;
        }
        let mut times = frames.take();
        times.sort();
        let at = |p: usize| {
            let t = times.get(times.len() * p / 100).copied();
            t.unwrap_or_default().as_secs_f64() * 1e3
        };
        println!(
            "{}\nmain thread per frame: p50 {:.2} ms, p95 {:.2} ms; {:.1} fps",
            view.describe(),
            at(50),
            at(95),
            times.len() as f64 / started.get().elapsed().as_secs_f64(),
        );
        if let Some(window) = view.root().and_downcast::<gtk::Window>() {
            window.close();
        }
        glib::ControlFlow::Break
    });
}

/// One frame of a drag: 6 px per frame, back and forth.
fn step(chart: &mut candela_chart::Chart, n: usize) {
    let (w, h) = chart.size();
    let k = n % 200;
    let event = PointerEvent {
        id: 0,
        kind: PointerKind::Mouse,
        button: PointerButton::Primary,
        x: w * 0.3 + 6.0 * k.min(200 - k) as f64,
        y: h / 3.0,
        time_ms: n as f64 * 6.0,
        mods: Modifiers::default(),
    };
    if n == 0 {
        chart.pointer_down(event);
    } else {
        chart.pointer_move(event);
    }
}
