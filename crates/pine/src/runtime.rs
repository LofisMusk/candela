//! Bar-by-bar runtime.
//!
//! The script body runs once per bar update. Every variable lives in a slot
//! of a frame; every user-function call site owns a child frame and every
//! stateful built-in call site owns its state, so state is per call site.
//!
//! **Realtime rollback.** Running a bar never mutates committed state:
//! history is appended, `var` values are saved and `ta.*` states advance only
//! when a *confirmed* bar finishes ("commit"). An unconfirmed update starts
//! from the committed state, so recalculating the last bar on every tick
//! rolls back automatically. `varip` values are committed after every update.
//!
//! **Alerts.** `alertcondition()` values and `alert()` events are reported in
//! every [`ScriptOutput`], confirmed or not. Which `alert.freq_once_per_bar`
//! calls already fired on the current bar is kept outside the rolled-back
//! state (like `varip`): an alert that was reported on a tick has been sent and
//! is not reported again on the next tick or on the closing update.

use std::collections::VecDeque;

use candela_model::Bar;

use crate::Span;
use crate::alert::{AlertEvent, AlertFreq, AlertPlaceholders, AlertPlotValue};
use crate::ast::BinaryOp;
use crate::builtins::{BarVar, HostVar, Spec};
use crate::check::Program;
use crate::collections::exec::exec as coll_exec;
use crate::collections::{Heap, Obj, Udt};
use crate::drawing::{DrawEnv, Drawings, Store};
use crate::ir::{Block, Expr, FnIr, Mode, PointPlace, SiteKind, SlotInfo, Stmt};
use crate::output::{
    ChartContext, HostContext, InputKind, Limits, LogEvent, OutputKind, PlotInfo, PlotPoint, Prop,
    RuntimeError, ScriptInfo, ScriptOutput,
};
use crate::request::Requests;
use crate::state::{BState, Rolling, StateKind};
use crate::state_ext::ExtKind;
use crate::stdlib;
use crate::strategy::broker::Broker;
use crate::strategy::{StrategyProps, StrategyReport};
use crate::types::{Lit, Value};

#[path = "request/vm.rs"]
mod request_vm;

#[derive(Clone, Debug)]
struct Slot {
    cur: Value,
    committed: Option<Value>,
    epoch: u64,
    hist: Option<VecDeque<Value>>,
}

#[derive(Clone, Debug)]
enum Site {
    Empty,
    Frame(Box<Frame>),
    State(Box<BState>),
    Rolling(Box<Rolling>),
}

#[derive(Clone, Debug)]
struct Frame {
    slots: Vec<Slot>,
    sites: Vec<Site>,
    epoch: u64,
}

impl Frame {
    fn new(f: &FnIr) -> Frame {
        Frame {
            slots: f
                .slots
                .iter()
                .map(|s| Slot {
                    cur: Value::Na,
                    committed: None,
                    epoch: 0,
                    hist: s.hist.then(VecDeque::new),
                })
                .collect(),
            sites: f.sites.iter().map(|_| Site::Empty).collect(),
            epoch: 0,
        }
    }
}

/// Non-local control flow and errors while evaluating.
enum Ctl {
    Err(String, Span),
    Break,
    Continue,
}

type Res<T> = Result<T, Ctl>;

fn fail<T>(msg: impl Into<String>, span: Span) -> Res<T> {
    Err(Ctl::Err(msg.into(), span))
}

/// Host-injected clock returning milliseconds (any monotonic origin).
pub type Clock = Box<dyn FnMut() -> f64 + Send>;

/// Runs a compiled [`Program`] bar by bar.
pub struct Runtime {
    prog: Program,
    host: HostContext,
    /// Dataset and chart facts (`last_bar_index`, `chart.*`, …).
    chart: ChartContext,
    limits: Limits,
    clock: Option<Clock>,
    inputs: Vec<Value>,
    main: Frame,
    bars: VecDeque<Bar>,
    bar_count: i64,
    pending: Option<Bar>,
    epoch: u64,
    /// Output arguments resolved on the first bar (see [`Runtime::plots`]).
    run_props: Option<Vec<(u32, Prop)>>,
    /// Strategy state (strategies only), as of the last confirmed bar.
    strategy: Option<Broker>,
    /// Bar time of [`Runtime::fired`].
    fired_time: Option<i64>,
    /// `alert()` call instances (see [`Vm::call_path`]) with
    /// `freq_once_per_bar` that already fired on the bar at `fired_time`.
    fired: Vec<Vec<u32>>,
    /// Arrays, matrices, maps and objects as of the last confirmed bar.
    heap: Heap,
    /// Drawing objects as of the last confirmed bar.
    objects: Store,
    /// Drawing objects after the last unconfirmed update (dropped by the
    /// next confirmed one).
    preview_objects: Option<Store>,
    /// Changes whenever [`Runtime::drawings`] may have changed.
    drawings_rev: u64,
    /// `bar_index` of the first realtime bar: the first bar that got an
    /// unconfirmed update, or the bar after [`Runtime::mark_realtime`].
    /// Every update of it and of later bars is `barstate.isrealtime`.
    realtime_from: Option<i64>,
    /// `request.*` data, contexts and calls (`src/request/`).
    req: Requests,
}

impl std::fmt::Debug for Runtime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runtime")
            .field("title", &self.prog.info.title)
            .field("bar_count", &self.bar_count)
            .finish_non_exhaustive()
    }
}

impl Runtime {
    /// Prepares a run: resolves input values from `host.inputs` (falling
    /// back to defaults) and allocates the script state.
    pub fn new(program: Program, host: HostContext, limits: Limits) -> Self {
        let inputs = program
            .inputs
            .iter()
            .enumerate()
            .map(|(i, def)| {
                let given = host.inputs.get(&(i as u32));
                let v = given.and_then(|l| coerce_input(def.kind, l));
                match v {
                    Some(v) if def.options.is_empty() || def.options.contains(&v) => v,
                    _ => def.defval.clone(),
                }
            })
            .collect();
        let main = Frame::new(&program.main);
        let strategy = program.info.strategy.clone().map(|p| Broker::new(p, &host));
        let objects = Store::new(&program.info.props);
        Self {
            prog: program,
            host,
            chart: ChartContext::default(),
            limits,
            clock: None,
            inputs,
            main,
            bars: VecDeque::new(),
            bar_count: 0,
            pending: None,
            epoch: 0,
            run_props: None,
            strategy,
            fired_time: None,
            fired: Vec::new(),
            heap: Heap::default(),
            objects,
            preview_objects: None,
            drawings_rev: 0,
            realtime_from: None,
            req: Requests::default(),
        }
    }

    /// The drawing objects (`line`, `label`, `box`, `table`, `polyline`,
    /// `linefill`) that exist after the last update, including objects of an
    /// unconfirmed (realtime) update. A snapshot, not a per-bar series: call
    /// it after updates, when [`Runtime::drawings_revision`] changed.
    pub fn drawings(&self) -> Drawings {
        self.preview_objects
            .as_ref()
            .unwrap_or(&self.objects)
            .snapshot()
    }

    /// A counter that changes whenever [`Runtime::drawings`] may return
    /// something different (an update created, changed or deleted an object,
    /// or rolled back the objects of a realtime tick).
    pub fn drawings_revision(&self) -> u64 {
        self.drawings_rev
    }

