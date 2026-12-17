//! Realtime semantics ("Execution model" of the Pine v6 manual).
//!
//! * `barstate_flags_follow_the_manual`: a reference model encodes the manual's
//!   rules for every `barstate.*` flag, a `varip` counter and a `var` counter, and
//!   is compared with the runtime on every kind of update: history, the first
//!   tick of a realtime bar, further ticks, the close, a bar that never gets a
//!   final update, a bar that only gets its close (backfill), and the start of
//!   realtime marked by the host.
//! * `tick_replay_equals_history`: every runtime golden script, the built-in
//!   library and the drawing goldens are replayed with the second half of the
//!   bars arriving as realtime ticks. After each close the plots, alert
//!   conditions and drawing objects equal the history run, and so does the
//!   strategy report at the end.
//! * `varip_*`, `calc_on_every_tick_*`: `varip` in every place it can appear and
//!   strategy order handling on ticks, with exact values.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

use candela_model::Bar;
use candela_pine::{ChartContext, HostContext, Limits, Runtime, ScriptOutput, compile};

fn dir(sub: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(sub)
}

fn bars() -> Vec<Bar> {
    let text = fs::read_to_string(dir("data").join("bars.csv")).unwrap();
    text.lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let f: Vec<f64> = l.split(',').map(|x| x.parse().unwrap()).collect();
            Bar {
                time: f[0] as i64,
                open: f[1],
                high: f[2],
                low: f[3],
                close: f[4],
                volume: f[5],
            }
        })
        .collect()
}

fn runtime(src: &str) -> Runtime {
    match compile(src) {
        Ok(p) => Runtime::new(p, HostContext::default(), Limits::default()),
        Err(d) => panic!("compile errors: {d:?}"),
    }
}

/// The bar as it looks after a fraction `k` of its path (open → close),
/// with the extremes it reached so far.
fn partial(b: &Bar, k: f64) -> Bar {
    if k >= 1.0 {
        return *b;
    }
    let close = b.open + (b.close - b.open) * k;
    Bar {
        high: b.open.max(close),
        low: b.open.min(close),
        close,
        volume: b.volume * k,
        ..*b
    }
}

fn plot(out: &ScriptOutput, i: usize) -> f64 {
    out.plots[i].values[0]
}

// ---- barstate reference model ------------------------------------------------

const STATES: &str = r#"//@version=6
indicator("states")
varip int ticks = 0
ticks += 1
var int closes = 0
closes += 1
f = (barstate.isfirst ? 1 : 0) + (barstate.islast ? 2 : 0) + (barstate.ishistory ? 4 : 0)
     + (barstate.isrealtime ? 8 : 0) + (barstate.isnew ? 16 : 0) + (barstate.isconfirmed ? 32 : 0)
     + (barstate.islastconfirmedhistory ? 64 : 0)
plot(f, "flags")
plot(ticks, "ticks")
plot(closes, "closes")
plot(last_bar_index, "last_bar_index")
plot(last_bar_time, "last_bar_time")
"#;

#[derive(Clone, Copy, Debug)]
enum Ev {
    /// A historical bar (confirmed, before realtime).
    Hist(usize),
    /// A realtime update of bar `i` after fraction `k` of its path.
    Tick(usize, f64),
    /// The confirmed (closing) update of bar `i`.
    Close(usize),
    /// The host marks the end of history (`Runtime::mark_realtime`).
    Mark,
}

#[derive(Debug, PartialEq)]
struct Expect {
    bar_index: i64,
    flags: Vec<&'static str>,
    ticks: i64,
    closes: i64,
    last_bar_index: i64,
    last_bar_time: i64,
}

const FLAGS: [&str; 7] = [
    "isfirst",
    "islast",
    "ishistory",
    "isrealtime",
    "isnew",
    "isconfirmed",
    "islastconfirmedhistory",
];

fn flag_names(bits: i64) -> Vec<&'static str> {
    FLAGS
        .iter()
        .enumerate()
        .filter(|(i, _)| bits & (1 << i) != 0)
        .map(|(_, n)| *n)
        .collect()
}

