//! Pure alert evaluation: conditions over bar updates and the trigger
//! frequency. No I/O; the runner (`runner.rs`) feeds live bars and records
//! what fires.
//!
//! Every evaluator sees the alert timeframe's bar updates in time order:
//! forming updates (`closed = false`, one per trade) and the final update of
//! each bar (`closed = true`). Like the Pine runtime, a bar that never got a
//! final update is confirmed with its last values when a newer bar arrives,
//! and updates of bars older than the last one seen are ignored (late
//! provider data).

use std::collections::VecDeque;

use candela_model::Bar;
use candela_pine::{
    AlertPlaceholders, HostContext, Limits, Runtime, RuntimeError, ScriptOutput,
    format_alert_message,
};

use super::model::{AlertCondition, Frequency, PineSpec, PineTrigger};

/// "At most once per minute".
pub const MINUTE_MS: i64 = 60_000;

/// What an alert reports when it fires.
#[derive(Debug, Clone, PartialEq)]
pub struct Fire {
    /// The bar it fired on (as of that update).
    pub bar: Bar,
    /// The notification body.
    pub message: String,
    /// `true` for `once` alerts: the alert is done.
    pub last: bool,
}

/// Applies the user's [`Frequency`] to a condition that holds.
#[derive(Debug, Clone)]
pub struct Gate {
    freq: Frequency,
    /// Bar time of the last fire.
    last_bar: Option<i64>,
    /// Wall time of the last fire (ms).
    last_time: Option<i64>,
    done: bool,
}

impl Gate {
    /// A gate that remembers the last fire (bar open time and wall time), so
    /// a restart does not fire twice on the same bar or within a minute.
    pub fn new(freq: Frequency, last: Option<(i64, i64)>) -> Self {
        Self {
            freq,
            last_bar: last.map(|l| l.0),
            last_time: last.map(|l| l.1),
            done: false,
        }
    }

    /// Whether an update where the condition holds fires.
    pub fn admit(&mut self, bar_time: i64, closed: bool, now: i64) -> bool {
        if self.done {
            return false;
        }
        let ok = match self.freq {
            Frequency::Once => true,
            Frequency::OncePerBar => self.last_bar != Some(bar_time),
            Frequency::OncePerBarClose => closed && self.last_bar != Some(bar_time),
            Frequency::OncePerMinute => self.last_time.is_none_or(|t| now - t >= MINUTE_MS),
        };
        if ok {
            self.last_bar = Some(bar_time);
            self.last_time = Some(now);
            self.done = self.freq == Frequency::Once;
        }
        ok
    }

    pub fn is_done(&self) -> bool {
        self.done
    }
}

/// Tracks the bar order shared by both evaluators: the last confirmed bar
/// and the bar still forming.
#[derive(Debug, Clone, Default)]
struct Order {
    confirmed: Option<i64>,
    pending: Option<Bar>,
}

enum Step {
    /// Too old: ignore.
    Stale,
    /// Evaluate; `Some` is a forming bar that must be confirmed first.
    Go(Option<Bar>),
}

impl Order {
    fn step(&mut self, bar: &Bar) -> Step {
        if self.confirmed.is_some_and(|t| bar.time <= t) {
            return Step::Stale;
        }
        match self.pending {
            Some(p) if bar.time < p.time => Step::Stale,
            Some(p) if bar.time > p.time => {
                self.pending = None;
                Step::Go(Some(p))
            }
            _ => {
                self.pending = None;
                Step::Go(None)
            }
        }
    }

    fn done(&mut self, bar: &Bar, closed: bool) {
        if closed {
            self.confirmed = Some(bar.time);
        } else {
            self.pending = Some(*bar);
        }
    }
}

// ---- Price conditions ----

/// Evaluates a price condition on the `close` of each update against the
/// closes of the previous (confirmed) bars.
#[derive(Debug, Clone)]
pub struct PriceEval {
    cond: AlertCondition,
    /// Confirmed closes, newest last; at most `cap`.
    closes: VecDeque<f64>,
    cap: usize,
    order: Order,
}