    /// Replaces the strategy settings from `strategy()` (the strategy
    /// tester's "Properties"). Only possible before the first bar; returns
    /// `false` for indicators or once bars were processed.
    pub fn set_strategy_props(&mut self, props: StrategyProps) -> bool {
        if self.strategy.is_none() || self.bar_count > 0 || self.pending.is_some() {
            return false;
        }
        self.strategy = Some(Broker::new(props, &self.host));
        true
    }

    /// Sets what the script sees of the chart and the dataset
    /// (`last_bar_index`, `last_bar_time`, `timenow`, `chart.*`). May be
    /// called at any time, e.g. before stepping a new realtime bar; it applies
    /// from the next update.
    pub fn set_chart_context(&mut self, chart: ChartContext) {
        self.chart = chart;
    }

    /// The chart context set with [`Runtime::set_chart_context`].
    pub fn chart_context(&self) -> &ChartContext {
        &self.chart
    }

    /// Effective strategy settings (`None` for indicators).
    pub fn strategy_props(&self) -> Option<&StrategyProps> {
        self.strategy.as_ref().map(Broker::props)
    }

    /// The strategy tester report over the confirmed bars processed so far
    /// (`None` for indicators).
    pub fn strategy_report(&self) -> Option<StrategyReport> {
        self.strategy.as_ref().map(Broker::report)
    }

    /// Script metadata.
    pub fn info(&self) -> &ScriptInfo {
        &self.prog.info
    }

    /// Output descriptions with every argument resolved: like
    /// [`ScriptInfo::plots`], plus the arguments that are fixed for the run
    /// but not known at compile time (`linewidth = input.int(2)`,
    /// `style = styleInput`, …). Those are filled in by the first bar; before
    /// it (or for an output never reached) only the compile-time props are
    /// present.
    pub fn plots(&self) -> Vec<PlotInfo> {
        let mut plots = self.prog.info.plots.clone();
        for (id, prop) in self.run_props.iter().flatten() {
            if let Some(p) = plots.get_mut(*id as usize) {
                p.props.retain(|q| q.name != prop.name);
                p.props.push(prop.clone());
            }
        }
        plots
    }

    /// Effective input values (host values or defaults), indexed by
    /// [`crate::InputInfo::id`]. Source inputs are source names (`"close"`).
    pub fn input_values(&self) -> Vec<Lit> {
        self.inputs.iter().map(Value::to_lit).collect()
    }

    /// Sets the clock used for [`Limits::time_budget_ms`]. Without a clock
    /// only the deterministic step budget applies (no system time is read,
    /// so this works on `wasm32-unknown-unknown`).
    pub fn set_clock(&mut self, clock: Clock) {
        self.clock = Some(clock);
    }

    /// Number of confirmed bars processed so far.
    pub fn bar_count(&self) -> i64 {
        self.bar_count
    }

    /// Marks the end of the historical bars: every bar from the next one on
    /// is a realtime bar (`barstate.isrealtime`), even if it only ever gets
    /// a confirmed update. Not needed when the live feed sends unconfirmed
    /// updates: the first one marks the start of realtime by itself. Has no
    /// effect once realtime has started.
    pub fn mark_realtime(&mut self) {
        if self.realtime_from.is_none() {
            self.realtime_from = Some(self.bar_count);
        }
    }

    /// `bar_index` of the first realtime bar, once realtime has started (see
    /// [`Runtime::mark_realtime`]).
    pub fn realtime_from(&self) -> Option<i64> {
        self.realtime_from
    }

    /// Feeds one bar update. `confirmed = false` means the bar is still
    /// forming: its result is provisional and the next update of the same
    /// bar (same `time`) recalculates it from the last confirmed state. A
    /// newer bar arriving while the previous one is unconfirmed confirms the
    /// previous one first with its last values; the output of that implicit
    /// confirmation is discarded, alerts included, so a host that needs
    /// `alert.freq_once_per_bar_close` events (or the closing values of
    /// `alertcondition()`) confirms every bar explicitly.
    pub fn update(&mut self, bar: &Bar, confirmed: bool) -> Result<ScriptOutput, RuntimeError> {
        let is_new = self.pending.is_none_or(|p| p.time != bar.time);
        if let Some(prev) = self.pending.take() {
            if bar.time > prev.time {
                // The closing update of the previous bar: it was the last bar
                // when it closed, whatever the chart context says by now.
                self.run(&prev, true, false, true)
                    .map_err(|e| self.map_err(e))?;
            } else if bar.time < prev.time {
                self.pending = Some(prev);
                return Err(self.order_error());
            }
        }
        if self.bars.back().is_some_and(|b| bar.time <= b.time) {
            return Err(self.order_error());
        }
        if !confirmed && self.realtime_from.is_none() {
            self.realtime_from = Some(self.bar_count);
        }
        let mut out = if !confirmed && self.skips_ticks() {
            self.idle_output(bar)
        } else {
            self.run(bar, confirmed, is_new, false)
                .map_err(|e| self.map_err(e))?
        };
        if !confirmed {
            self.pending = Some(*bar);
        }
        if self.prog.maps_spans() {
            for a in &mut out.alerts {
                a.span = self.prog.orig(a.span);
            }
            for l in &mut out.logs {
                l.span = self.prog.orig(l.span);
            }
        }
        Ok(out)
    }

    /// Points a runtime error at the original source of an upgraded script.
    fn map_err(&self, mut e: RuntimeError) -> RuntimeError {
        e.span = self.prog.orig(e.span);
        e
    }

    /// Placeholder values for [`crate::format_alert_message`] on `bar` (the bar
    /// of `out`): symbol and timeframe from the host context, `timenow_ms`
    /// from the caller, and one plot value per output that has values
    /// (`plot`, `plotshape`, `plotchar`, `plotarrow`; `plotcandle` and
    /// `plotbar` give their close), numbered in source order for
    /// `{{plot_N}}`. `hline`, `fill`, `bgcolor` and `barcolor` are skipped.
    pub fn alert_placeholders(
        &self,
        bar: &Bar,
        out: &ScriptOutput,
        timenow_ms: i64,
    ) -> AlertPlaceholders {
        let plots = self
            .prog
            .info
            .plots
            .iter()
            .filter(|p| {
                !matches!(
                    p.kind,
                    OutputKind::Hline
                        | OutputKind::Fill
                        | OutputKind::Bgcolor
                        | OutputKind::Barcolor
                )
            })
            .map(|p| AlertPlotValue {
                title: p.title().to_owned(),
                value: out
                    .plots
                    .get(p.id as usize)
                    .and_then(|pt| pt.values.last().copied())
                    .unwrap_or(f64::NAN),
            })
            .collect();
        AlertPlaceholders {
            ticker: self.host.syminfo.ticker.clone(),
            exchange: self.host.syminfo.prefix.clone(),
            interval: self.host.timeframe.clone(),
            bar: *bar,
            timenow: timenow_ms,
            plots,
        }
    }