/// The manual's rules ("Execution model", "Bar states"), written down
/// independently of the runtime. `ctx_last` is the dataset's last bar when the
/// script started and `forming` whether that bar is a realtime bar.
fn model(events: &[Ev], bars: &[Bar], ctx_last: usize, forming: bool) -> Vec<Expect> {
    let mut m = Model {
        bars,
        ctx_last,
        forming,
        confirmed: 0,
        pending: None,
        realtime_from: None,
        executions: 0,
        out: Vec::new(),
    };
    for ev in events {
        match *ev {
            Ev::Hist(i) => {
                m.step(i, false, false);
                m.confirmed += 1;
            }
            Ev::Tick(i, _) => {
                m.close_pending(i);
                m.realtime_from.get_or_insert(i);
                m.step(i, true, false);
                m.pending = Some(i);
            }
            Ev::Close(i) => {
                m.close_pending(i);
                m.step(i, false, false);
                m.confirmed += 1;
                m.pending = None;
            }
            Ev::Mark => {
                m.realtime_from.get_or_insert(m.confirmed);
            }
        }
    }
    m.out
}

struct Model<'a> {
    bars: &'a [Bar],
    ctx_last: usize,
    forming: bool,
    /// Bars committed so far.
    confirmed: usize,
    /// The bar that got ticks but no close yet.
    pending: Option<usize>,
    realtime_from: Option<usize>,
    /// What a `varip` counter counts: every execution.
    executions: i64,
    out: Vec<Expect>,
}

impl Model<'_> {
    /// A newer bar confirms the pending one with its last values; that
    /// execution runs (and counts for `varip`) but its output is discarded.
    fn close_pending(&mut self, i: usize) {
        if let Some(p) = self.pending.filter(|p| *p != i) {
            self.step(p, false, true);
            self.confirmed += 1;
            self.pending = None;
        }
    }

    fn step(&mut self, i: usize, is_tick: bool, implicit: bool) {
        self.executions += 1;
        // Realtime: any tick, and every update of a bar at or after the
        // first realtime bar, its closing update included.
        let realtime = is_tick || self.realtime_from.is_some_and(|r| i >= r);
        // isnew: every historical bar; a realtime bar's first update only.
        let is_new = self.pending != Some(i);
        // The bar being updated is the last one; on an implicit close too
        // (it was the last bar when it closed).
        let last = if implicit { i } else { self.ctx_last.max(i) };
        let mut f = Vec::new();
        if i == 0 {
            f.push("isfirst");
        }
        if i >= last {
            f.push("islast");
        }
        f.push(if realtime { "isrealtime" } else { "ishistory" });
        if is_new {
            f.push("isnew");
        }
        if !is_tick {
            f.push("isconfirmed");
        }
        // The dataset's last bar when the market is closed, else the bar
        // before the forming one.
        let target = if self.forming {
            self.ctx_last - 1
        } else {
            self.ctx_last
        };
        if !is_tick && !realtime && i == target {
            f.push("islastconfirmedhistory");
        }
        if !implicit {
            f.sort_by_key(|n| FLAGS.iter().position(|x| x == n));
            self.out.push(Expect {
                bar_index: i as i64,
                flags: f,
                ticks: self.executions,
                // A `var` counter: committed closes plus this execution.
                closes: self.confirmed as i64 + 1,
                last_bar_index: last as i64,
                last_bar_time: self.bars[last].time,
            });
        }
    }
}

fn actual(events: &[Ev], bars: &[Bar], ctx_last: usize, forming: bool) -> Vec<Expect> {
    let mut rt = runtime(STATES);
    rt.set_chart_context(ChartContext {
        last_bar_index: Some(ctx_last as i64),
        last_bar_time: Some(bars[ctx_last].time),
        last_bar_realtime: forming,
        ..ChartContext::default()
    });
    let mut out = Vec::new();
    for ev in events {
        let o = match *ev {
            Ev::Hist(i) | Ev::Close(i) => rt.update(&bars[i], true).unwrap(),
            Ev::Tick(i, k) => rt.update(&partial(&bars[i], k), false).unwrap(),
            Ev::Mark => {
                rt.mark_realtime();
                continue;
            }
        };
        out.push(Expect {
            bar_index: o.bar_index,
            flags: flag_names(plot(&o, 0) as i64),
            ticks: plot(&o, 1) as i64,
            closes: plot(&o, 2) as i64,
            last_bar_index: plot(&o, 3) as i64,
            last_bar_time: plot(&o, 4) as i64,
        });
    }
    out
}

fn check(name: &str, events: &[Ev], ctx_last: usize, forming: bool) {
    let bars = bars();
    let want = model(events, &bars, ctx_last, forming);
    let got = actual(events, &bars, ctx_last, forming);
    assert_eq!(got.len(), want.len(), "{name}: number of outputs");
    for (k, (g, w)) in got.iter().zip(&want).enumerate() {
        assert_eq!(g, w, "{name}: update {k} ({:?})", events.get(k));
    }
}