impl PriceEval {
    pub fn new(cond: AlertCondition) -> Self {
        let cap = cond.bars_needed();
        Self {
            cond,
            closes: VecDeque::with_capacity(cap + 1),
            cap,
            order: Order::default(),
        }
    }

    fn commit(&mut self, close: f64) {
        self.closes.push_back(close);
        while self.closes.len() > self.cap {
            self.closes.pop_front();
        }
    }

    /// Loads history (oldest first): every bar but the last is confirmed;
    /// the last one may still be forming. Nothing fires.
    pub fn warm(&mut self, bars: &[Bar]) {
        let Some((last, closed)) = bars.split_last() else {
            return;
        };
        for bar in closed {
            if self.order.confirmed.is_none_or(|t| bar.time > t) {
                self.commit(bar.close);
                self.order.confirmed = Some(bar.time);
            }
        }
        if let Step::Go(_) = self.order.step(last) {
            self.order.done(last, false);
        }
    }

    /// Evaluates one update. `None` = ignored (an older bar).
    pub fn update(&mut self, bar: &Bar, closed: bool) -> Option<bool> {
        match self.order.step(bar) {
            Step::Stale => return None,
            Step::Go(Some(prev)) => {
                self.commit(prev.close);
                self.order.confirmed = Some(prev.time);
            }
            Step::Go(None) => {}
        }
        let holds = self.holds(bar.close);
        if closed {
            self.commit(bar.close);
        }
        self.order.done(bar, closed);
        Some(holds)
    }

    /// The condition with `close` as the current price.
    fn holds(&self, c: f64) -> bool {
        let prev = self.closes.back().copied();
        let inside = |x: f64, lower: f64, upper: f64| lower <= x && x <= upper;
        match self.cond {
            AlertCondition::Crossing { value } => {
                prev.is_some_and(|p| (c > value && p <= value) || (c < value && p >= value))
            }
            AlertCondition::CrossingUp { value } => prev.is_some_and(|p| c > value && p <= value),
            AlertCondition::CrossingDown { value } => prev.is_some_and(|p| c < value && p >= value),
            AlertCondition::GreaterThan { value } => c > value,
            AlertCondition::LessThan { value } => c < value,
            AlertCondition::EnteringChannel { lower, upper } => {
                prev.is_some_and(|p| inside(c, lower, upper) && !inside(p, lower, upper))
            }
            AlertCondition::ExitingChannel { lower, upper } => {
                prev.is_some_and(|p| !inside(c, lower, upper) && inside(p, lower, upper))
            }
            AlertCondition::MovingUp { percent, bars } => self
                .base(bars)
                .is_some_and(|b| (c - b) / b * 100.0 >= percent),
            AlertCondition::MovingDown { percent, bars } => self
                .base(bars)
                .is_some_and(|b| (b - c) / b * 100.0 >= percent),
            AlertCondition::Pine { .. } => false,
        }
    }

    /// The close `bars` bars before the current one (`close[bars]`), if
    /// known and positive.
    fn base(&self, bars: u32) -> Option<f64> {
        let n = bars as usize;
        let len = self.closes.len();
        (n >= 1 && len >= n)
            .then(|| self.closes[len - n])
            .filter(|b| *b > 0.0 && b.is_finite())
    }
}

// ---- Pine ----

/// Runs a Pine script and reports its alertcondition / alert() signals.
pub struct PineEval {
    rt: Runtime,
    trigger: PineTrigger,
    /// Message template for `alertcondition` triggers.
    template: String,
    order: Order,
}

impl std::fmt::Debug for PineEval {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PineEval")
            .field("trigger", &self.trigger)
            .finish_non_exhaustive()
    }
}