    /// Runs all bars as confirmed history and returns one output per bar.
    /// Unless the chart context says otherwise, `last_bar_index` and
    /// `last_bar_time` are the last of `bars`.
    pub fn run_history(&mut self, bars: &[Bar]) -> Result<Vec<ScriptOutput>, RuntimeError> {
        if let Some(last) = bars.last() {
            if self.chart.last_bar_index.is_none() {
                self.chart.last_bar_index = Some(self.bar_count + bars.len() as i64 - 1);
            }
            if self.chart.last_bar_time.is_none() {
                self.chart.last_bar_time = Some(last.time);
            }
        }
        bars.iter().map(|b| self.update(b, true)).collect()
    }

    /// A strategy without `calc_on_every_tick` does not run on unconfirmed
    /// updates: it waits for the bar to close.
    fn skips_ticks(&self) -> bool {
        self.strategy
            .as_ref()
            .is_some_and(|b| !b.props().calc_on_every_tick)
    }

    /// The output of an update the script did not run on (see
    /// [`Runtime::skips_ticks`]): no values, no events. Objects of an earlier
    /// tick are dropped.
    fn idle_output(&mut self, bar: &Bar) -> ScriptOutput {
        if self.preview_objects.take().is_some() {
            self.drawings_rev += 1;
        }
        ScriptOutput {
            bar_index: self.bar_count,
            time: bar.time,
            confirmed: false,
            plots: self
                .prog
                .info
                .plots
                .iter()
                .map(|p| {
                    let (n, c) = point_shape(p);
                    PlotPoint {
                        values: vec![f64::NAN; n],
                        colors: vec![None; c],
                    }
                })
                .collect(),
            alert_conditions: vec![false; self.prog.info.alert_conditions.len()],
            alerts: Vec::new(),
            logs: Vec::new(),
        }
    }

    fn order_error(&self) -> RuntimeError {
        RuntimeError {
            message: "bars must be fed in increasing time order".to_owned(),
            span: Span::default(),
            bar_index: self.bar_count,
        }
    }

    fn run(
        &mut self,
        bar: &Bar,
        confirmed: bool,
        is_new: bool,
        closing_last: bool,
    ) -> Result<ScriptOutput, RuntimeError> {
        self.epoch += 1;
        let realtime = !confirmed || self.realtime_from.is_some_and(|r| self.bar_count >= r);
        let Runtime {
            prog,
            host,
            chart,
            limits,
            clock,
            inputs,
            main,
            bars,
            bar_count,
            epoch,
            run_props,
            strategy,
            fired_time,
            fired,
            heap,
            objects,
            preview_objects,
            drawings_rev,
            req,
            ..
        } = self;
        req.sel_now.clear();
        // Like the broker: an unconfirmed update works on a copy of the heap.
        let mut preview_heap: Option<Heap> = None;
        let vm_heap: &mut Heap = if confirmed {
            &mut *heap
        } else {
            preview_heap.insert(heap.clone())
        };
        let had_preview = preview_objects.is_some();
        let mut preview_store = (!confirmed).then(|| objects.clone());
        let store = match preview_store.as_mut() {
            Some(p) => p,
            None => &mut *objects,
        };
        store.changed = false;
        if *fired_time != Some(bar.time) {
            fired.clear();
            *fired_time = Some(bar.time);
        }
        let mut preview;
        let mut broker = match strategy.as_mut() {
            // `calc_on_every_tick`: orders placed and filled on ticks are
            // final, so ticks work on the committed broker.
            Some(b) if confirmed || b.props().calc_on_every_tick => Some(b),
            Some(b) => {
                preview = b.clone();
                Some(&mut preview)
            }
            None => None,
        };
        let strat_err = |message: String| RuntimeError {
            message,
            span: Span::default(),
            bar_index: *bar_count,
        };
        if let Some(b) = broker.as_deref_mut() {
            b.begin_bar(bar, *bar_count).map_err(strat_err)?;
        }
        let points = prog
            .info
            .plots
            .iter()
            .map(|p| {
                let (n, c) = point_shape(p);
                PlotPoint {
                    values: vec![f64::NAN; n],
                    colors: vec![None; c],
                }
            })
            .collect();
        let mut clock = clock.as_mut();
        let start = clock.as_mut().map(|c| c());
        let mut vm = Vm {
            prog,
            host,
            chart,
            limits,
            inputs,
            bars,
            bar: *bar,
            bar_index: *bar_count,
            confirmed,
            is_new,
            realtime,
            closing_last,
            logs: Vec::new(),
            epoch: *epoch,
            steps: 0,
            next_check: 1024,
            clock,
            start,
            points,
            props: run_props.is_none().then(Vec::new),
            strat: broker,
            fired,
            fired_now: Vec::new(),
            call_path: Vec::new(),
            alerts: Vec::new(),
            conds: vec![false; prog.info.alert_conditions.len()],
            heap: vm_heap,
            store,
            req,
        };
        main.epoch = *epoch;
        let res = vm.block(main, None, &prog.main.body);
        let points = std::mem::take(&mut vm.points);
        let props = vm.props.take();
        let broker = vm.strat.take();
        let alerts = std::mem::take(&mut vm.alerts);
        let fired_now = std::mem::take(&mut vm.fired_now);
        let conds = std::mem::take(&mut vm.conds);
        let logs = std::mem::take(&mut vm.logs);
        let objects_changed = vm.store.changed;
        drop(vm);
        match res {
            Ok(_) => {}
            Err(Ctl::Err(message, span)) => {
                return Err(RuntimeError {
                    message,
                    span,
                    bar_index: *bar_count,
                });
            }
            Err(Ctl::Break | Ctl::Continue) => {}
        }
        if let Some(b) = broker
            && confirmed
        {
            b.end_bar().map_err(strat_err)?;
        }
        req.finish_update(confirmed);
        if props.is_some() {
            *run_props = props;
        }
        fired.extend(fired_now);
        if objects_changed || had_preview || preview_store.is_some() {
            *drawings_rev += 1;
        }
        *preview_objects = preview_store;
        commit(
            main,
            &prog.main,
            &prog.fns,
            *epoch,
            confirmed,
            limits.max_bars_back,
        );
        if confirmed {
            if heap.wants_collect() {
                let mut roots = Vec::new();
                walk_slots(main, &prog.main, &prog.fns, &mut |slot, _| {
                    slot_values(slot, &mut roots);
                });
                heap.collect(roots.iter());
            }
        } else if let Some(preview) = &preview_heap {
            keep_varip(heap, preview, objects, preview_objects.as_ref(), main, prog);
        }
        let out = ScriptOutput {
            bar_index: *bar_count,
            time: bar.time,
            confirmed,
            plots: points,
            alert_conditions: conds,
            alerts,
            logs,
        };
        if confirmed {
            bars.push_back(*bar);
            while bars.len() > limits.max_bars_back.max(1) {
                bars.pop_front();
            }
            *bar_count += 1;
        }
        Ok(out)
    }
}

fn point_shape(info: &PlotInfo) -> (usize, usize) {
    match info.kind {
        OutputKind::Fill if info.is_gradient() => (2, 2),
        OutputKind::Plot => (1, 1),
        OutputKind::Shape | OutputKind::Char | OutputKind::Arrow => (1, 2),
        OutputKind::Candle => (4, 3),
        OutputKind::Bar => (4, 1),
        OutputKind::Hline => (1, 1),
        OutputKind::Fill | OutputKind::Bgcolor | OutputKind::Barcolor => (0, 1),
    }
}