#[test]
fn barstate_flags_follow_the_manual() {
    use Ev::*;
    // Market closed when the script starts: the dataset's last bar (4) is
    // confirmed history. Then a realtime bar with ticks and a close, a bar
    // that never gets its final update, a backfilled bar that only gets its
    // close, and one more bar.
    check(
        "closed market",
        &[
            Hist(0),
            Hist(1),
            Hist(2),
            Hist(3),
            Hist(4),
            Tick(5, 0.3),
            Tick(5, 0.6),
            Tick(5, 1.0),
            Close(5),
            Tick(6, 0.5),
            Tick(7, 0.5), // confirms 6 implicitly
            Close(7),
            Close(8), // only a close: still a realtime bar
            Tick(9, 1.0),
            Close(9),
        ],
        4,
        false,
    );
    // Market open: the dataset's last bar (5) is forming, so bar 4 is the
    // last confirmed historical bar.
    check(
        "open market",
        &[
            Hist(0),
            Hist(1),
            Hist(2),
            Hist(3),
            Hist(4),
            Tick(5, 0.5),
            Tick(5, 1.0),
            Close(5),
            Tick(6, 1.0),
            Tick(6, 1.0),
        ],
        5,
        true,
    );
    // A feed that only sends closes: the host marks where history ends.
    check(
        "marked",
        &[
            Hist(0),
            Hist(1),
            Hist(2),
            Mark,
            Close(3),
            Close(4),
            Tick(5, 0.5),
        ],
        2,
        false,
    );
}

// ---- tick replay ------------------------------------------------------------

/// Scripts whose values legitimately differ between historical and realtime
/// bars (Pine scripts that "repaint" on purpose).
fn realtime_sensitive(src: &str) -> bool {
    [
        "varip",
        "barstate.isrealtime",
        "barstate.ishistory",
        "barstate.isnew",
        "barstate.islastconfirmedhistory",
        "timenow",
    ]
    .iter()
    .any(|k| src.contains(k))
}

fn sources() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for sub in ["scripts", "drawings"] {
        for e in fs::read_dir(dir(sub)).unwrap() {
            let p = e.unwrap().path();
            let name = p.file_stem().unwrap().to_string_lossy().into_owned();
            let take = p.extension().is_some_and(|x| x == "pine")
                && (sub == "drawings" || name.starts_with("run_"));
            if take {
                out.push((format!("{sub}/{name}"), fs::read_to_string(&p).unwrap()));
            }
        }
    }
    out.sort();
    for s in candela_pine::builtin_scripts() {
        out.push((format!("lib_{}", s.id), s.source.to_owned()));
    }
    out
}

/// How a realtime bar arrives.
#[derive(Clone, Copy, Debug)]
enum Arrival {
    /// Three ticks, the last one with the final values, then the close.
    Ticks,
    /// Two ticks and no final update: the next bar confirms it.
    NoClose,
    /// Only the close (a bar backfilled after a gap).
    CloseOnly,
}

fn strip(o: &ScriptOutput) -> String {
    // `alert()` events are not rolled back; tests/alerts.rs covers them.
    format!(
        "{:?}",
        ScriptOutput {
            alerts: Vec::new(),
            ..o.clone()
        }
    )
}

#[test]
fn tick_replay_equals_history() {
    let bars = bars();
    let n = bars.len();
    let split = n / 2;
    let ctx = ChartContext {
        last_bar_index: Some(n as i64 - 1),
        last_bar_time: Some(bars[n - 1].time),
        ..ChartContext::default()
    };
    let mut replayed = 0;
    for (name, src) in sources() {
        if realtime_sensitive(&src) || compile(&src).is_err() {
            continue;
        }
        replayed += 1;
        let mut hist = runtime(&src);
        hist.set_chart_context(ctx.clone());
        let mut live = runtime(&src);
        live.set_chart_context(ctx.clone());
        let strategy = live.strategy_props().is_some();
        for (i, bar) in bars.iter().enumerate() {
            let want = hist.update(bar, true).unwrap();
            if i < split {
                let got = live.update(bar, true).unwrap();
                assert_eq!(strip(&got), strip(&want), "{name}: history bar {i}");
                continue;
            }
            let arrival = match (i - split) % 3 {
                _ if i == n - 1 => Arrival::Ticks,
                0 => Arrival::Ticks,
                1 => Arrival::NoClose,
                _ => Arrival::CloseOnly,
            };
            let ticks: &[f64] = match arrival {
                Arrival::Ticks => &[0.4, 0.7, 1.0],
                Arrival::NoClose => &[0.5, 1.0],
                Arrival::CloseOnly => &[],
            };
            for &k in ticks {
                let got = live.update(&partial(bar, k), false).unwrap();
                assert!(!got.confirmed);
                if k >= 1.0 && !strategy {
                    // A tick with the bar's final values shows what the close will.
                    assert_eq!(
                        format!("{:?}", got.plots),
                        format!("{:?}", want.plots),
                        "{name}: last tick of bar {i}"
                    );
                    assert_eq!(
                        format!("{:?}", live.drawings()),
                        format!("{:?}", hist.drawings()),
                        "{name}: objects after the last tick of bar {i}"
                    );
                }
            }
            if !matches!(arrival, Arrival::NoClose) {
                let got = live.update(bar, true).unwrap();
                assert_eq!(strip(&got), strip(&want), "{name}: close of bar {i}");
                assert_eq!(
                    format!("{:?}", live.drawings()),
                    format!("{:?}", hist.drawings()),
                    "{name}: objects after the close of bar {i}"
                );
            }
        }
        assert_eq!(
            live.strategy_report(),
            hist.strategy_report(),
            "{name}: strategy report"
        );
    }
    assert!(replayed > 40, "only {replayed} scripts were replayed");
}