impl PineEval {
    /// `message` is the alert's message; empty uses the alertcondition's
    /// message, then its title.
    pub fn new(spec: PineSpec, mut host: HostContext, limits: Limits, message: &str) -> Self {
        host.inputs = spec.inputs;
        let template = match spec.trigger {
            PineTrigger::AlertCondition { id } if message.is_empty() => spec
                .program
                .info()
                .alert_conditions
                .iter()
                .find(|a| a.id == id)
                .map(|a| {
                    if a.message.is_empty() {
                        a.title.clone()
                    } else {
                        a.message.clone()
                    }
                })
                .unwrap_or_default(),
            _ => message.to_owned(),
        };
        let mut rt = Runtime::new(spec.program, host, limits);
        let start = std::time::Instant::now();
        rt.set_clock(Box::new(move || start.elapsed().as_secs_f64() * 1000.0));
        Self {
            rt,
            trigger: spec.trigger,
            template,
            order: Order::default(),
        }
    }

    /// Runs history (oldest first): every bar but the last as confirmed,
    /// the last one as forming. Nothing fires.
    ///
    /// The script sees the dataset like on a chart: `last_bar_index` /
    /// `last_bar_time` are the forming bar, the bar before it is
    /// `barstate.islastconfirmedhistory`, the forming bar and every later one
    /// are realtime bars (the first unconfirmed update starts realtime), and
    /// `timenow` is `now`.
    pub fn warm(&mut self, bars: &[Bar], now: i64) -> Result<(), RuntimeError> {
        let Some((last, closed)) = bars.split_last() else {
            return Ok(());
        };
        let fresh = bars
            .iter()
            .filter(|b| self.order.confirmed.is_none_or(|t| b.time > t))
            .count() as i64;
        let mut chart = self.rt.chart_context().clone();
        chart.last_bar_index = Some(self.rt.bar_count() + fresh - 1);
        chart.last_bar_time = Some(last.time);
        chart.last_bar_realtime = true;
        chart.now = Some(now);
        self.rt.set_chart_context(chart);
        for bar in closed {
            if self.order.confirmed.is_none_or(|t| bar.time > t) {
                self.rt.update(bar, true)?;
                self.order.confirmed = Some(bar.time);
            }
        }
        if let Step::Go(_) = self.order.step(last) {
            self.rt.update(last, false)?;
            self.order.done(last, false);
        }
        Ok(())
    }

    /// Runs one update. `Ok(None)` = ignored (an older bar); otherwise the
    /// message if the trigger fired on this update.
    pub fn update(
        &mut self,
        bar: &Bar,
        closed: bool,
        now: i64,
    ) -> Result<Option<Option<String>>, RuntimeError> {
        if let Step::Stale = self.order.step(bar) {
            return Ok(None);
        }
        let mut chart = self.rt.chart_context().clone();
        chart.now = Some(now);
        self.rt.set_chart_context(chart);
        // A forming bar older than `bar` is confirmed by the runtime itself.
        // `last_bar_index` follows the bar being updated by itself.
        let out = self.rt.update(bar, closed)?;
        self.order.done(bar, closed);
        Ok(Some(self.signal(bar, &out, now)))
    }

    /// The script's runtime (`request.*` data goes in here).
    pub fn runtime_mut(&mut self) -> &mut Runtime {
        &mut self.rt
    }

    fn signal(&self, bar: &Bar, out: &ScriptOutput, now: i64) -> Option<String> {
        match self.trigger {
            PineTrigger::AlertCondition { id } => {
                if !out
                    .alert_conditions
                    .get(id as usize)
                    .copied()
                    .unwrap_or(false)
                {
                    return None;
                }
                let values = self.rt.alert_placeholders(bar, out, now);
                Some(format_alert_message(&self.template, &values))
            }
            PineTrigger::AnyAlertCall => {
                if out.alerts.is_empty() {
                    return None;
                }
                let messages: Vec<&str> = out.alerts.iter().map(|a| a.message.as_str()).collect();
                Some(messages.join("\n"))
            }
        }
    }
}

// ---- Evaluator ----

enum Kind {
    Price {
        eval: PriceEval,
        /// Placeholder context for the message template.
        host: Box<HostContext>,
    },
    Pine(Box<PineEval>),
}

/// One alert's condition plus its frequency gate.
pub struct Evaluator {
    kind: Kind,
    gate: Gate,
    /// Message template of a price alert; empty = generated.
    message: String,
    describe: String,
}