fn coerce_input(kind: InputKind, l: &Lit) -> Option<Value> {
    Some(match (kind, l) {
        (InputKind::Int | InputKind::Time, Lit::Int(i)) => Value::Int(*i),
        (InputKind::Int | InputKind::Time, Lit::Float(f)) if f.is_finite() => Value::Int(*f as i64),
        (InputKind::Float | InputKind::Price, Lit::Int(i)) => Value::Float(*i as f64),
        (InputKind::Float | InputKind::Price, Lit::Float(f)) => Value::float(*f),
        (InputKind::Bool, Lit::Bool(b)) => Value::Bool(*b),
        (
            InputKind::Str
            | InputKind::Timeframe
            | InputKind::Session
            | InputKind::Symbol
            | InputKind::TextArea,
            Lit::Str(s),
        ) => Value::str(s),
        (InputKind::Color, Lit::Color(c)) => Value::Color(*c),
        (InputKind::Source, Lit::Str(s)) if BarVar::from_source_name(s).is_some() => Value::str(s),
        _ => return None,
    })
}

fn commit(fr: &mut Frame, f: &FnIr, fns: &[FnIr], epoch: u64, confirmed: bool, cap: usize) {
    if fr.epoch != epoch {
        return;
    }
    for (slot, info) in fr.slots.iter_mut().zip(&f.slots) {
        if slot.epoch != epoch {
            continue;
        }
        match info.mode {
            Mode::Var if confirmed => slot.committed = Some(slot.cur.clone()),
            Mode::Varip => slot.committed = Some(slot.cur.clone()),
            _ => {}
        }
        if confirmed && let Some(h) = slot.hist.as_mut() {
            h.push_back(slot.cur.clone());
            while h.len() > cap.max(1) {
                h.pop_front();
            }
        }
    }
    for (site, kind) in fr.sites.iter_mut().zip(&f.sites) {
        if let (Site::Frame(child), SiteKind::User(id)) = (site, kind)
            && let Some(cf) = fns.get(*id as usize)
        {
            commit(child, cf, fns, epoch, confirmed, cap);
        }
    }
}

/// Calls `f` for every slot of a frame and of its child frames.
fn walk_slots(fr: &Frame, f: &FnIr, fns: &[FnIr], cb: &mut dyn FnMut(&Slot, &SlotInfo)) {
    for (slot, info) in fr.slots.iter().zip(&f.slots) {
        cb(slot, info);
    }
    for (site, kind) in fr.sites.iter().zip(&f.sites) {
        if let (Site::Frame(child), SiteKind::User(id)) = (site, kind)
            && let Some(cf) = fns.get(*id as usize)
        {
            walk_slots(child, cf, fns, cb);
        }
    }
}

/// Every value a slot holds (current, committed and history): GC roots.
fn slot_values(slot: &Slot, out: &mut Vec<Value>) {
    let refs = |v: &Value| matches!(v, Value::Ref(_));
    out.extend(std::iter::once(&slot.cur).filter(|v| refs(v)).cloned());
    out.extend(slot.committed.iter().filter(|v| refs(v)).cloned());
    if let Some(h) = &slot.hist {
        out.extend(h.iter().filter(|v| refs(v)).cloned());
    }
}

/// After an unconfirmed update: keeps what `varip` keeps. Objects reachable
/// from `varip` variables, and the `varip` fields of objects that existed
/// before the update (with what they reference), are copied from the
/// preview heap into the committed one; everything else rolls back.
///
/// Drawing objects held by `varip` variables (directly, in `varip`
/// collections or in `varip` fields) are kept the same way: they are copied
/// from the tick's preview store into the committed `store`.
fn keep_varip(
    committed: &mut Heap,
    preview: &Heap,
    store: &mut Store,
    preview_store: Option<&Store>,
    main: &Frame,
    prog: &Program,
) {
    let mut roots = Vec::new();
    let mut handles = Vec::new();
    walk_slots(main, &prog.main, &prog.fns, &mut |slot, info| {
        if info.mode == Mode::Varip {
            match &slot.cur {
                Value::Ref(_) => roots.push(slot.cur.clone()),
                Value::Obj(h) => handles.push(*h),
                _ => {}
            }
        }
    });
    if prog.udts.iter().any(|u| u.varip.contains(&true)) {
        for (id, obj) in preview.objects() {
            let Obj::Udt(Udt { ty, fields }) = obj else {
                continue;
            };
            let Some(info) = prog.udts.get(*ty as usize) else {
                continue;
            };
            if !info.varip.contains(&true) {
                continue;
            }
            let Some(target) = committed.udt_mut(&Value::Ref(id)) else {
                continue;
            };
            if target.ty != *ty {
                continue;
            }
            for (i, keep) in info.varip.iter().enumerate() {
                if *keep && let (Some(dst), Some(src)) = (target.fields.get_mut(i), fields.get(i)) {
                    *dst = src.clone();
                    match src {
                        Value::Ref(_) => roots.push(src.clone()),
                        Value::Obj(h) => handles.push(*h),
                        _ => {}
                    }
                }
            }
        }
    }
    if !roots.is_empty() {
        committed.adopt_from(preview, roots.iter());
        if let Some(ps) = preview_store {
            let marks = preview.reachable(roots.iter());
            for (id, obj) in preview.objects() {
                if marks.get(id as usize).copied().unwrap_or(false) {
                    obj_handles(obj, &mut handles);
                }
            }
            for h in handles.drain(..) {
                store.adopt(ps, h);
            }
        }
    }
    if let Some(ps) = preview_store {
        for h in handles {
            store.adopt(ps, h);
        }
    }
}

/// Drawing handles held directly by a heap object.
fn obj_handles(obj: &Obj, out: &mut Vec<crate::drawing::Handle>) {
    let mut take = |v: &Value| {
        if let Value::Obj(h) = v {
            out.push(*h);
        }
    };
    match obj {
        Obj::Array(d) => d.iter().for_each(&mut take),
        Obj::Matrix(m) => m.data.iter().for_each(&mut take),
        Obj::Map(m) => m.iter().for_each(|(k, v)| {
            take(k);
            take(v);
        }),
        Obj::Udt(u) => u.fields.iter().for_each(&mut take),
        _ => {}
    }
}

fn set(slot: &mut Slot, v: Value, epoch: u64) {
    slot.cur = v;
    slot.epoch = epoch;
}

