//! `request.*` calls in the VM, and the host API on [`Runtime`] for
//! requested data. A child module of `runtime` (it uses the VM's internals).

use std::collections::VecDeque;

use candela_model::Bar;

use super::{Frame, Res, Runtime, Slot, Vm, fail};
use crate::check::Program;
use crate::collections::{Heap, Obj};
use crate::hostfns::{Tf, chart_tf};
use crate::ir::ReqExpr;
use crate::output::{HostContext, Limits, SymInfo};
use crate::request::ticker::{ChartType, TickerId};
use crate::request::{
    Call, CallId, CallKey, Context, CtxKey, DataKey, DataRequest, Detached, Mode, Pick, Requests,
    Shadow, align, attach, detach, intrabars, norm_symbol, norm_tf, select,
};
use crate::types::Value;

/// Most distinct `request.*` call instances per script (Pine v6's limit on
/// unique requests).
pub(crate) const MAX_CALLS: usize = crate::check::MAX_REQUESTS as usize;

/// `na`, an `na` tuple, or empty arrays: what a request returns without data.
fn na_shape(heap: &mut Heap, r: &ReqExpr) -> Value {
    let one = |heap: &mut Heap| {
        if r.lower {
            heap.alloc(Obj::Array(VecDeque::new()))
        } else {
            Value::Na
        }
    };
    match r.arity {
        None => one(heap),
        Some(n) => Value::Tuple((0..n).map(|_| one(heap)).collect()),
    }
}