impl Evaluator {
    pub fn price(cond: AlertCondition, host: HostContext, message: &str, gate: Gate) -> Self {
        let describe = cond.describe();
        Self {
            kind: Kind::Price {
                eval: PriceEval::new(cond),
                host: Box::new(host),
            },
            gate,
            message: message.to_owned(),
            describe,
        }
    }

    pub fn pine(eval: PineEval, gate: Gate) -> Self {
        Self {
            kind: Kind::Pine(Box::new(eval)),
            gate,
            message: String::new(),
            describe: String::new(),
        }
    }

    /// The Pine runtime; `None` for price alerts.
    pub fn pine_runtime(&mut self) -> Option<&mut Runtime> {
        match &mut self.kind {
            Kind::Pine(p) => Some(p.runtime_mut()),
            Kind::Price { .. } => None,
        }
    }

    /// Whether updates are expensive (run them off the async threads).
    pub fn is_heavy(&self) -> bool {
        matches!(self.kind, Kind::Pine(_))
    }

    /// Closed history bars wanted for warm-up.
    pub fn history_needed(&self, pine_bars: usize) -> usize {
        match &self.kind {
            // The current bar plus enough closed ones.
            Kind::Price { eval, .. } => eval.cap + 1,
            Kind::Pine(_) => pine_bars,
        }
    }

    /// Warms up on history (oldest first, the last bar still forming) at
    /// wall time `now`.
    pub fn warm(&mut self, bars: &[Bar], now: i64) -> Result<(), RuntimeError> {
        match &mut self.kind {
            Kind::Price { eval, .. } => {
                eval.warm(bars);
                Ok(())
            }
            Kind::Pine(p) => p.warm(bars, now),
        }
    }

    /// Evaluates one bar update at wall time `now`.
    pub fn update(
        &mut self,
        bar: &Bar,
        closed: bool,
        now: i64,
    ) -> Result<Option<Fire>, RuntimeError> {
        let message = match &mut self.kind {
            Kind::Price { eval, host } => match eval.update(bar, closed) {
                Some(true) => {
                    let message = if self.message.is_empty() {
                        format!("{} at {}", self.describe, bar.close)
                    } else {
                        format_alert_message(&self.message, &placeholders(host, bar, now))
                    };
                    Some(message)
                }
                _ => None,
            },
            Kind::Pine(p) => p.update(bar, closed, now)?.flatten(),
        };
        let Some(message) = message else {
            return Ok(None);
        };
        if !self.gate.admit(bar.time, closed, now) {
            return Ok(None);
        }
        Ok(Some(Fire {
            bar: *bar,
            message,
            last: self.gate.is_done(),
        }))
    }
}