// ---- varip --------------------------------------------------------------------

/// Feeds bar `i` as `k` ticks plus the close and returns the outputs.
fn feed(rt: &mut Runtime, bar: &Bar, ticks: &[f64]) -> Vec<ScriptOutput> {
    let mut out: Vec<ScriptOutput> = ticks
        .iter()
        .map(|&k| rt.update(&partial(bar, k), false).unwrap())
        .collect();
    out.push(rt.update(bar, true).unwrap());
    out
}

fn values(outs: &[ScriptOutput], plot_id: usize) -> Vec<f64> {
    outs.iter().map(|o| plot(o, plot_id)).collect()
}

#[test]
fn varip_scalars_and_functions_count_ticks() {
    let src = r#"//@version=6
indicator("v")
counter() =>
    varip int n = 0
    n += 1
    n
varip int ticks = 0
ticks += 1
var int closes = 0
closes += 1
int plain = 0
plain += 1
plot(ticks)
plot(closes)
plot(plain)
plot(counter())
"#;
    let bars = bars();
    let mut rt = runtime(src);
    for b in &bars[..3] {
        rt.update(b, true).unwrap();
    }
    let outs = feed(&mut rt, &bars[3], &[0.3, 0.6]);
    // varip: one per execution (3 history bars, then 2 ticks and the close).
    assert_eq!(values(&outs, 0), [4.0, 5.0, 6.0]);
    // var: rolled back before every tick, committed by the close.
    assert_eq!(values(&outs, 1), [4.0, 4.0, 4.0]);
    assert_eq!(values(&outs, 2), [1.0, 1.0, 1.0]);
    // varip inside a function: per call site, persists across ticks too.
    assert_eq!(values(&outs, 3), [4.0, 5.0, 6.0]);
    let outs = feed(&mut rt, &bars[4], &[0.5]);
    assert_eq!(values(&outs, 0), [7.0, 8.0]);
    assert_eq!(values(&outs, 1), [5.0, 5.0]);
}

#[test]
fn varip_collections_and_udt_fields_keep_tick_changes() {
    let src = r#"//@version=6
indicator("c")
type Counter
    int bars = 0
    varip int ticks = 0
varip array<float> seen = array.new<float>()
var array<float> rolled = array.new<float>()
var Counter c = Counter.new()
seen.push(close)
rolled.push(close)
c.bars += 1
c.ticks += 1
plot(seen.size())
plot(rolled.size())
plot(c.bars)
plot(c.ticks)
"#;
    let bars = bars();
    let mut rt = runtime(src);
    rt.update(&bars[0], true).unwrap();
    let outs = feed(&mut rt, &bars[1], &[0.3, 0.6, 1.0]);
    assert_eq!(values(&outs, 0), [2.0, 3.0, 4.0, 5.0]);
    assert_eq!(values(&outs, 1), [2.0, 2.0, 2.0, 2.0]);
    assert_eq!(values(&outs, 2), [2.0, 2.0, 2.0, 2.0]);
    assert_eq!(values(&outs, 3), [2.0, 3.0, 4.0, 5.0]);
}

