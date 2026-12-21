//! Default values of user-defined type fields that are built-in variables
//! (`int loc = bar_index`): read each time `T.new()` creates an object, in
//! the bar that creates it. Scripts run over synthetic bars where
//! `close = bar_index + 1` and `time = T0 + bar_index * 1h`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use candela_model::Bar;
use candela_pine::{HostContext, Limits, Runtime, ScriptOutput, compile};

const T0: i64 = 1_704_067_200_000;
const H: i64 = 3_600_000;

fn bars(n: usize) -> Vec<Bar> {
    (0..n)
        .map(|i| {
            let c = (i + 1) as f64;
            Bar {
                time: T0 + i as i64 * H,
                open: c - 0.5,
                high: c + 1.0,
                low: c - 1.0,
                close: c,
                volume: 100.0,
            }
        })
        .collect()
}

fn script(body: &str) -> String {
    format!("//@version=6\nindicator(\"t\")\n{body}\n")
}

fn runtime(body: &str) -> Runtime {
    let src = script(body);
    let prog = compile(&src).unwrap_or_else(|d| panic!("compile failed: {d:#?}\n{src}"));
    Runtime::new(prog, HostContext::default(), Limits::default())
}

fn values(o: &ScriptOutput) -> Vec<f64> {
    o.plots.iter().map(|p| p.values[0]).collect()
}

/// Every plot's value on every bar.
fn run(body: &str, n: usize) -> Vec<Vec<f64>> {
    let outs = runtime(body).run_history(&bars(n)).unwrap();
    (0..outs[0].plots.len())
        .map(|p| outs.iter().map(|o| o.plots[p].values[0]).collect())
        .collect()
}

fn last(body: &str, n: usize) -> Vec<f64> {
    run(body, n).into_iter().map(|v| v[n - 1]).collect()
}

fn assert_vals(got: &[f64], want: &[f64]) {
    assert_eq!(got.len(), want.len(), "{got:?} vs {want:?}");
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        let ok = (g.is_nan() && w.is_nan()) || (g - w).abs() < 1e-9;
        assert!(ok, "value {i}: got {g}, want {w} (all: {got:?})");
    }
}

fn has_error(body: &str, needle: &str) {
    let errs: Vec<String> = match compile(&script(body)) {
        Ok(_) => panic!("expected a compile error:\n{body}"),
        Err(d) => d.into_iter().map(|d| d.message).collect(),
    };
    assert!(
        errs.iter().any(|m| m.contains(needle)),
        "no error containing {needle:?} in {errs:?}"
    );
}

const OB: &str = "type ob
    float top = na
    float btm = na
    int   loc = bar_index
    bool  breaker = false
    int   t = time
    float c = close
";

#[test]
fn the_reported_script_compiles_and_reads_the_creating_bar() {
    let p = run(
        &format!(
            "{OB}o = ob.new(high, low)\nplot(o.loc)\nplot(o.t)\nplot(o.c)\nplot(o.breaker ? 1 : 0)\nplot(o.top)"
        ),
        4,
    );
    assert_vals(&p[0], &[0., 1., 2., 3.]);
    assert_vals(
        &p[1],
        &[
            T0 as f64,
            (T0 + H) as f64,
            (T0 + 2 * H) as f64,
            (T0 + 3 * H) as f64,
        ],
    );
    assert_vals(&p[2], &[1., 2., 3., 4.]);
    assert_vals(&p[3], &[0., 0., 0., 0.]);
    assert_vals(&p[4], &[2., 3., 4., 5.]);
}

#[test]
fn objects_created_on_different_bars_keep_their_own_values() {
    let v = last(
        &format!(
            "{OB}var a = array.new<ob>()
if bar_index % 2 == 0
    a.push(ob.new())
var first = ob.new()
plot(a.size())
plot(a.get(0).loc)
plot(a.size() > 1 ? a.get(1).loc : na)
plot(a.last().c)
plot(first.loc)
plot(first.t == time[5] ? 1 : 0)"
        ),
        6,
    );
    assert_vals(&v, &[3., 0., 2., 5., 0., 1.]);
}

