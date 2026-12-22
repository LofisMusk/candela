//! Other symbols and timeframes: `request.security`,
//! `request.security_lower_tf` and `ticker.*`.
//!
//! The runtime never does I/O. The host asks [`crate::Runtime::requests`]
//! which series a script needs, loads them (through the server's market
//! gateway) and pushes them with `set_request_bars` / `update_request_bar`.
//!
//! **Contexts.** Each requested (ticker id, timeframe) gets a *shadow*
//! [`Runtime`]: the same program, run over the requested bars, with the
//! requested symbol's `syminfo.*` and timeframe. Plots and other outputs are
//! skipped there; at a `request.*` call the shadow evaluates the expression in
//! place (with its own `ta.*` states, user-function frames and `var`s) and
//! records the value for that requested bar (a [`Row`]). The main runtime only
//! reads rows, aligned to the chart bar by time (see [`select`]), so contexts
//! never depend on the chart script's state and main rollback needs nothing
//! extra.
//!
//! **Realtime.** Confirmed requested bars are committed in the context; the
//! forming requested bar runs as an unconfirmed update of the context (its own
//! rollback), recomputed whenever the host pushes a new version of it.

pub(crate) mod align;
pub(crate) mod charttypes;
pub(crate) mod ticker;

use std::collections::{BTreeMap, HashMap};

use candela_model::Bar;

use crate::check::Program;
use crate::collections::heap::{Matrix, PMap};
use crate::collections::{Heap, Obj, Udt};
use crate::hostfns::Tf;
use crate::output::{ChartContext, HostContext, Limits, RuntimeError, SymInfo};
use crate::runtime::Runtime;
use crate::types::Value;
use charttypes::Builder;
use ticker::{ChartType, TickerId};

/// One data series a script needs: load it and push it with
/// [`Runtime::set_request_bars`] / [`Runtime::update_request_bar`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataRequest {
    /// The symbol to load, `PROVIDER:TICKER` (modifiers such as Heikin Ashi
    /// are applied by the runtime, so this is always the plain symbol).
    pub symbol: String,
    /// Timeframe in Pine v6 notation (`"60"`, `"1D"`, `"1W"`).
    pub timeframe: String,
    /// The timeframe is lower than the chart's (intrabars): loading the
    /// chart's visible range is enough. Otherwise load the chart's range plus
    /// warm-up history before it (the requested context computes its own
    /// `ta.*` from its first bar).
    pub lower: bool,
    /// `calc_bars_count` of the request, if given: only that many of the
    /// most recent bars are used.
    pub calc_bars_count: Option<usize>,
}

/// A data series key: (plain symbol, normalised timeframe).
pub(crate) type DataKey = (String, String);

/// The key the runtime files a requested series under: the normalised symbol
/// (`binance:BTCUSDT` → `BINANCE:BTCUSDT`) and timeframe (`"D"` → `"1D"`).
/// Hosts use it to match pushed series with [`DataRequest`]s (whose fields
/// are already normalised). `None` for an invalid timeframe.
pub fn request_key(symbol: &str, timeframe: &str) -> Option<(String, String)> {
    Some((norm_symbol(symbol), norm_tf(timeframe)?))
}

/// Normalises a host-given timeframe (`"D"` and `"1D"` are the same).
pub(crate) fn norm_tf(tf: &str) -> Option<String> {
    Tf::parse(tf).filter(|t| t.unit != 'T').map(Tf::period)
}

/// Normalises a host-given symbol (`binance:BTCUSDT` → `BINANCE:BTCUSDT`).
pub(crate) fn norm_symbol(s: &str) -> String {
    let mut t = TickerId::plain(s);
    t.normalize("");
    t.symbol
}

/// Bars of one requested series as pushed by the host.
#[derive(Clone, Debug, Default)]
pub(crate) struct Series {
    /// Confirmed bars, oldest first.
    pub bars: Vec<Bar>,
    /// The forming (last, unconfirmed) bar.
    pub forming: Option<Bar>,
    /// Set by the host when the series cannot be loaded.
    pub error: Option<String>,
    /// Bumped on every change that is not an append (contexts restart).
    pub version: u64,
}