fn text(v: &Value) -> Option<String> {
    match v {
        Value::Str(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
        _ => None,
    }
}

/// `syminfo.tickerid` of a host context.
fn chart_symbol(host: &HostContext) -> String {
    let si = &host.syminfo;
    if si.prefix.is_empty() {
        si.ticker.clone()
    } else {
        format!("{}:{}", si.prefix.to_ascii_uppercase(), si.ticker)
    }
}

/// `syminfo.*` for a requested symbol: what the host set, else the chart's
/// for the chart's own symbol, else the chart's with the prefix and ticker
/// replaced.
fn info_for(req: &Requests, host: &HostContext, symbol: &str) -> SymInfo {
    if let Some(i) = req.infos.get(symbol) {
        return i.clone();
    }
    let mut i = host.syminfo.clone();
    if symbol != chart_symbol(host) {
        let (prefix, ticker) = symbol.split_once(':').unwrap_or(("", symbol));
        i.prefix = prefix.to_owned();
        i.ticker = ticker.to_owned();
        i.description = ticker.to_owned();
    }
    i
}

impl<'p> Vm<'p> {
    /// Evaluates a `request.security` / `request.security_lower_tf` call.
    pub(super) fn request(
        &mut self,
        fr: &mut Frame,
        g: Option<&[Slot]>,
        r: &'p ReqExpr,
    ) -> Res<Value> {
        let mut key = self.call_path.clone();
        key.push(r.span.start);
        // In a requested context: evaluate the wanted calls in place.
        if let Mode::Shadow(sh) = &self.req.mode {
            if let Some(pos) = sh.wanted.iter().position(|k| *k == key) {
                // A call in a loop has one value per bar: the expression (and its
                // `ta.*` states) runs once.
                if let Some((_, d)) = sh.captured.iter().find(|(i, _)| *i == pos) {
                    return Ok(if r.lower {
                        na_shape(self.heap, r)
                    } else {
                        attach(self.heap, &d.clone())
                    });
                }
                let outer = std::mem::replace(&mut self.req.inside, true);
                let v = self.eval(fr, g, &r.expr);
                self.req.inside = outer;
                let v = v?;
                let d = detach(self.heap, &v);
                if let Mode::Shadow(sh) = &mut self.req.mode {
                    sh.captured.push((pos, d));
                }
                return Ok(if r.lower { na_shape(self.heap, r) } else { v });
            }
            // Requests nested in a wanted expression belong to this context.
            if !self.req.inside {
                if r.nested {
                    // The wanted call may be inside this one's expression.
                    self.eval(fr, g, &r.expr)?;
                }
                return Ok(na_shape(self.heap, r));
            }
        }
        let name = if r.lower {
            "request.security_lower_tf"
        } else {
            "request.security"
        };
        let span = r.span;
        let sym = self.eval(fr, g, &r.symbol)?;
        let tfv = self.eval(fr, g, &r.timeframe)?;
        let gaps_on = matches!(self.eval(fr, g, &r.gaps)?, Value::Str(s) if &*s == "gaps_on");
        let lookahead =
            matches!(self.eval(fr, g, &r.lookahead)?, Value::Str(s) if &*s == "lookahead_on");
        let ignore_symbol = self.eval(fr, g, &r.ignore_invalid_symbol)?.truthy();
        let ignore_tf = self.eval(fr, g, &r.ignore_invalid_timeframe)?.truthy();
        let currency = text(&self.eval(fr, g, &r.currency)?);
        let calc = match self.eval(fr, g, &r.calc_bars_count)? {
            Value::Int(n) if n > 0 => Some(n as usize),
            Value::Float(f) if f >= 1.0 => Some(f as usize),
            _ => None,
        };

        let host = self.host;
        let (chart_sym, ctf) = (chart_symbol(host), chart_tf(host));
        let mut tid = match TickerId::parse(&text(&sym).unwrap_or_else(|| chart_sym.clone())) {
            Ok(t) => t,
            Err(m) => return fail(format!("{name}: {m}"), span),
        };
        tid.normalize(&host.syminfo.prefix);
        let tf = match text(&tfv) {
            None => ctf,
            Some(s) => match Tf::parse(&s) {
                Some(t) if t.unit != 'T' => t,
                Some(_) => {
                    return fail(format!("{name}: tick timeframes are not supported"), span);
                }
                None => return fail(format!("{name}: invalid timeframe \"{s}\""), span),
            },
        };
        if r.lower && tf.seconds() > ctf.seconds() {
            if ignore_tf {
                return Ok(na_shape(self.heap, r));
            }
            return fail(
                format!(
                    "{name}: the requested timeframe '{}' is higher than the chart's '{}'",
                    tf.period(),
                    ctf.period()
                ),
                span,
            );
        }
        // The chart's own context: the expression itself.
        if tid.chart == ChartType::Standard
            && tid.symbol == chart_sym
            && tf.period() == ctf.period()
        {
            if let Some(c) = &currency
                && c != "NONE"
                && *c != host.syminfo.currency
            {
                return fail(currency_error(name, c, &host.syminfo.currency), span);
            }
            let v = self.eval(fr, g, &r.expr)?;
            if !r.lower {
                return Ok(v);
            }
            let mut wrap = |x: Value| self.heap.alloc(Obj::Array(VecDeque::from([x])));
            return Ok(match v {
                Value::Tuple(items) => Value::Tuple(items.iter().cloned().map(&mut wrap).collect()),
                x => wrap(x),
            });
        }

        let ctx_key: CtxKey = (tid.context_name(), tf.period());
        let id: CallId = (key, ctx_key);
        if !self.req.calls.contains_key(&id) {
            if self.req.calls.len() >= MAX_CALLS {
                return fail(
                    format!(
                        "Too many 'request.*' calls: a script can make at most {MAX_CALLS} \
                         unique requests"
                    ),
                    span,
                );
            }
            self.req.calls.insert(id.clone(), Call::default());
        }
        let data_key: DataKey = (tid.symbol.clone(), tf.period());
        self.req.need(&data_key, tf.seconds() < ctf.seconds(), calc);
        if self.req.probing || matches!(self.req.mode, Mode::Discover) {
            if r.nested {
                self.discover_nested(id.0, &tid, tf);
            }
            return Ok(na_shape(self.heap, r));
        }

        let info = info_for(self.req, host, &tid.symbol);
        let Requests {
            data,
            contexts,
            calls,
            needed,
            missing,
            sel_now,
            infos,
            ..
        } = &mut *self.req;
        let Some(series) = data.get(&data_key) else {
            if let Some(n) = needed.get(&data_key) {
                missing.insert(data_key.clone(), n.clone());
            }
            return fail(
                format!(
                    "{name}: data for {} ({}) is not loaded",
                    data_key.0, data_key.1
                ),
                span,
            );
        };
        if let Some(e) = &series.error {
            if ignore_symbol {
                return Ok(na_shape(self.heap, r));
            }
            return fail(format!("{name}: {}: {e}", data_key.0), span);
        }
        if let Some(c) = &currency
            && c != "NONE"
            && *c != info.currency
        {
            return fail(currency_error(name, c, &info.currency), span);
        }
        let (key, ctx_key) = &id;
        // With nested requests a context depends on every series.
        let version = if self.prog.nested_requests {
            data.values().map(|s| s.version).sum()
        } else {
            series.version
        };
        let stale = contexts
            .get(ctx_key)
            .is_none_or(|c| c.data_version != version || !c.wanted().contains(key));
        if stale {
            let mut wanted: Vec<_> = calls
                .keys()
                .filter(|(_, c)| c == ctx_key)
                .map(|(k, _)| k.clone())
                .collect();
            wanted.sort();
            let start = calc.map_or(0, |n| series.bars.len().saturating_sub(n));
            let mut ctx = Context::new(self.prog, host, self.limits, info, &tid, tf, wanted, start);
            ctx.data_version = version;
            contexts.insert(ctx_key.clone(), ctx);
        }
        let Some(ctx) = contexts.get_mut(ctx_key) else {
            return Ok(Value::Na);
        };
        if self.prog.nested_requests {
            ctx.share(data, infos);
        }
        ctx.sync(series);
        if let Some(e) = &ctx.error {
            let inner: Vec<DataRequest> = ctx.rt.req_state().missing.values().cloned().collect();
            if !inner.is_empty() {
                // A nested request found a new series: ask for it and start this
                // context again when it is there.
                let message = e.message.clone();
                contexts.remove(ctx_key);
                for k in self.req.need_nested(inner, ctf) {
                    if let Some(n) = self.req.needed.get(&k) {
                        self.req.missing.insert(k, n.clone());
                    }
                }
                return fail(message, span);
            }
            return fail(
                format!(
                    "{name}: error in the requested context {} ({}), requested bar {}: {}",
                    data_key.0, data_key.1, e.bar_index, e.message
                ),
                span,
            );
        }
        let Some(pos) = ctx.wanted().iter().position(|k| k == key) else {
            return Ok(na_shape(self.heap, r));
        };
        let open = self.bar.time;
        let close = align::bar_close(open, ctf, &host.syminfo);
        // The same predicate as `barstate.isrealtime` (`SpecCtx::is_realtime`).
        let last_index = self.chart.last_bar_index.unwrap_or(-1).max(self.bar_index);
        let realtime =
            self.realtime || (self.chart.last_bar_realtime && self.bar_index >= last_index);
        let pick = Pick {
            open,
            close,
            lookahead,
            realtime,
        };
        if r.lower {
            let rows = intrabars(ctx, pick);
            let n = r.arity.unwrap_or(1) as usize;
            let mut cols: Vec<VecDeque<Value>> = vec![VecDeque::new(); n];
            for row in rows {
                match (row.values.get(pos).and_then(Option::as_ref), r.arity) {
                    (Some(Detached::Tuple(items)), Some(_)) => {
                        for (col, d) in cols.iter_mut().zip(items) {
                            col.push_back(attach(self.heap, d));
                        }
                    }
                    (Some(d), None) => cols[0].push_back(attach(self.heap, d)),
                    _ => cols.iter_mut().for_each(|c| c.push_back(Value::Na)),
                }
            }
            let mut arrays: Vec<Value> = cols
                .into_iter()
                .map(|c| self.heap.alloc(Obj::Array(c)))
                .collect();
            return Ok(match r.arity {
                Some(_) => Value::Tuple(arrays.into()),
                None => arrays.pop().unwrap_or(Value::Na),
            });
        }
        let sel = select(ctx, pick);
        let idx = sel.map(|s| s.0);
        let found = sel.and_then(|(_, row)| row.values.get(pos).cloned().flatten());
        let prev = calls.get(&id).and_then(|c| c.prev_sel);
        sel_now.push((id, idx));
        if gaps_on && idx == prev {
            return Ok(na_shape(self.heap, r));
        }
        Ok(match found {
            Some(d) => attach(self.heap, &d),
            None => na_shape(self.heap, r),
        })
    }

    /// Dry run of a requested context on one bar, to find the series that the
    /// requests nested in call `key` need.
    fn discover_nested(&mut self, key: CallKey, tid: &TickerId, tf: Tf) {
        let host = HostContext {
            syminfo: info_for(self.req, self.host, &tid.symbol),
            timeframe: tf.period(),
            inputs: self.host.inputs.clone(),
        };
        let mut probe = Runtime::new_shadow(self.prog.clone(), host, self.limits.clone());
        probe.req.mode = Mode::Shadow(Shadow {
            wanted: vec![key],
            captured: Vec::new(),
        });
        probe.req.probing = true;
        probe.req.infos = self.req.infos.clone();
        // The values are not real, so an error on this bar means nothing.
        let _ = probe.update(&self.bar, true);
        let inner = probe.req.needed.into_values().collect();
        self.req.need_nested(inner, chart_tf(self.host));
    }
}

fn currency_error(name: &str, wanted: &str, have: &str) -> String {
    format!(
        "{name}: currency conversion is not supported yet (the requested symbol is quoted in \
         '{have}', the script asks for '{wanted}'); remove the 'currency' argument"
    )
}

impl Runtime {
    /// A runtime for a requested context (no strategy simulation).
    pub(crate) fn new_shadow(program: Program, host: HostContext, limits: Limits) -> Runtime {
        let mut rt = Runtime::new(program, host, limits);
        rt.strategy = None;
        rt
    }

    pub(crate) fn req_state(&self) -> &Requests {
        &self.req
    }

    pub(crate) fn req_state_mut(&mut self) -> &mut Requests {
        &mut self.req
    }

    /// The series the script's `request.security` / `security_lower_tf`
    /// calls need. The first call does a dry run of the script on one bar to
    /// find them; requests that only show up on some bars (inside an `if`, or
    /// with a symbol or timeframe that changes) are added while running, see
    /// [`Runtime::missing_requests`]. Requests of the chart's own symbol and
    /// timeframe are evaluated directly and need no data.
    pub fn requests(&mut self) -> Vec<DataRequest> {
        if !self.req.discovered && !self.req.is_shadow() {
            self.req.discovered = true;
            let mut probe = Runtime::new(self.prog.clone(), self.host.clone(), self.limits.clone());
            probe.chart = self.chart.clone();
            probe.strategy = None;
            probe.req.mode = Mode::Discover;
            let t = self.chart.last_bar_time.or(self.chart.now).unwrap_or(0);
            let bar = Bar {
                time: t,
                open: 1.0,
                high: 1.0,
                low: 1.0,
                close: 1.0,
                volume: 1.0,
            };
            let _ = probe.update(&bar, true);
            for (k, c) in probe.req.calls {
                self.req.calls.entry(k).or_insert(c);
            }
            for (k, n) in probe.req.needed {
                self.req.need(&k, n.lower, n.calc_bars_count);
            }
        }
        self.req.needed.values().cloned().collect()
    }

    /// Series that a `request.*` call needed while they were not loaded (the
    /// update then failed with "data for … is not loaded"). Load them, then
    /// run the script again.
    pub fn missing_requests(&self) -> Vec<DataRequest> {
        self.req
            .missing
            .iter()
            .filter(|(k, _)| !self.req.data.contains_key(*k))
            .map(|(_, r)| r.clone())
            .collect()
    }

    /// Sets all bars of a requested series (oldest first; duplicates by time
    /// are dropped). With `last_forming`, the last bar is still forming.
    /// Replacing the bars restarts the contexts that use them, so call it
    /// before the run (or before re-running from the first chart bar).
    /// Returns `false` for an invalid timeframe.
    pub fn set_request_bars(
        &mut self,
        symbol: &str,
        timeframe: &str,
        bars: &[Bar],
        last_forming: bool,
    ) -> bool {
        let Some(tf) = norm_tf(timeframe) else {
            return false;
        };
        let key = (norm_symbol(symbol), tf);
        self.req.missing.remove(&key);
        self.req
            .data
            .entry(key)
            .or_default()
            .set(bars, last_forming);
        true
    }

    /// A live update of a requested series, with the same rules as
    /// [`Runtime::update`]: the same `time` replaces the forming bar, a newer
    /// bar confirms it, older updates are ignored. Push it before the chart
    /// update that should see it. Returns `false` for an invalid timeframe.
    pub fn update_request_bar(
        &mut self,
        symbol: &str,
        timeframe: &str,
        bar: &Bar,
        confirmed: bool,
    ) -> bool {
        let Some(tf) = norm_tf(timeframe) else {
            return false;
        };
        let key = (norm_symbol(symbol), tf);
        self.req
            .data
            .entry(key)
            .or_default()
            .update(*bar, confirmed);
        true
    }

    /// Marks a requested series as unavailable (unknown symbol, no data
    /// provider for it, …). Calls that need it fail with `message` unless
    /// they pass `ignore_invalid_symbol = true` (then they return `na`).
    pub fn set_request_error(&mut self, symbol: &str, timeframe: &str, message: &str) -> bool {
        let Some(tf) = norm_tf(timeframe) else {
            return false;
        };
        let key = (norm_symbol(symbol), tf);
        self.req.missing.remove(&key);
        let s = self.req.data.entry(key).or_default();
        s.error = Some(message.to_owned());
        s.version += 1;
        true
    }

    /// `syminfo.*` of a requested symbol as seen inside its context (session
    /// and time zone also decide when its bars close). Without it the chart's
    /// symbol info is used with the prefix and ticker replaced. Set it before
    /// the run.
    pub fn set_request_symbol_info(&mut self, symbol: &str, info: SymInfo) {
        self.req.infos.insert(norm_symbol(symbol), info);
    }
}