#[test]
fn explicit_arguments_override_the_default() {
    let v = last(
        &format!(
            "{OB}a = ob.new(loc = 42)\nb = ob.new(1, 2, 7, true, 9, 10)\nplot(a.loc)\nplot(a.c)\nplot(b.loc)\nplot(b.t)\nplot(b.c)"
        ),
        3,
    );
    assert_vals(&v, &[42., 3., 7., 9., 10.]);
}

#[test]
fn int_variables_fill_float_fields_and_other_builtins_work() {
    let v = last(
        "type P
    float f = bar_index
    string s = syminfo.ticker
    color col = color.red
    float pi = math.pi
    bool last = barstate.islast
    float h = hl2
p = P.new()
plot(p.f)
plot(str.length(p.s) >= 0 ? 1 : 0)
plot(p.col == color.red ? 1 : 0)
plot(p.pi)
plot(p.last ? 1 : 0)
plot(p.h)",
        5,
    );
    assert_vals(&v, &[4., 1., 1., std::f64::consts::PI, 1., 5.]);
}

#[test]
fn defaults_are_read_in_functions_methods_and_loops() {
    let v = last(
        &format!(
            "{OB}make() => ob.new()
method spawn(ob self) => ob.new(self.top)
f(int n) =>
    a = array.new<ob>()
    for i = 0 to n - 1
        a.push(ob.new())
    a
o = make()
s = o.spawn()
arr = f(3)
plot(o.loc)
plot(s.loc)
plot(s.c)
plot(arr.size())
plot(arr.get(2).loc)"
        ),
        4,
    );
    assert_vals(&v, &[3., 3., 4., 3., 3.]);
}

#[test]
fn copy_keeps_the_values_from_the_creating_bar() {
    let v = last(
        &format!(
            "{OB}var o = ob.new()\nc = o.copy()\nd = ob.copy(o)\nplot(c.loc)\nplot(c.c)\nplot(d.t == time[3] ? 1 : 0)"
        ),
        4,
    );
    assert_vals(&v, &[0., 1., 1.]);
}

#[test]
fn stateful_builtin_variables_keep_state_per_call_site() {
    // `ta.obv` as a default: each `T.new` site runs its own state, as any
    // `ta.*` call written there would.
    let v = last(
        "type V
    float obv = ta.obv
a = V.new()
b = V.new()
plot(a.obv)
plot(b.obv)
plot(ta.obv)",
        4,
    );
    assert_vals(&v, &[300., 300., 300.]);
}

#[test]
fn realtime_ticks_read_the_tick_and_roll_back() {
    let body = format!(
        "{OB}var a = array.new<ob>()\na.push(ob.new())\nplot(a.size())\nplot(a.last().c)\nplot(a.last().loc)"
    );
    let all = bars(4);
    let mut rt = runtime(&body);
    for b in &all[..3] {
        rt.update(b, true).unwrap();
    }
    let mut tick = all[3];
    tick.close = 3.75;
    let t1 = rt.update(&tick, false).unwrap();
    let t2 = rt.update(&tick, false).unwrap();
    assert_eq!(values(&t1), values(&t2), "ticks must roll back");
    assert_vals(&values(&t2), &[4., 3.75, 3.]);
    let fin = rt.update(&all[3], true).unwrap();
    assert_vals(&values(&fin), &[4., 4., 3.]);
}

#[test]
fn only_literals_and_builtin_variables_are_allowed() {
    let rule = "use a literal or a built-in variable";
    has_error(
        "type P\n    float x = ta.sma(close, 3)\nplot(0)",
        "The default value of field 'x' cannot be the result of a function call",
    );
    has_error(
        "f() => 1\ntype P\n    int x = f()\nplot(0)",
        "cannot be the result of a function call",
    );
    has_error(
        "type P\n    int x = input.int(3)\nplot(0)",
        "cannot be the result of a function call",
    );
    has_error("len = 3\ntype P\n    int x = len\nplot(0)", rule);
    has_error(
        "type P\n    float x = close[1]\nplot(0)",
        "cannot be an expression",
    );
    has_error("type P\n    float x = high - low\nplot(0)", rule);
    has_error(
        "type P\n    int x = close\nplot(0)",
        "The default value of field 'x' has type 'float' but the field is 'int'",
    );
    has_error(
        "type P\n    float x = strategy.position_size\nplot(0)",
        "strategy",
    );
}