impl Series {
    /// Whether `other` is the same state of the same series (a cheap check).
    fn same(&self, other: &Series) -> bool {
        self.version == other.version
            && self.bars.len() == other.bars.len()
            && self.forming == other.forming
            && self.error == other.error
    }

    /// Replaces everything.
    pub fn set(&mut self, bars: &[Bar], last_forming: bool) {
        let mut v: Vec<Bar> = bars.to_vec();
        v.sort_by_key(|b| b.time);
        v.dedup_by_key(|b| b.time);
        self.forming = if last_forming { v.pop() } else { None };
        self.bars = v;
        self.error = None;
        self.version += 1;
    }

    /// A live update, with the runtime's rules: the same time replaces the
    /// forming bar, a newer bar confirms the forming one, older updates are
    /// ignored (a late correction of the last confirmed bar replaces it).
    pub fn update(&mut self, bar: Bar, confirmed: bool) {
        self.error = None;
        if let Some(last) = self.bars.last_mut()
            && bar.time <= last.time
        {
            if bar.time == last.time && confirmed && *last != bar {
                *last = bar;
                self.version += 1;
            }
            return;
        }
        if let Some(f) = self.forming
            && f.time < bar.time
        {
            self.bars.push(f);
            self.forming = None;
        }
        if confirmed {
            self.bars.push(bar);
            self.forming = None;
        } else {
            self.forming = Some(bar);
        }
    }
}

/// A value copied out of a context's heap (contexts and the chart script have
/// separate heaps).
#[derive(Clone, Debug)]
pub(crate) enum Detached {
    Val(Value),
    Tuple(Vec<Detached>),
    Array(Vec<Detached>),
    Matrix {
        rows: usize,
        cols: usize,
        data: Vec<Detached>,
    },
    Map(Vec<(Detached, Detached)>),
    Udt {
        ty: u32,
        fields: Vec<Detached>,
    },
}

/// Deepest object nesting copied between heaps (self-referencing objects
/// stop there with `na`).
const MAX_DEPTH: u32 = 32;

pub(crate) fn detach(heap: &Heap, v: &Value) -> Detached {
    detach_at(heap, v, 0)
}

fn detach_at(heap: &Heap, v: &Value, depth: u32) -> Detached {
    let sub = |x: &Value| detach_at(heap, x, depth + 1);
    match v {
        Value::Tuple(items) => Detached::Tuple(items.iter().map(sub).collect()),
        Value::Ref(_) if depth >= MAX_DEPTH => Detached::Val(Value::Na),
        Value::Ref(_) => match heap.get(v) {
            Some(Obj::Matrix(m)) => Detached::Matrix {
                rows: m.rows,
                cols: m.cols,
                data: m.data.iter().map(sub).collect(),
            },
            Some(Obj::Map(m)) => Detached::Map(m.iter().map(|(k, x)| (sub(k), sub(x))).collect()),
            Some(Obj::Udt(u)) => Detached::Udt {
                ty: u.ty,
                fields: u.fields.iter().map(sub).collect(),
            },
            Some(Obj::Array(_) | Obj::Slice { .. }) => match heap.array(v) {
                Ok(a) => Detached::Array(a.iter().map(sub).collect()),
                Err(_) => Detached::Val(Value::Na),
            },
            None => Detached::Val(Value::Na),
        },
        v => Detached::Val(v.clone()),
    }
}

/// Copies a detached value into `heap`.
pub(crate) fn attach(heap: &mut Heap, d: &Detached) -> Value {
    match d {
        Detached::Val(v) => v.clone(),
        Detached::Tuple(items) => Value::Tuple(items.iter().map(|x| attach(heap, x)).collect()),
        Detached::Array(items) => {
            let items = items.iter().map(|x| attach(heap, x)).collect();
            heap.alloc(Obj::Array(items))
        }
        Detached::Matrix { rows, cols, data } => {
            let data = data.iter().map(|x| attach(heap, x)).collect();
            heap.alloc(Obj::Matrix(Matrix {
                rows: *rows,
                cols: *cols,
                data,
            }))
        }
        Detached::Map(pairs) => {
            let mut m = PMap::default();
            for (k, v) in pairs {
                let (k, v) = (attach(heap, k), attach(heap, v));
                let _ = m.put(k, v);
            }
            heap.alloc(Obj::Map(m))
        }
        Detached::Udt { ty, fields } => {
            let fields = fields.iter().map(|x| attach(heap, x)).collect();
            heap.alloc(Obj::Udt(Udt { ty: *ty, fields }))
        }
    }
}