/// Placeholders for a price alert's message (no plots).
fn placeholders(host: &HostContext, bar: &Bar, now: i64) -> AlertPlaceholders {
    AlertPlaceholders {
        ticker: host.syminfo.ticker.clone(),
        exchange: host.syminfo.prefix.clone(),
        interval: host.timeframe.clone(),
        bar: *bar,
        timenow: now,
        plots: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::float_cmp)]

    use std::collections::BTreeMap;

    use candela_pine::SymInfo;

    use super::*;
    use crate::alerts::model::compile_pine;

    const T0: i64 = 1_700_000_040_000; // a minute boundary
    const M: i64 = 60_000;

    fn bar(i: i64, close: f64) -> Bar {
        Bar {
            time: T0 + i * M,
            open: close,
            high: close,
            low: close,
            close,
            volume: 1.0,
        }
    }

    /// Feeds `(bar index, close, closed)` updates; returns the update
    /// numbers where the condition held.
    fn run(cond: AlertCondition, history: &[f64], updates: &[(i64, f64, bool)]) -> Vec<usize> {
        let mut e = PriceEval::new(cond);
        let hist: Vec<Bar> = history
            .iter()
            .enumerate()
            .map(|(i, c)| bar(i as i64 - history.len() as i64, *c))
            .collect();
        e.warm(&hist);
        updates
            .iter()
            .enumerate()
            .filter(|(_, (i, c, closed))| e.update(&bar(*i, *c), *closed) == Some(true))
            .map(|(n, _)| n)
            .collect()
    }

    #[test]
    fn crossing_up_compares_with_the_previous_close() {
        let cond = AlertCondition::CrossingUp { value: 100.0 };
        // History: closed bar at 99, forming bar (index -1) at 99.5.
        // Bar -1 closes at 99.5; bar 0 ticks 99.8, 100.5 (cross), closes
        // 100.2 (still a cross vs 99.5); bar 1 at 101 (prev 100.2: no cross).
        let hits = run(
            cond,
            &[99.0, 99.5],
            &[
                (-1, 99.5, true),
                (0, 99.8, false),
                (0, 100.5, false),
                (0, 100.2, true),
                (1, 101.0, false),
                (1, 99.0, true),
            ],
        );
        assert_eq!(hits, vec![2, 3]);
    }

    #[test]
    fn crossing_down_and_either_way() {
        let updates = [
            (0, 101.0, true),
            (1, 99.0, true),  // down
            (2, 99.0, true),  // nothing
            (3, 100.0, true), // touches: not a cross (needs > value)
            (4, 100.5, true), // up from 100 (prev <= value)
        ];
        assert_eq!(
            run(AlertCondition::CrossingDown { value: 100.0 }, &[], &updates),
            vec![1]
        );
        assert_eq!(
            run(AlertCondition::Crossing { value: 100.0 }, &[], &updates),
            vec![1, 4]
        );
        assert_eq!(
            run(AlertCondition::CrossingUp { value: 100.0 }, &[], &updates),
            vec![4]
        );
    }

    #[test]
    fn crossing_needs_a_previous_close() {
        // The very first update has nothing to compare with.
        assert!(
            run(
                AlertCondition::Crossing { value: 1.0 },
                &[],
                &[(0, 2.0, false)]
            )
            .is_empty()
        );
    }

    #[test]
    fn greater_and_less_than_hold_on_every_update() {
        let updates = [
            (0, 1.0, false),
            (0, 3.0, false),
            (0, 2.0, true),
            (1, 5.0, false),
        ];
        assert_eq!(
            run(AlertCondition::GreaterThan { value: 2.0 }, &[], &updates),
            vec![1, 3]
        );
        assert_eq!(
            run(AlertCondition::LessThan { value: 2.0 }, &[], &updates),
            vec![0]
        );
    }

    #[test]
    fn channels() {
        let (lower, upper) = (10.0, 20.0);
        let updates = [
            (0, 9.0, true),
            (1, 10.0, true),  // enters (bounds are inside)
            (2, 15.0, true),  // inside, was inside
            (3, 20.5, true),  // exits
            (4, 25.0, true),  // outside, was outside
            (5, 5.0, true),   // jumps over the channel: neither
            (6, 12.0, false), // enters on a tick
        ];
        assert_eq!(
            run(
                AlertCondition::EnteringChannel { lower, upper },
                &[],
                &updates
            ),
            vec![1, 6]
        );
        assert_eq!(
            run(
                AlertCondition::ExitingChannel { lower, upper },
                &[],
                &updates
            ),
            vec![3]
        );
    }

    #[test]
    fn moving_by_percent_within_bars() {
        // close[2] is the close two bars back.
        let history = [100.0, 104.0, 101.0];
        let up = AlertCondition::MovingUp {
            percent: 5.0,
            bars: 2,
        };
        // Bar -1 (101) closes; bar 0: base = close[2] = 104 → needs 109.2.
        let hits = run(
            up.clone(),
            &history,
            &[
                (-1, 101.0, true),
                (0, 109.0, false),
                (0, 109.2, false),
                (0, 106.0, true),
            ],
        );
        assert_eq!(hits, vec![2]);
        // Bar 1: base = close[2] = 101 → 106.05 needed.
        let hits = run(
            up,
            &history,
            &[
                (-1, 101.0, true),
                (0, 106.0, true),
                (1, 106.0, false),
                (1, 106.1, false),
            ],
        );
        assert_eq!(hits, vec![3]);
        let down = AlertCondition::MovingDown {
            percent: 10.0,
            bars: 1,
        };
        let hits = run(
            down,
            &[],
            &[(0, 100.0, true), (1, 90.5, false), (1, 90.0, false)],
        );
        assert_eq!(hits, vec![2]);
        // Not enough history yet.
        let far = AlertCondition::MovingUp {
            percent: 1.0,
            bars: 5,
        };
        assert!(run(far, &[1.0, 1.0], &[(0, 10.0, true)]).is_empty());
    }

    #[test]
    fn unclosed_bars_are_confirmed_by_newer_ones_and_late_updates_ignored() {
        let mut e = PriceEval::new(AlertCondition::CrossingUp { value: 10.0 });
        assert_eq!(e.update(&bar(0, 9.0), false), Some(false));
        // Bar 0 never closes explicitly: bar 1 confirms it at 9.
        assert_eq!(e.update(&bar(1, 11.0), false), Some(true));
        // A late update of bar 0 is ignored.
        assert_eq!(e.update(&bar(0, 12.0), true), None);
        assert_eq!(e.update(&bar(1, 11.0), true), Some(true));
        assert_eq!(e.update(&bar(1, 11.0), true), None); // already closed
        assert_eq!(e.update(&bar(2, 12.0), false), Some(false));
    }

    #[test]
    fn frequencies() {
        // (bar, closed, now)
        let seq = [
            (0, false, 0),
            (0, false, 10_000),
            (0, true, 59_000),
            (1, false, 60_000),
            (1, false, 119_999),
            (1, true, 120_000),
            (2, false, 125_000),
        ];
        let fires = |freq: Frequency, last: Option<(i64, i64)>| -> Vec<usize> {
            let mut g = Gate::new(freq, last);
            seq.iter()
                .enumerate()
                .filter(|(_, (b, closed, now))| g.admit(*b, *closed, *now))
                .map(|(n, _)| n)
                .collect()
        };
        assert_eq!(fires(Frequency::Once, None), vec![0]);
        assert_eq!(fires(Frequency::OncePerBar, None), vec![0, 3, 6]);
        assert_eq!(fires(Frequency::OncePerBarClose, None), vec![2, 5]);
        assert_eq!(fires(Frequency::OncePerMinute, None), vec![0, 3, 5]);
        // Restored after a restart: bar 0 fired at 5 s.
        assert_eq!(fires(Frequency::OncePerBar, Some((0, 5_000))), vec![3, 6]);
        assert_eq!(fires(Frequency::OncePerBarClose, Some((0, 5_000))), vec![5]);
        // A minute after 5 s.
        assert_eq!(fires(Frequency::OncePerMinute, Some((0, 5_000))), vec![4]);
    }

    fn host() -> HostContext {
        HostContext {
            syminfo: SymInfo {
                ticker: "BTCUSDT".into(),
                prefix: "BINANCE".into(),
                ..SymInfo::default()
            },
            timeframe: "1".into(),
            inputs: BTreeMap::new(),
        }
    }

    #[test]
    fn price_evaluator_messages_and_once() {
        let gate = Gate::new(Frequency::Once, None);
        let mut e = Evaluator::price(
            AlertCondition::GreaterThan { value: 5.0 },
            host(),
            "{{ticker}} on {{interval}} at {{close}}",
            gate,
        );
        assert_eq!(e.update(&bar(0, 4.0), false, 0).unwrap(), None);
        let fire = e.update(&bar(0, 6.5), false, 1).unwrap().unwrap();
        assert_eq!(fire.message, "BTCUSDT on 1 at 6.5");
        assert!(fire.last);
        assert_eq!(e.update(&bar(0, 7.0), false, 2).unwrap(), None);

        let mut e = Evaluator::price(
            AlertCondition::CrossingUp { value: 5.0 },
            host(),
            "",
            Gate::new(Frequency::OncePerBar, None),
        );
        e.update(&bar(0, 4.0), true, 0).unwrap();
        let fire = e.update(&bar(1, 5.25), false, 0).unwrap().unwrap();
        assert_eq!(fire.message, "Crossing Up 5 at 5.25");
        assert!(!fire.last);
    }

    fn pine(src: &str, trigger: PineTrigger, freq: Frequency, message: &str) -> Evaluator {
        let spec = compile_pine(src, &BTreeMap::new(), &trigger, &BTreeMap::new()).unwrap();
        let eval = PineEval::new(spec, host(), Limits::default(), message);
        Evaluator::pine(eval, Gate::new(freq, None))
    }

    const CROSS: &str = "//@version=6