struct Vm<'p> {
    prog: &'p Program,
    host: &'p HostContext,
    chart: &'p ChartContext,
    limits: &'p Limits,
    inputs: &'p [Value],
    bars: &'p VecDeque<Bar>,
    bar: Bar,
    bar_index: i64,
    confirmed: bool,
    /// First update of this bar (`barstate.isnew`).
    is_new: bool,
    /// A realtime update (`barstate.isrealtime`).
    realtime: bool,
    /// The implicit closing update of a bar that was the last one when it
    /// closed (`barstate.islast`).
    closing_last: bool,
    /// `log.*()` messages of this update.
    logs: Vec<LogEvent>,
    epoch: u64,
    steps: u64,
    next_check: u64,
    clock: Option<&'p mut Clock>,
    start: Option<f64>,
    points: Vec<PlotPoint>,
    /// Collects run-time output arguments (first bar only).
    props: Option<Vec<(u32, Prop)>>,
    /// Strategy state (strategies only).
    strat: Option<&'p mut Broker>,
    /// `freq_once_per_bar` alerts that fired on earlier updates of this bar.
    fired: &'p [Vec<u32>],
    /// `freq_once_per_bar` alerts that fired on this update.
    fired_now: Vec<Vec<u32>>,
    /// Site indices of the user-function calls being evaluated, from the
    /// script body down. With an `alert()` span appended it identifies one
    /// call instance: a helper function calling `alert()` counts as a
    /// separate alert at each of its call sites.
    call_path: Vec<u32>,
    /// `alert()` events of this update.
    alerts: Vec<AlertEvent>,
    /// `alertcondition()` values of this update.
    conds: Vec<bool>,
    /// Reference-type objects (a preview copy on unconfirmed updates).
    heap: &'p mut Heap,
    /// Drawing objects (a clone on unconfirmed updates).
    store: &'p mut Store,
    /// `request.*` state.
    req: &'p mut Requests,
}

fn bar_value(v: BarVar, b: &Bar, index: i64, confirmed: bool) -> Value {
    let f = Value::float;
    match v {
        BarVar::Open => f(b.open),
        BarVar::High => f(b.high),
        BarVar::Low => f(b.low),
        BarVar::Close => f(b.close),
        BarVar::Volume => f(b.volume),
        BarVar::Hl2 => f((b.high + b.low) / 2.0),
        BarVar::Hlc3 => f((b.high + b.low + b.close) / 3.0),
        BarVar::Ohlc4 => f((b.open + b.high + b.low + b.close) / 4.0),
        BarVar::Hlcc4 => f((b.high + b.low + 2.0 * b.close) / 4.0),
        BarVar::Time => Value::Int(b.time),
        BarVar::BarIndex => Value::Int(index),
        BarVar::IsFirst => Value::Bool(index == 0),
        BarVar::IsConfirmed => Value::Bool(confirmed),
    }
}

fn read_hist(slot: &Slot, n: i64, cap: usize, span: Span) -> Res<Value> {
    if n == 0 {
        return Ok(slot.cur.clone());
    }
    if n < 0 {
        return fail(
            format!("Invalid history reference [{n}]: the offset cannot be negative"),
            span,
        );
    }
    if n as u64 > cap as u64 {
        return fail(
            format!("History reference [{n}] exceeds max_bars_back ({cap})"),
            span,
        );
    }
    let Some(h) = &slot.hist else {
        return Ok(Value::Na);
    };
    let n = n as usize;
    Ok(if n <= h.len() {
        h[h.len() - n].clone()
    } else {
        Value::Na
    })
}

fn timeframe_flags(period: &str) -> (i64, char) {
    let digits: String = period.chars().take_while(char::is_ascii_digit).collect();
    let mult = digits.parse::<i64>().unwrap_or(1);
    let unit = period
        .chars()
        .last()
        .filter(|c| !c.is_ascii_digit())
        .unwrap_or('m');
    (mult, unit)
}

impl<'p> Vm<'p> {
    fn tick(&mut self, span: Span) -> Res<()> {
        self.steps += 1;
        if self.steps > self.limits.max_steps_per_bar {
            return fail(
                format!(
                    "The script exceeded the per-bar step budget ({} steps)",
                    self.limits.max_steps_per_bar
                ),
                span,
            );
        }
        if self.steps >= self.next_check {
            self.next_check = self.steps + 1024;
            if let (Some(clock), Some(start), Some(budget)) =
                (self.clock.as_mut(), self.start, self.limits.time_budget_ms)
                && clock() - start > budget
            {
                return fail(
                    format!("The script exceeded the time budget of {budget} ms on one bar"),
                    span,
                );
            }
        }
        Ok(())
    }

    fn block(&mut self, fr: &mut Frame, g: Option<&[Slot]>, b: &'p Block) -> Res<Value> {
        for s in &b.stmts {
            self.stmt(fr, g, s)?;
        }
        match &b.tail {
            Some(t) => self.eval(fr, g, t),
            None => Ok(Value::Void),
        }
    }

    fn stmt(&mut self, fr: &mut Frame, g: Option<&[Slot]>, s: &'p Stmt) -> Res<()> {
        self.tick(Span::default())?;
        let epoch = self.epoch;
        match s {
            Stmt::Decl { slot, mode, init } => {
                let i = *slot as usize;
                match mode {
                    Mode::Normal => {
                        let v = self.eval(fr, g, init)?;
                        set(&mut fr.slots[i], v, epoch);
                    }
                    Mode::Var | Mode::Varip => {
                        if fr.slots[i].epoch == epoch {
                            return Ok(());
                        }
                        let v = match fr.slots[i].committed.clone() {
                            Some(c) => c,
                            None => self.eval(fr, g, init)?,
                        };
                        set(&mut fr.slots[i], v, epoch);
                    }
                }
            }
            Stmt::Tuple { slots, init, span } => {
                let v = self.eval(fr, g, init)?;
                let items: Vec<Value> = match v {
                    Value::Tuple(items) => items.to_vec(),
                    Value::Na => vec![Value::Na; slots.len()],
                    _ => return fail("A tuple was expected", *span),
                };
                for (slot, v) in slots.iter().zip(items) {
                    if let Some(s) = slot {
                        set(&mut fr.slots[*s as usize], v, epoch);
                    }
                }
            }
            Stmt::Assign {
                slot,
                op,
                value,
                span,
            } => {
                let v = self.eval(fr, g, value)?;
                let i = *slot as usize;
                let v = match op {
                    Some(op) => {
                        stdlib::binary(*op, &fr.slots[i].cur, &v).or_else(|m| fail(m, *span))?
                    }
                    None => v,
                };
                set(&mut fr.slots[i], v, epoch);
            }
            Stmt::Expr(e) => {
                self.eval(fr, g, e)?;
            }
            Stmt::SetField {
                obj,
                field,
                op,
                value,
                span,
            } => {
                let o = self.eval(fr, g, obj)?;
                let v = self.eval(fr, g, value)?;
                let Some(u) = self.heap.udt_mut(&o) else {
                    return fail("Cannot assign to a field of an na object", *span);
                };
                let Some(dst) = u.fields.get_mut(*field as usize) else {
                    return Ok(());
                };
                *dst = match op {
                    Some(op) => stdlib::binary(*op, dst, &v).or_else(|m| fail(m, *span))?,
                    None => v,
                };
            }
            Stmt::SetPoint {
                place,
                field,
                op,
                value,
                span,
            } => {
                let owner = match place {
                    PointPlace::Slot(_) => Value::Na,
                    PointPlace::Field(obj, _) => self.eval(fr, g, obj)?,
                };
                let v = self.eval(fr, g, value)?;
                let old = match place {
                    PointPlace::Slot(s) => fr.slots[*s as usize].cur.clone(),
                    PointPlace::Field(_, i) => self
                        .heap
                        .udt_fields(&owner)
                        .and_then(|f| f.get(*i as usize))
                        .cloned()
                        .unwrap_or(Value::Na),
                };
                let v = match op {
                    Some(op) => {
                        let cur = crate::drawing::read_point_field(&old, *field);
                        stdlib::binary(*op, &cur, &v).or_else(|m| fail(m, *span))?
                    }
                    None => v,
                };
                let Some(new) = crate::drawing::with_point_field(&old, *field, &v) else {
                    return fail("Cannot assign to a field of an na object", *span);
                };
                match place {
                    PointPlace::Slot(s) => set(&mut fr.slots[*s as usize], new, epoch),
                    PointPlace::Field(_, i) => {
                        if let Some(dst) = self
                            .heap
                            .udt_mut(&owner)
                            .and_then(|u| u.fields.get_mut(*i as usize))
                        {
                            *dst = new;
                        }
                    }
                }
            }
            Stmt::Break => return Err(Ctl::Break),
            Stmt::Continue => return Err(Ctl::Continue),
        }
        Ok(())
    }