/// Identifies one `request.*` call instance: the user-function call sites
/// from the script body down, then the call's span start (like `alert()`).
pub(crate) type CallKey = Vec<u32>;

/// A requested context: (encoded ticker id, normalised timeframe).
pub(crate) type CtxKey = (String, String);

/// The value of every wanted call on one requested bar.
#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub open: i64,
    /// When the bar closes (session-aware; clipped to the next bar's open).
    pub close: i64,
    /// Values by position in [`Context::wanted`]; `None`: the call was not
    /// reached on this bar.
    pub values: Vec<Option<Detached>>,
}

/// A shadow runtime over one requested series.
#[derive(Debug)]
pub(crate) struct Context {
    pub rt: Box<Runtime>,
    pub tf: Tf,
    pub info: SymInfo,
    pub chart: ChartType,
    pub data_version: u64,
    /// Confirmed bars fed so far (index in the series).
    pub fed: usize,
    pub rows: Vec<Row>,
    /// Row of the forming bar, and the bar it was computed from.
    pub forming: Option<(Row, Bar)>,
    /// Committed Heikin Ashi (open, close) of the last confirmed bar.
    ha_prev: Option<(f64, f64)>,
    /// Makes the bars of Renko and the other chart types without time.
    builder: Option<Builder>,
    pub error: Option<RuntimeError>,
}

/// Request state of a shadow runtime.
#[derive(Clone, Debug, Default)]
pub(crate) struct Shadow {
    pub wanted: Vec<CallKey>,
    /// Values captured during the current update: (position in `wanted`,
    /// value).
    pub captured: Vec<(usize, Detached)>,
}

/// How `request.*` calls behave in a runtime.
#[derive(Debug, Default)]
pub(crate) enum Mode {
    /// The chart script: reads contexts.
    #[default]
    Main,
    /// A requested context: evaluates wanted calls in place.
    Shadow(Shadow),
    /// A dry run that only records which series are needed.
    Discover,
}

/// A call of the chart script resolved to one context. A dynamic request (a
/// `series` symbol or timeframe, a call in a loop) has one per context.
pub(crate) type CallId = (CallKey, CtxKey);

#[derive(Clone, Debug, Default)]
pub(crate) struct Call {
    /// Row index selected on the last confirmed chart bar (`gaps_on`).
    pub prev_sel: Option<usize>,
}

/// Everything about `request.*` a runtime owns.
#[derive(Debug, Default)]
pub(crate) struct Requests {
    pub mode: Mode,
    /// Series pushed by the host.
    pub data: HashMap<DataKey, Series>,
    /// `syminfo.*` of requested symbols, by plain symbol.
    pub infos: HashMap<String, SymInfo>,
    pub calls: HashMap<CallId, Call>,
    pub contexts: HashMap<CtxKey, Context>,
    /// Every series needed so far (discovery and runs).
    pub needed: BTreeMap<DataKey, DataRequest>,
    /// Series that were needed while not loaded.
    pub missing: BTreeMap<DataKey, DataRequest>,
    /// Row selections of this update, committed when it is confirmed.
    pub sel_now: Vec<(CallId, Option<usize>)>,
    /// A requested context is evaluating a wanted expression: the requests in
    /// it are its own (nested requests).
    pub inside: bool,
    /// Discovery in a requested context: only record which series the
    /// nested requests need.
    pub probing: bool,
    /// Discovery (dry run) done.
    pub discovered: bool,
}

impl Requests {
    pub fn is_shadow(&self) -> bool {
        matches!(self.mode, Mode::Shadow(_))
    }