indicator(\"cross\")
fast = ta.sma(close, 2)
slow = ta.sma(close, 3)
plot(fast, \"fast\")
alertcondition(ta.crossover(fast, slow), \"Golden\", \"{{ticker}} fast {{plot(\\\"fast\\\")}} crossed at {{close}}\")
";

    #[test]
    fn pine_alertcondition_on_recorded_bars() {
        // Closes: falling, then rising. The 2-bar SMA crosses the 3-bar SMA
        // up when the rise starts (bar 4: fast 9.5 > slow 9.33; bar 3: 8.5 < 9).
        let closes = [12.0, 11.0, 10.0, 9.0, 8.0, 11.0, 12.0, 13.0];
        let bars: Vec<Bar> = closes
            .iter()
            .enumerate()
            .map(|(i, c)| bar(i as i64, *c))
            .collect();
        let mut e = pine(
            CROSS,
            PineTrigger::AlertCondition { id: 0 },
            Frequency::OncePerBarClose,
            "",
        );
        // Warm on the first five (bar 4 still forming), then go live.
        e.warm(&bars[..5], 0).unwrap();
        let mut fired = Vec::new();
        for (i, b) in bars.iter().enumerate().skip(4) {
            // A tick first (provisional), then the close.
            if let Some(f) = e
                .update(
                    &Bar {
                        close: b.close - 0.5,
                        ..*b
                    },
                    false,
                    0,
                )
                .unwrap()
            {
                fired.push((i, false, f.message));
            }
            if let Some(f) = e.update(b, true, 0).unwrap() {
                fired.push((i, true, f.message));
            }
        }
        // fast/slow at bar 5: (8+11)/2 = 9.5 vs (9+8+11)/3 = 9.33 → cross up at the close.
        assert_eq!(
            fired,
            vec![(5, true, "BTCUSDT fast 9.5 crossed at 11".to_owned())]
        );
    }

    #[test]
    fn pine_alertcondition_frequencies_on_ticks() {
        let src = "//@version=6\nindicator(\"x\")\nalertcondition(close > 10, \"Above\")\n";
        let feed = |freq| {
            let mut e = pine(src, PineTrigger::AlertCondition { id: 0 }, freq, "");
            let ups = [
                (0, 11.0, false, 0),
                (0, 12.0, false, 1_000),
                (0, 9.0, true, 2_000),
                (1, 11.0, false, 70_000),
                (1, 11.0, true, 80_000),
            ];
            ups.iter()
                .enumerate()
                .filter_map(|(n, (i, c, closed, now))| {
                    e.update(&bar(*i, *c), *closed, *now)
                        .unwrap()
                        .map(|f| (n, f.message))
                })
                .collect::<Vec<_>>()
        };
        let above = |n: usize| (n, "Above".to_owned());
        assert_eq!(feed(Frequency::Once), vec![above(0)]);
        assert_eq!(feed(Frequency::OncePerBar), vec![above(0), above(3)]);
        assert_eq!(feed(Frequency::OncePerBarClose), vec![above(4)]);
        assert_eq!(feed(Frequency::OncePerMinute), vec![above(0), above(3)]);
    }

    #[test]
    fn pine_alert_calls() {
        let src = "//@version=6
indicator(\"x\")
if close > 10
    alert(\"tick \" + str.tostring(close), alert.freq_all)
if close > 20
    alert(\"close \" + str.tostring(close), alert.freq_once_per_bar_close)
";
        let mut e = pine(src, PineTrigger::AnyAlertCall, Frequency::OncePerMinute, "");
        let f = e.update(&bar(0, 11.0), false, 0).unwrap().unwrap();
        assert_eq!(f.message, "tick 11");
        // Within the minute: throttled.
        assert_eq!(e.update(&bar(0, 12.0), false, 30_000).unwrap(), None);
        // Bar close: both calls report; messages are joined.
        let f = e.update(&bar(0, 25.0), true, 61_000).unwrap().unwrap();
        assert_eq!(f.message, "tick 25\nclose 25");
    }

    /// Realtime semantics in the alerts runner: `varip` counts every tick,
    /// `var` rolls back, the barstate flags and `timenow` follow the live
    /// feed, and a restart (a new evaluator warmed on the same history)
    /// starts `varip` over from the history count.
    #[test]
    fn pine_realtime_ticks_varip_and_barstate() {
        let src = "//@version=6
indicator(\"rt\")
varip int ticks = 0
ticks += 1
var int bars = 0
bars += 1
var int lch = -1
if barstate.islastconfirmedhistory
    lch := bar_index
alert(str.format(\"{0} {1} rt={2} new={3} conf={4} lch={5} last={6} now={7}\", ticks, bars,
     barstate.isrealtime, barstate.isnew, barstate.isconfirmed, lch, barstate.islast,
     timenow), alert.freq_all)
";
        let make = || pine(src, PineTrigger::AnyAlertCall, Frequency::OncePerMinute, "");
        let history: Vec<Bar> = (0..5).map(|i| bar(i, 10.0 + i as f64)).collect();
        let mut e = make();
        // Bars 0..3 confirmed, bar 4 forming: 5 executions.
        e.warm(&history, 1).unwrap();
        let now = std::cell::Cell::new(0);
        let step = |e: &mut Evaluator, i: i64, c: f64, closed: bool| {
            now.set(now.get() + 60_000);
            e.update(&bar(i, c), closed, now.get())
                .unwrap()
                .unwrap()
                .message
        };
        assert_eq!(
            step(&mut e, 4, 14.5, false),
            "6 5 rt=true new=false conf=false lch=3 last=true now=60000"
        );
        assert_eq!(
            step(&mut e, 4, 15.0, false),
            "7 5 rt=true new=false conf=false lch=3 last=true now=120000"
        );
        assert_eq!(
            step(&mut e, 4, 15.0, true),
            "8 5 rt=true new=false conf=true lch=3 last=true now=180000"
        );
        assert_eq!(
            step(&mut e, 5, 16.0, false),
            "9 6 rt=true new=true conf=false lch=3 last=true now=240000"
        );
        // Bar 5 never gets its close: bar 6 confirms it (one more execution).
        assert_eq!(
            step(&mut e, 6, 17.0, true),
            "11 7 rt=true new=true conf=true lch=3 last=true now=300000"
        );

        // After a restart the server warms up again: the live ticks are gone,
        // `varip` counts one execution per historical bar.
        let mut restarted = make();
        let mut again = history.clone();
        again.extend([bar(5, 16.0), bar(6, 17.0), bar(7, 18.0)]);
        restarted.warm(&again, 1).unwrap();
        now.set(300_000);
        assert_eq!(
            step(&mut restarted, 7, 18.5, false),
            "9 8 rt=true new=false conf=false lch=6 last=true now=360000"
        );
    }

    #[test]
    fn pine_runtime_errors_surface() {
        let src = "//@version=6\nindicator(\"x\")\nvar n = 0\nwhile true\n    n += 1\nalertcondition(n > 0)\n";
        let spec = compile_pine(
            src,
            &BTreeMap::new(),
            &PineTrigger::AlertCondition { id: 0 },
            &BTreeMap::new(),
        )
        .unwrap();
        let limits = Limits {
            max_loop_iterations: 1_000,
            ..Limits::default()
        };
        let mut e = Evaluator::pine(
            PineEval::new(spec, host(), limits, ""),
            Gate::new(Frequency::OncePerBar, None),
        );
        assert!(e.update(&bar(0, 1.0), false, 0).is_err());
    }
}