    /// The offset of `x[offset]`; `None` when it is `na`, which reads `na`.
    fn offset(&mut self, fr: &mut Frame, g: Option<&[Slot]>, e: &'p Expr) -> Res<Option<i64>> {
        Ok(match self.eval(fr, g, e)? {
            Value::Int(n) => Some(n),
            Value::Float(f) if f.is_finite() => Some(f as i64),
            _ => None,
        })
    }

    fn args(&mut self, fr: &mut Frame, g: Option<&[Slot]>, args: &'p [Expr]) -> Res<Vec<Value>> {
        args.iter().map(|a| self.eval(fr, g, a)).collect()
    }

    fn eval(&mut self, fr: &mut Frame, g: Option<&[Slot]>, e: &'p Expr) -> Res<Value> {
        self.tick(Span::default())?;
        let epoch = self.epoch;
        let cap = self.limits.max_bars_back;
        match e {
            Expr::Lit(v) => Ok(v.clone()),
            Expr::Local(s) => Ok(fr.slots[*s as usize].cur.clone()),
            Expr::Global(s) => Ok(g.map_or(Value::Na, |g| g[*s as usize].cur.clone())),
            Expr::Hist {
                global,
                slot,
                offset,
                span,
            } => {
                let Some(n) = self.offset(fr, g, offset)? else {
                    return Ok(Value::Na);
                };
                let s = if *global {
                    match g {
                        Some(g) => &g[*slot as usize],
                        None => return Ok(Value::Na),
                    }
                } else {
                    &fr.slots[*slot as usize]
                };
                read_hist(s, n, cap, *span)
            }
            Expr::HistOf {
                slot,
                inner,
                offset,
                span,
            } => {
                let v = self.eval(fr, g, inner)?;
                set(&mut fr.slots[*slot as usize], v, epoch);
                let Some(n) = self.offset(fr, g, offset)? else {
                    return Ok(Value::Na);
                };
                read_hist(&fr.slots[*slot as usize], n, cap, *span)
            }
            Expr::Bar(v) => Ok(bar_value(*v, &self.bar, self.bar_index, self.confirmed)),
            Expr::BarHist { var, offset, span } => {
                let Some(n) = self.offset(fr, g, offset)? else {
                    return Ok(Value::Na);
                };
                if n == 0 {
                    return Ok(bar_value(*var, &self.bar, self.bar_index, self.confirmed));
                }
                if n < 0 || n as u64 > cap as u64 {
                    return fail(format!("Invalid history reference [{n}]"), *span);
                }
                let len = self.bars.len();
                let n = n as usize;
                Ok(if n <= len {
                    bar_value(*var, &self.bars[len - n], self.bar_index - n as i64, true)
                } else {
                    Value::Na
                })
            }
            Expr::Host(h) => Ok(self.host_value(*h)),
            Expr::ToInt(x) => {
                let x = self.eval(fr, g, x)?.f64();
                Ok(if x.is_finite() {
                    Value::Int(x as i64)
                } else {
                    Value::Na
                })
            }
            Expr::ToFloat(x) => Ok(Value::float(self.eval(fr, g, x)?.f64())),
            Expr::Neg(x) => Ok(stdlib::neg(&self.eval(fr, g, x)?)),
            Expr::Not(x) => Ok(Value::Bool(!self.eval(fr, g, x)?.truthy())),
            Expr::Binary { op, lhs, rhs, span } => {
                let a = self.eval(fr, g, lhs)?;
                match op {
                    BinaryOp::And if !a.truthy() => return Ok(Value::Bool(false)),
                    BinaryOp::Or if a.truthy() => return Ok(Value::Bool(true)),
                    _ => {}
                }
                let b = self.eval(fr, g, rhs)?;
                stdlib::binary(*op, &a, &b).or_else(|m| fail(m, *span))
            }
            Expr::Ternary(c, a, b) => {
                if self.eval(fr, g, c)?.truthy() {
                    self.eval(fr, g, a)
                } else {
                    self.eval(fr, g, b)
                }
            }
            Expr::Call {
                f,
                name,
                args,
                span,
            } => {
                let vals = self.args(fr, g, args)?;
                f(&vals).or_else(|m| fail(format!("{name}: {m}"), *span))
            }
            Expr::Draw {
                f,
                name,
                args,
                span,
            } => {
                let vals = self.args(fr, g, args)?;
                let mut env = DrawEnv {
                    bar_index: self.bar_index,
                    time: self.bar.time,
                    heap: &mut *self.heap,
                };
                f(self.store, &mut env, &vals).or_else(|m| fail(format!("{name}: {m}"), *span))
            }
            Expr::Spec { kind, args, span } => {
                let vals = self.args(fr, g, args)?;
                match kind {
                    Spec::RoundToMintick => Ok(stdlib::round_to(
                        vals.first().map_or(f64::NAN, Value::f64),
                        self.host.syminfo.mintick,
                    )),
                    Spec::Ext(x) => {
                        let mut cx = crate::hostfns::SpecCtx {
                            host: self.host,
                            chart: self.chart,
                            bar: &self.bar,
                            prev: self.bars.back(),
                            bar_index: self.bar_index,
                            confirmed: self.confirmed,
                            is_new: self.is_new,
                            realtime: self.realtime,
                            closing_last: self.closing_last,
                            logs: &mut self.logs,
                            span: *span,
                        };
                        crate::hostfns::eval(*x, &vals, &mut cx).or_else(|m| fail(m, *span))
                    }
                }
            }
            Expr::State {
                kind,
                name,
                site,
                rolling,
                args,
                span,
            } => {
                let vals = self.args(fr, g, args)?;
                let site = &mut fr.sites[*site as usize];
                if *rolling {
                    if matches!(site, Site::Empty) {
                        *site = Site::Rolling(Box::default());
                    }
                    let Site::Rolling(st) = site else {
                        return Ok(Value::Na);
                    };
                    let cap = self.limits.max_bars_back;
                    return st
                        .step(*kind, &vals, self.confirmed, cap)
                        .or_else(|m| fail(format!("{name}: {m}"), *span));
                }
                if matches!(site, Site::Empty) {
                    let st = BState::new(*kind, &vals)
                        .or_else(|m| fail(format!("{name}: {m}"), *span))?;
                    *site = Site::State(Box::new(st));
                }
                if *kind == StateKind::Ext(ExtKind::PivotLevels) {
                    crate::state_ext::check_pivot_args(&vals)
                        .or_else(|m| fail(format!("{name}: {m}"), *span))?;
                }
                match site {
                    Site::State(st) => {
                        let v = st.step(*kind, &vals, self.confirmed);
                        match (kind, v) {
                            (StateKind::Ext(ExtKind::PivotLevels), Value::Tuple(levels)) => self
                                .heap
                                .new_array(levels.iter().cloned().collect())
                                .or_else(|m| fail(m, *span)),
                            (_, v) => Ok(v),
                        }
                    }
                    _ => Ok(Value::Na),
                }
            }
            Expr::User { func, site, args } => {
                let vals = self.args(fr, g, args)?;
                let call_site = *site;
                let prog = self.prog;
                let Some(f) = prog.fns.get(*func as usize) else {
                    return Ok(Value::Na);
                };
                let Frame { slots, sites, .. } = fr;
                let globals: &[Slot] = match g {
                    Some(g) => g,
                    None => slots,
                };
                let site = &mut sites[*site as usize];
                if matches!(site, Site::Empty) {
                    *site = Site::Frame(Box::new(Frame::new(f)));
                }
                let Site::Frame(child) = site else {
                    return Ok(Value::Na);
                };
                child.epoch = epoch;
                for (p, v) in f.params.iter().zip(vals) {
                    set(&mut child.slots[*p as usize], v, epoch);
                }
                self.call_path.push(call_site);
                let res = self.block(child, Some(globals), &f.body);
                self.call_path.pop();
                res
            }
            Expr::Tuple(items) => Ok(Value::Tuple(self.args(fr, g, items)?.into())),
            Expr::If {
                branches,
                else_body,
            } => {
                for (c, b) in branches {
                    if self.eval(fr, g, c)?.truthy() {
                        return self.block(fr, g, b);
                    }
                }
                match else_body {
                    Some(b) => self.block(fr, g, b),
                    None => Ok(Value::Na),
                }
            }
            Expr::Switch { subject, arms } => {
                let subj = match subject {
                    Some(s) => Some(self.eval(fr, g, s)?),
                    None => None,
                };
                for (pat, body) in arms {
                    let hit = match (pat, &subj) {
                        (None, _) => true,
                        (Some(p), Some(s)) => {
                            let pv = self.eval(fr, g, p)?;
                            stdlib::binary(BinaryOp::Eq, s, &pv).is_ok_and(|v| v.truthy())
                        }
                        (Some(p), None) => self.eval(fr, g, p)?.truthy(),
                    };
                    if hit {
                        return self.block(fr, g, body);
                    }
                }
                Ok(Value::Na)
            }
            Expr::For {
                var,
                from,
                to,
                step,
                body,
                span,
            } => {
                let start = self.eval(fr, g, from)?;
                let is_int = matches!(start, Value::Int(_));
                let from_v = start.f64();
                let first_to = self.eval(fr, g, to)?.f64();
                if from_v.is_nan() || first_to.is_nan() {
                    return Ok(Value::Na);
                }
                let mag = match step {
                    Some(s) => self.eval(fr, g, s)?.f64().abs(),
                    None => 1.0,
                };
                if mag.is_nan() || mag == 0.0 {
                    return fail("The loop step must be a non-zero number", *span);
                }
                let dir = if first_to >= from_v { 1.0 } else { -1.0 };
                let mut i = from_v;
                let mut last = Value::Na;
                let mut iters = 0u64;
                loop {
                    let to_v = self.eval(fr, g, to)?.f64();
                    if to_v.is_nan() || (dir > 0.0 && i > to_v) || (dir < 0.0 && i < to_v) {
                        break;
                    }
                    iters += 1;
                    self.tick(*span)?;
                    if iters > self.limits.max_loop_iterations {
                        return fail(
                            format!(
                                "The loop exceeded the limit of {} iterations",
                                self.limits.max_loop_iterations
                            ),
                            *span,
                        );
                    }
                    let iv = if is_int {
                        Value::Int(i as i64)
                    } else {
                        Value::Float(i)
                    };
                    set(&mut fr.slots[*var as usize], iv, epoch);
                    match self.block(fr, g, body) {
                        Ok(v) => last = v,
                        Err(Ctl::Break) => break,
                        Err(Ctl::Continue) => {}
                        Err(e) => return Err(e),
                    }
                    i += dir * mag;
                }
                Ok(last)
            }
            Expr::ForIn {
                index,
                var,
                iter,
                body,
            } => {
                let items: Vec<(Value, Value)> = match self.eval(fr, g, iter)? {
                    Value::Tuple(items) => items
                        .iter()
                        .enumerate()
                        .map(|(k, v)| (Value::Int(k as i64), v.clone()))
                        .collect(),
                    r @ Value::Ref(_) => {
                        self.ref_items(&r).or_else(|m| fail(m, Span::default()))?
                    }
                    _ => return Ok(Value::Na),
                };
                let mut last = Value::Na;
                for (k, v) in items.iter() {
                    if let Some(ix) = index {
                        set(&mut fr.slots[*ix as usize], k.clone(), epoch);
                    }
                    set(&mut fr.slots[*var as usize], v.clone(), epoch);
                    match self.block(fr, g, body) {
                        Ok(v) => last = v,
                        Err(Ctl::Break) => break,
                        Err(Ctl::Continue) => {}
                        Err(e) => return Err(e),
                    }
                }
                Ok(last)
            }
            Expr::While { cond, body, span } => {
                let mut last = Value::Na;
                let mut iters = 0u64;
                while self.eval(fr, g, cond)?.truthy() {
                    iters += 1;
                    self.tick(*span)?;
                    if iters > self.limits.max_loop_iterations {
                        return fail(
                            format!(
                                "The loop exceeded the limit of {} iterations",
                                self.limits.max_loop_iterations
                            ),
                            *span,
                        );
                    }
                    match self.block(fr, g, body) {
                        Ok(v) => last = v,
                        Err(Ctl::Break) => break,
                        Err(Ctl::Continue) => {}
                        Err(e) => return Err(e),
                    }
                }
                Ok(last)
            }
            Expr::Strat { cmd, args, span } => {
                let vals = self.args(fr, g, args)?;
                if let Some(b) = self.strat.as_deref_mut() {
                    b.command(*cmd, &vals).or_else(|m| fail(m, *span))?;
                }
                Ok(Value::Void)
            }
            Expr::StratFn { func, arg, span } => {
                let x = self.eval(fr, g, arg)?.f64();
                match self.strat.as_deref() {
                    Some(b) => b.function(*func, x).or_else(|m| fail(m, *span)),
                    None => Ok(Value::Na),
                }
            }
            Expr::StratVar(v) => Ok(self.strat.as_deref().map_or(Value::Na, |b| b.var(*v))),
            Expr::Trade { open, field, index } => {
                let n = self.eval(fr, g, index)?;
                Ok(self
                    .strat
                    .as_deref()
                    .map_or(Value::Na, |b| b.trade(*open, *field, &n)))
            }
            Expr::Alert {
                message,
                freq,
                span,
            } => {
                // The message is always evaluated: it may hold stateful calls
                // (`str.tostring(ta.rsi(close, 14))`) that must advance.
                let msg = self.eval(fr, g, message)?;
                let freq = match self.eval(fr, g, freq)? {
                    Value::Str(f) => AlertFreq::parse(&f),
                    _ => None,
                };
                let Some(freq) = freq else {
                    return fail(
                        "alert: 'freq' must be alert.freq_all, alert.freq_once_per_bar or \
                         alert.freq_once_per_bar_close",
                        *span,
                    );
                };
                let fire = match freq {
                    AlertFreq::All => true,
                    AlertFreq::OncePerBarClose => self.confirmed,
                    AlertFreq::OncePerBar => {
                        let mut key = self.call_path.clone();
                        key.push(span.start);
                        let first = !self.fired.contains(&key) && !self.fired_now.contains(&key);
                        if first {
                            self.fired_now.push(key);
                        }
                        first
                    }
                };
                if fire {
                    self.alerts.push(AlertEvent {
                        message: match msg {
                            Value::Str(s) => s.to_string(),
                            _ => String::new(),
                        },
                        freq,
                        span: *span,
                    });
                }
                Ok(Value::Void)
            }
            Expr::AlertCondition { id, cond } => {
                let v = self.eval(fr, g, cond)?.truthy();
                if let Some(c) = self.conds.get_mut(*id as usize) {
                    *c = v;
                }
                Ok(Value::Void)
            }
            Expr::Coll {
                op,
                int_elem,
                args,
                span,
            } => {
                let vals = self.args(fr, g, args)?;
                coll_exec(*op, *int_elem, self.heap, vals).or_else(|m| fail(m, *span))
            }
            Expr::New { ty, args } => {
                let fields = self.args(fr, g, args)?;
                Ok(self.heap.alloc(Obj::Udt(Udt { ty: *ty, fields })))
            }
            Expr::GetField {
                obj,
                field,
                name,
                span,
            } => {
                let o = self.eval(fr, g, obj)?;
                match self.heap.udt_fields(&o) {
                    Some(f) => Ok(f.get(*field as usize).cloned().unwrap_or(Value::Na)),
                    None => fail(
                        format!("Cannot access field '{name}' of an na object"),
                        *span,
                    ),
                }
            }
            Expr::EnumOf { enum_id, inner } => {
                let v = self.eval(fr, g, inner)?;
                let titles = self.prog.enums.get(*enum_id as usize);
                let found = titles.and_then(|ts| {
                    let i = match &v {
                        Value::Str(s) => ts.iter().position(|t| t == s).unwrap_or(0),
                        _ => 0,
                    };
                    ts.get(i).map(|t| Value::Enum(i as u32, t.clone()))
                });
                Ok(found.unwrap_or(Value::Na))
            }
            Expr::Input(id) => Ok(self.inputs.get(*id as usize).cloned().unwrap_or(Value::Na)),
            Expr::InputSource(id) => {
                let var = match self.inputs.get(*id as usize) {
                    Some(Value::Str(s)) => BarVar::from_source_name(s),
                    _ => None,
                };
                Ok(var.map_or(Value::Na, |v| {
                    bar_value(v, &self.bar, self.bar_index, self.confirmed)
                }))
            }
            Expr::Request(r) => self.request(fr, g, r),
            Expr::Output {
                id,
                kind,
                values,
                colors,
                props,
            } => {
                if self.props.is_some() && !props.is_empty() {
                    let mut out = Vec::with_capacity(props.len());
                    for (name, e) in props {
                        let v = self.eval(fr, g, e)?;
                        out.push((
                            *id,
                            Prop {
                                name: (*name).to_owned(),
                                value: v.to_lit(),
                            },
                        ));
                    }
                    if let Some(all) = self.props.as_mut() {
                        all.extend(out);
                    }
                }
                let vals = self.args(fr, g, values)?;
                let cols = self.args(fr, g, colors)?;
                if let Some(p) = self.points.get_mut(*id as usize) {
                    for (dst, v) in p.values.iter_mut().zip(&vals) {
                        *dst = match v {
                            Value::Bool(true) => 1.0,
                            Value::Bool(false) => f64::NAN,
                            v => v.f64(),
                        };
                    }
                    for (dst, c) in p.colors.iter_mut().zip(&cols) {
                        *dst = match c {
                            Value::Color(c) => Some(*c),
                            _ => None,
                        };
                    }
                }
                Ok(match kind {
                    OutputKind::Plot | OutputKind::Hline => Value::Id(*id),
                    _ => Value::Void,
                })
            }
        }
    }