    /// Notes that a series is needed.
    pub fn need(&mut self, key: &DataKey, lower: bool, calc: Option<usize>) {
        let e = self
            .needed
            .entry(key.clone())
            .or_insert_with(|| DataRequest {
                symbol: key.0.clone(),
                timeframe: key.1.clone(),
                lower,
                calc_bars_count: calc,
            });
        e.lower &= lower;
        e.calc_bars_count = match (e.calc_bars_count, calc) {
            (Some(a), Some(b)) => Some(a.max(b)),
            _ => None,
        };
    }

    /// Notes the series that a context's own (nested) requests need. `lower` is
    /// always meant relative to the chart's timeframe.
    pub fn need_nested(&mut self, inner: Vec<DataRequest>, chart: Tf) -> Vec<DataKey> {
        let mut keys = Vec::with_capacity(inner.len());
        for n in inner {
            let key: DataKey = (n.symbol, n.timeframe);
            let lower = Tf::parse(&key.1).is_some_and(|t| t.seconds() < chart.seconds());
            self.need(&key, lower, n.calc_bars_count);
            keys.push(key);
        }
        keys
    }

    /// Commits (confirmed update) or drops the row selections of an update.
    pub fn finish_update(&mut self, confirmed: bool) {
        let sel = std::mem::take(&mut self.sel_now);
        if confirmed {
            for (k, s) in sel {
                if let Some(c) = self.calls.get_mut(&k) {
                    c.prev_sel = s;
                }
            }
        }
    }
}

/// Heikin Ashi bar from a source bar and the previous HA (open, close).
fn heikin_ashi(b: &Bar, prev: Option<(f64, f64)>) -> Bar {
    let close = (b.open + b.high + b.low + b.close) / 4.0;
    let open = match prev {
        Some((po, pc)) => (po + pc) / 2.0,
        None => (b.open + b.close) / 2.0,
    };
    Bar {
        time: b.time,
        open,
        high: b.high.max(open).max(close),
        low: b.low.min(open).min(close),
        close,
        volume: b.volume,
    }
}