#[test]
fn varip_drawing_handles_survive_ticks_and_var_ones_roll_back() {
    let src = r#"//@version=6
indicator("d", overlay = true)
varip label tickLabel = na
var label barLabel = na
if na(tickLabel)
    tickLabel := label.new(bar_index, close, "first tick")
tickLabel.set_y(close)
if na(barLabel)
    barLabel := label.new(bar_index, close, "bar")
plot(na(tickLabel) ? 0 : 1)
"#;
    let bars = bars();
    let mut rt = runtime(src);
    let t1 = rt.update(&partial(&bars[0], 0.5), false).unwrap();
    assert_eq!(plot(&t1, 0), 1.0);
    let d = rt.drawings();
    assert_eq!(d.labels.len(), 2, "both labels exist on the tick");
    let tick_id = d
        .labels
        .iter()
        .find(|l| l.text.text == "first tick")
        .unwrap()
        .id;
    rt.update(&partial(&bars[0], 1.0), false).unwrap();
    let d = rt.drawings();
    let texts: Vec<&str> = d.labels.iter().map(|l| l.text.text.as_str()).collect();
    assert_eq!(
        texts,
        ["first tick", "bar"],
        "no second varip label: {texts:?}"
    );
    let kept = d.labels.iter().find(|l| l.id == tick_id).unwrap();
    assert_eq!(kept.y, bars[0].close, "moved by the second tick");
    rt.update(&bars[0], true).unwrap();
    rt.update(&bars[1], true).unwrap();
    let d = rt.drawings();
    assert_eq!(d.labels.len(), 2, "{:?}", d.labels);
    assert_eq!(d.labels[0].id, tick_id);
    assert_eq!(d.labels[0].y, bars[1].close);
}

// ---- strategies on ticks --------------------------------------------------

const TICK_STRATEGY: &str = r#"//@version=6
strategy("t", calc_on_every_tick = CALC, initial_capital = 10000)
varip int runs = 0
runs += 1
if barstate.isrealtime and strategy.position_size == 0 and close > open
    strategy.entry("L", strategy.long, qty = 1)
plot(runs)
plot(strategy.position_size)
"#;

#[test]
fn strategies_without_calc_on_every_tick_wait_for_the_close() {
    let bars = bars();
    let mut rt = runtime(&TICK_STRATEGY.replace("CALC", "false"));
    for b in &bars[..10] {
        rt.update(b, true).unwrap();
    }
    let up = (10..bars.len())
        .find(|&i| bars[i].close > bars[i].open)
        .unwrap();
    for b in &bars[10..up] {
        rt.update(b, true).unwrap();
    }
    let outs = feed(&mut rt, &bars[up], &[0.5, 1.0]);
    assert!(plot(&outs[0], 0).is_nan(), "no execution on ticks");
    assert!(plot(&outs[1], 0).is_nan());
    assert_eq!(plot(&outs[2], 0), up as f64 + 1.0, "one run per bar");
    // The entry is placed at the close and fills at the next bar's open.
    let next = feed(&mut rt, &bars[up + 1], &[]);
    assert_eq!(plot(&next[0], 1), 1.0);
    let report = rt.strategy_report().unwrap();
    assert_eq!(report.trades[0].entry_price, bars[up + 1].open);
    assert_eq!(report.trades[0].entry_bar_index, up as i64 + 1);
}

#[test]
fn calc_on_every_tick_fills_on_the_next_tick_and_keeps_orders() {
    let bars = bars();
    let mut rt = runtime(&TICK_STRATEGY.replace("CALC", "true"));
    for b in &bars[..10] {
        rt.update(b, true).unwrap();
    }
    let i = (10..bars.len())
        .find(|&i| bars[i].close > bars[i].open)
        .unwrap();
    for b in &bars[10..i] {
        rt.update(b, true).unwrap();
    }
    let bar = bars[i];
    // First tick above the open: the script runs and places the entry.
    let t1 = rt.update(&partial(&bar, 0.5), false).unwrap();
    assert_eq!(plot(&t1, 0), i as f64 + 1.0);
    assert_eq!(plot(&t1, 1), 0.0);
    // Second tick: the order fills at this tick's price and is not rolled back.
    let t2 = rt.update(&partial(&bar, 0.8), false).unwrap();
    assert_eq!(plot(&t2, 0), i as f64 + 2.0);
    assert_eq!(plot(&t2, 1), 1.0);
    let close = rt.update(&bar, true).unwrap();
    assert_eq!(plot(&close, 1), 1.0);
    let report = rt.strategy_report().unwrap();
    assert_eq!(report.trades.len(), 1);
    let t = &report.trades[0];
    assert_eq!(t.entry_bar_index, i as i64);
    let tick_price = partial(&bar, 0.8).close;
    assert!(
        (t.entry_price - tick_price).abs() < 0.01 + 1e-9,
        "{} vs {tick_price}",
        t.entry_price
    );
    // One equity point per bar, ticks add none.
    assert_eq!(report.equity.len(), i + 1);
}