    /// `for … in` over an array (index, element), a map (key, value) or a
    /// matrix (row index, row as a new array). Iterates over a snapshot taken
    /// when the loop starts.
    fn ref_items(&mut self, r: &Value) -> Result<Vec<(Value, Value)>, String> {
        let rows = match self.heap.get(r) {
            Some(Obj::Map(m)) => {
                return Ok(m.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
            }
            Some(Obj::Matrix(m)) => {
                let cols = m.cols.max(1);
                m.data
                    .chunks(cols)
                    .take(m.rows)
                    .map(|c| c.iter().cloned().collect())
                    .collect::<Vec<std::collections::VecDeque<Value>>>()
            }
            _ => {
                return Ok(self
                    .heap
                    .array(r)?
                    .iter()
                    .enumerate()
                    .map(|(i, v)| (Value::Int(i as i64), v.clone()))
                    .collect());
            }
        };
        rows.into_iter()
            .enumerate()
            .map(|(i, row)| Ok((Value::Int(i as i64), self.heap.new_array(row)?)))
            .collect()
    }

    fn host_value(&self, h: HostVar) -> Value {
        let si = &self.host.syminfo;
        let tf = self.host.timeframe.as_str();
        let (mult, unit) = timeframe_flags(tf);
        let s = |x: &str| Value::str(x);
        match h {
            HostVar::Ticker => s(&si.ticker),
            HostVar::TickerId => {
                if si.prefix.is_empty() {
                    s(&si.ticker)
                } else {
                    s(&format!("{}:{}", si.prefix, si.ticker))
                }
            }
            HostVar::Prefix => s(&si.prefix),
            HostVar::Description => s(&si.description),
            HostVar::Currency => s(&si.currency),
            HostVar::BaseCurrency => s(&si.basecurrency),
            HostVar::Type => s(&si.kind),
            HostVar::Mintick => Value::float(si.mintick),
            HostVar::PointValue => Value::float(si.pointvalue),
            HostVar::Timezone => s(&si.timezone),
            HostVar::Session => s(&si.session),
            HostVar::Period => s(&crate::hostfns::period(self.host)),
            HostVar::Multiplier => Value::Int(mult),
            HostVar::IsIntraday => Value::Bool(matches!(unit, 'm' | 'S')),
            HostVar::IsDaily => Value::Bool(unit == 'D'),
            HostVar::IsWeekly => Value::Bool(unit == 'W'),
            HostVar::IsMonthly => Value::Bool(unit == 'M'),
            HostVar::IsDwm => Value::Bool(matches!(unit, 'D' | 'W' | 'M')),
            HostVar::IsMinutes => Value::Bool(unit == 'm'),
            HostVar::IsSeconds => Value::Bool(unit == 'S'),
        }
    }
}