impl Context {
    /// A context for `tickerid` on `tf`, capturing `wanted`.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        prog: &Program,
        host: &HostContext,
        limits: &Limits,
        info: SymInfo,
        tid: &TickerId,
        tf: Tf,
        wanted: Vec<CallKey>,
        start: usize,
    ) -> Context {
        let shadow_host = HostContext {
            syminfo: info.clone(),
            timeframe: tf.period(),
            inputs: host.inputs.clone(),
        };
        let mut rt = Runtime::new_shadow(prog.clone(), shadow_host, limits.clone());
        rt.set_chart_context(ChartContext::default());
        rt.req_state_mut().mode = Mode::Shadow(Shadow {
            wanted,
            captured: Vec::new(),
        });
        let builder = match tid.chart {
            ChartType::Built(kind) => Some(Builder::new(kind, info.mintick)),
            _ => None,
        };
        Context {
            rt: Box::new(rt),
            tf,
            info,
            builder,
            chart: tid.chart,
            data_version: 0,
            fed: start,
            rows: Vec::new(),
            forming: None,
            ha_prev: None,
            error: None,
        }
    }

    /// Gives the context the host's data for the requests nested in its
    /// expressions.
    pub fn share(&mut self, data: &HashMap<DataKey, Series>, infos: &HashMap<String, SymInfo>) {
        let req = self.rt.req_state_mut();
        for (k, s) in data {
            if !req.data.get(k).is_some_and(|d| d.same(s)) {
                req.data.insert(k.clone(), s.clone());
            }
        }
        if req.infos.len() != infos.len() {
            req.infos = infos.clone();
        }
    }

    pub fn wanted(&self) -> &[CallKey] {
        match &self.rt.req_state().mode {
            Mode::Shadow(s) => &s.wanted,
            _ => &[],
        }
    }

    /// Runs the context over the series' new bars.
    pub fn sync(&mut self, series: &Series) {
        if self.error.is_some() {
            return;
        }
        if self.builder.is_some() {
            return self.sync_built(series);
        }
        while self.fed < series.bars.len() {
            let src = series.bars[self.fed];
            let bar = match self.chart {
                ChartType::HeikinAshi => {
                    let ha = heikin_ashi(&src, self.ha_prev);
                    self.ha_prev = Some((ha.open, ha.close));
                    ha
                }
                ChartType::Standard | ChartType::Built(_) => src,
            };
            self.fed += 1;
            let Some(row) = self.step(&bar, true) else {
                return;
            };
            if let Some(prev) = self.rows.last_mut() {
                prev.close = prev.close.min(row.open);
            }
            self.rows.push(row);
            // A forming row older than this bar is stale.
            if self
                .forming
                .as_ref()
                .is_some_and(|(_, f)| f.time <= bar.time)
            {
                self.forming = None;
            }
        }
        match series.forming {
            None => self.forming = None,
            Some(f) if self.forming.as_ref().is_some_and(|(_, b)| *b == f) => {}
            Some(f) => {
                if self.rows.last().is_some_and(|r| r.open >= f.time) {
                    self.forming = None;
                    return;
                }
                let bar = match self.chart {
                    ChartType::HeikinAshi => heikin_ashi(&f, self.ha_prev),
                    ChartType::Standard | ChartType::Built(_) => f,
                };
                self.forming = self.step(&bar, false).map(|row| (row, f));
            }
        }
    }

    /// [`Context::sync`] for the chart types without time: every confirmed
    /// source bar makes zero or more rows, visible from its close.
    fn sync_built(&mut self, series: &Series) {
        while self.fed < series.bars.len() {
            let src = series.bars[self.fed];
            self.fed += 1;
            let made = match self.builder.as_mut().map(|b| b.push(&src)) {
                Some(Ok(bars)) => bars,
                Some(Err(message)) => {
                    self.error = Some(RuntimeError {
                        message,
                        span: crate::Span::default(),
                        bar_index: self.fed as i64 - 1,
                    });
                    return;
                }
                None => return,
            };
            let close = align::bar_close(src.time, self.tf, &self.info);
            // The next source bar's open clips every row of the previous one.
            for prev in self.rows.iter_mut().rev() {
                if prev.close <= src.time {
                    break;
                }
                prev.close = src.time;
            }
            for bar in &made {
                let Some(mut row) = self.step(bar, true) else {
                    return;
                };
                row.close = close;
                self.rows.push(row);
            }
        }
    }

    /// One update of the shadow runtime and the values it captured.
    fn step(&mut self, bar: &Bar, confirmed: bool) -> Option<Row> {
        if let Err(e) = self.rt.update(bar, confirmed) {
            self.error = Some(e);
            return None;
        }
        let n = self.wanted().len();
        let captured = match &mut self.rt.req_state_mut().mode {
            Mode::Shadow(s) => std::mem::take(&mut s.captured),
            _ => Vec::new(),
        };
        let mut values = vec![None; n];
        for (i, d) in captured {
            if let Some(v) = values.get_mut(i) {
                *v = Some(d);
            }
        }
        Some(Row {
            open: bar.time,
            close: align::bar_close(bar.time, self.tf, &self.info),
            values,
        })
    }
}

/// How a chart bar picks the requested bar it sees.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pick {
    /// Chart bar open time.
    pub open: i64,
    /// Chart bar close time.
    pub close: i64,
    pub lookahead: bool,
    /// The chart bar is a realtime bar (`barstate.isrealtime`).
    pub realtime: bool,
}

/// The row a chart bar sees through `request.security`: its index (the
/// forming row has index `rows.len()`) and the row.
///
/// - `lookahead_on`: the last requested bar that opened at or before the
///   chart bar's open (on higher timeframes: the bar containing the chart
///   bar, final values on history; on lower timeframes: the first intrabar).
/// - `lookahead_off` on historical chart bars: the last *confirmed* requested
///   bar that closed at or before the chart bar's close.
/// - `lookahead_off` on realtime chart bars: the last requested bar that
///   opened before the chart bar closes, the forming one included (values of
///   a forming higher-timeframe bar change with every tick: repainting).
pub(crate) fn select(ctx: &Context, p: Pick) -> Option<(usize, &Row)> {
    let rows = &ctx.rows;
    let forming = ctx.forming.as_ref().map(|(r, _)| r);
    let last_by_open = |ok: &dyn Fn(i64) -> bool| -> Option<(usize, &Row)> {
        if let Some(f) = forming
            && ok(f.open)
        {
            return Some((rows.len(), f));
        }
        let n = rows.partition_point(|r| ok(r.open));
        n.checked_sub(1).map(|i| (i, &rows[i]))
    };
    if p.lookahead {
        last_by_open(&|o| o <= p.open)
    } else if p.realtime {
        last_by_open(&|o| o < p.close)
    } else {
        let n = rows.partition_point(|r| r.close <= p.close);
        n.checked_sub(1).map(|i| (i, &rows[i]))
    }
}

/// The rows of the intrabars of a chart bar (`request.security_lower_tf`):
/// requested bars that opened within the chart bar; on historical chart bars
/// only confirmed ones.
pub(crate) fn intrabars(ctx: &Context, p: Pick) -> Vec<&Row> {
    let from = ctx.rows.partition_point(|r| r.open < p.open);
    let to = ctx.rows.partition_point(|r| r.open < p.close);
    let mut out: Vec<&Row> = ctx.rows[from..to].iter().collect();
    if p.realtime
        && let Some((f, _)) = &ctx.forming
        && f.open >= p.open
        && f.open < p.close
    {
        out.push(f);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn series_updates() {
        let mut s = Series::default();
        s.set(&[bar(2, 2.0), bar(1, 1.0), bar(3, 3.0)], true);
        assert_eq!(s.bars.len(), 2);
        assert_eq!(s.forming.map(|b| b.time), Some(3));
        let v = s.version;
        s.update(bar(3, 3.5), false);
        assert_eq!(s.forming.map(|b| b.close), Some(3.5));
        // A newer bar confirms the forming one.
        s.update(bar(4, 4.0), false);
        assert_eq!(s.bars.last().map(|b| b.close), Some(3.5));
        assert_eq!(s.forming.map(|b| b.time), Some(4));
        s.update(bar(4, 4.1), true);
        assert_eq!(s.bars.len(), 4);
        assert!(s.forming.is_none());
        // Late updates of older bars are ignored; a correction of the last
        // confirmed bar restarts contexts.
        s.update(bar(2, 9.0), true);
        assert_eq!(s.version, v);
        s.update(bar(4, 4.2), true);
        assert_eq!(s.version, v + 1);
    }

    #[test]
    fn heikin_ashi_bars() {
        let b = Bar {
            time: 0,
            open: 10.0,
            high: 14.0,
            low: 9.0,
            close: 12.0,
            volume: 1.0,
        };
        let ha = heikin_ashi(&b, None);
        assert_eq!(ha.open, 11.0);
        assert_eq!(ha.close, 11.25);
        assert_eq!((ha.high, ha.low), (14.0, 9.0));
        let ha2 = heikin_ashi(&b, Some((ha.open, ha.close)));
        assert_eq!(ha2.open, 11.125);
    }

    #[test]
    fn detach_roundtrip() {
        let mut h = Heap::default();
        let arr = h.alloc(Obj::Array([Value::Int(1), Value::Float(2.5)].into()));
        let u = h.alloc(Obj::Udt(Udt {
            ty: 0,
            fields: vec![arr.clone(), Value::str("x")],
        }));
        let d = detach(&h, &Value::Tuple(vec![u, Value::Bool(true)].into()));
        let mut h2 = Heap::default();
        let _pad = h2.alloc(Obj::Array(Default::default()));
        let v = attach(&mut h2, &d);
        let Value::Tuple(items) = v else { panic!() };
        let fields = h2.udt_fields(&items[0]).unwrap().to_vec();
        assert_eq!(h2.array(&fields[0]).unwrap().len(), 2);
        assert!(matches!(&fields[1], Value::Str(s) if &**s == "x"));
    }
}
