//! Exact-value tests for v6 behaviour that has no golden script of its own:
//! values of `if`/`switch`/loops at the end of functions, `series` lengths of
//! `ta.*`, `na` offsets, `chart.point` fields, number text sizes, pivot
//! levels and gradient fills. Scripts run over synthetic bars where
//! `close = bar_index + 1`, so expected values are computed by hand.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use candela_model::Bar;
use candela_pine::{HostContext, Limits, OutputKind, Runtime, ScriptOutput, compile};

fn bar(i: usize, open: f64, high: f64, low: f64, close: f64) -> Bar {
    Bar {
        time: 1_704_067_200_000 + i as i64 * 3_600_000,
        open,
        high,
        low,
        close,
        volume: 100.0 + i as f64,
    }
}

fn bars(n: usize) -> Vec<Bar> {
    (0..n)
        .map(|i| {
            let c = (i + 1) as f64;
            bar(i, c - 0.5, c + 1.0, c - 1.0, c)
        })
        .collect()
}

/// Irregular prices for comparisons between two ways to compute a value.
fn wavy(n: usize) -> Vec<Bar> {
    (0..n)
        .map(|i| {
            let x = i as f64;
            let c = 100.0 + 9.0 * (x * 0.7).sin() + 4.0 * (x * 2.3).cos() + 0.1 * x;
            let o = 100.0 + 9.0 * (x * 0.7 - 0.7).sin() + 0.1 * x;
            bar(
                i,
                o,
                o.max(c) + 1.0 + (x * 1.3).sin().abs(),
                o.min(c) - 1.5,
                c,
            )
        })
        .collect()
}

fn script(body: &str) -> String {
    format!("//@version=6\nindicator(\"t\", overlay = true)\n{body}\n")
}

fn runtime(body: &str) -> Runtime {
    let src = script(body);
    let prog = compile(&src).unwrap_or_else(|d| panic!("compile failed: {d:#?}\n{src}"));
    Runtime::new(prog, HostContext::default(), Limits::default())
}

fn run(body: &str, bars: &[Bar]) -> Vec<Vec<f64>> {
    let outs = runtime(body)
        .run_history(bars)
        .unwrap_or_else(|e| panic!("runtime error: {e:?}\n{body}"));
    columns(&outs)
}

fn columns(outs: &[ScriptOutput]) -> Vec<Vec<f64>> {
    (0..outs[0].plots.len())
        .map(|p| outs.iter().map(|o| o.plots[p].values[0]).collect())
        .collect()
}

fn same(got: &[f64], want: &[f64], what: &str) {
    assert_eq!(got.len(), want.len(), "{what}");
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        let ok = (g.is_nan() && w.is_nan()) || (g - w).abs() < 1e-9;
        assert!(ok, "{what}, bar {i}: got {g}, want {w}\n{got:?}\n{want:?}");
    }
}

fn runtime_error(body: &str, n: usize) -> String {
    runtime(body).run_history(&bars(n)).unwrap_err().message
}

fn compile_error(body: &str) -> String {
    compile(&script(body)).unwrap_err()[0].message.clone()
}

const N: f64 = f64::NAN;

// ------------------------------------------------------- values of functions

#[test]
fn functions_return_the_value_of_a_final_if_switch_or_loop() {
    let v = run(
        "ma(src, len, kind) =>
    switch kind
        \"SMA\" => ta.sma(src, len)
        \"WMA\" => ta.wma(src, len)
        => src
pick(x) =>
    if x > 2
        if x > 3
            30.0
        else
            20.0
    else
        10.0
partial(x) =>
    if x > 2
        x * 1.0
sumTo(n) =>
    s = 0
    for i = 1 to n
        s += i
pair(x) =>
    if x > 2
        [x, 1.0]
    else
        [0.0, x]
plot(ma(close, 2, \"SMA\"))
plot(ma(close, 2, \"none\"))
plot(pick(close))
plot(partial(close))
plot(sumTo(bar_index + 1))
[a, b] = pair(close)
plot(a)
plot(b)",
        &bars(4),
    );
    same(&v[0], &[N, 1.5, 2.5, 3.5], "switch");
    same(&v[1], &[1.0, 2.0, 3.0, 4.0], "switch default");
    same(&v[2], &[10.0, 10.0, 20.0, 30.0], "nested if");
    same(&v[3], &[N, N, 3.0, 4.0], "if without else");
    same(&v[4], &[1.0, 3.0, 6.0, 10.0], "loop");
    same(&v[5], &[0.0, 0.0, 3.0, 4.0], "tuple 1");
    same(&v[6], &[1.0, 2.0, 1.0, 1.0], "tuple 2");
}

#[test]
fn a_function_whose_branches_differ_returns_nothing() {
    // Usable as a statement…
    let v = run(
        "var a = array.new<float>()
var s = \"\"
f(x) =>
    if x > 1
        a.push(x)
    else
        str.tostring(x)
f(close)
plot(a.size())",
        &bars(3),
    );
    same(&v[0], &[0.0, 1.0, 2.0], "side effects");
    // …but not as a value; an assigned `if` still reports the mismatch.
    let f = "f(x) =>\n    if x > 1\n        1.0\n    else\n        \"a\"\n";
    assert!(compile_error(&format!("{f}y = f(close)")).contains("void"));
    let e = compile_error("y = if close > 1\n    1.0\nelse\n    \"a\"");
    assert!(e.contains("incompatible types"), "{e}");
}

#[test]
fn a_switch_over_inputs_keeps_the_simple_qualifier() {
    let v = run(
        "mode = input.string(\"fast\", options = [\"fast\", \"slow\"])
len = switch mode
    \"fast\" => 2
    => 5
plot(ta.ema(close, len))",
        &bars(3),
    );
    same(&v[0], &[N, 1.5, 2.5], "ema(2)");
    let e = compile_error("len = if close > 2\n    2\nelse\n    3\nplot(ta.ema(close, len))");
    assert!(e.contains("simple int"), "{e}");
}

// ---------------------------------------------------------- series lengths

/// Calls with a `{L}` placeholder for the length.
const WINDOWED: &[&str] = &[
    "ta.sma(src, {L})",
    "ta.wma(src, {L})",
    "ta.vwma(src, {L})",
    "ta.alma(src, {L}, 0.85, 6)",
    "ta.linreg(src, {L}, 1)",
    "ta.highest(src, {L})",
    "ta.highest({L})",
    "ta.lowest(src, {L})",
    "ta.lowest({L})",
    "ta.highestbars(src, {L})",
    "ta.highestbars({L})",
    "ta.lowestbars(src, {L})",
    "ta.lowestbars({L})",
    "ta.stdev(src, {L})",
    "ta.variance(src, {L}, false)",
    "ta.dev(src, {L})",
    "ta.median(src, {L})",
    "ta.mode(math.round(src), {L})",
    "ta.range(src, {L})",
    "ta.percentrank(src, {L})",
    "ta.percentile_linear_interpolation(src, {L}, 40)",
    "ta.percentile_nearest_rank(src, {L}, 40)",
    "ta.correlation(src, high, {L})",
    "ta.cog(src, {L})",
    "ta.cci(src, {L})",
    "ta.cmo(src, {L})",
    "ta.mfi(src, {L})",
    "ta.mom(src, {L})",
    "ta.roc(src, {L})",
    "ta.change(src, {L})",
    "ta.change(bar_index * bar_index, {L})",
    "ta.change(close > open, {L}) ? 1 : 0",
    "ta.rising(src, {L}) ? 1 : 0",
    "ta.falling(src, {L}) ? 1 : 0",
    "ta.stoch(src, high, low, {L})",
    "ta.wpr({L})",
    "ta.bbw(src, {L}, 2)",
    "ta.pivothigh(src, {L}, 2)",
    "ta.pivothigh(2, {L})",
    "ta.pivotlow(src, {L}, {L})",
    "math.sum(src, {L})",
];

#[test]
fn a_constant_series_length_equals_the_incremental_state() {
    // Also with `na` gaps in the source, and across realtime ticks.
    for src in ["close", "bar_index % 13 == 6 ? na : close"] {
        for call in WINDOWED {
            let a = call.replace("{L}", "3");
            let b = call.replace("{L}", "len");
            let body = format!(
                "float src = {src}\nint len = bar_index >= 0 ? 3 : 1\nplot({a})\nplot({b})"
            );
            let v = run(&body, &wavy(40));
            assert!(v[0].iter().any(|x| x.is_finite()), "{call} is always na");
            same(&v[1], &v[0], call);

            let mut live = runtime(&body);
            let mut outs = Vec::new();
            for b in wavy(40) {
                let tick = Bar { close: b.open, ..b };
                let t = live.update(&tick, false).unwrap();
                same(&t.plots[1].values, &t.plots[0].values, call);
                outs.push(live.update(&b, true).unwrap());
            }
            same(&columns(&outs)[1], &v[0], call);
        }
    }
}

#[test]
fn lengths_may_change_on_every_bar() {
    let v = run(
        "len = bar_index % 3 + 1
plot(ta.sma(close, len))
plot(ta.highest(len))
plot(ta.lowest(low, bar_index + 1))
plot(math.sum(close, bar_index + 1))
plot(close - ta.change(close, len))
[basis, up, dn] = ta.bb(close, len, 1)
plot(up)",
        &bars(6),
    );
    same(&v[0], &[1.0, 1.5, 2.0, 4.0, 4.5, 5.0], "sma");
    same(&v[1], &[2.0, 3.0, 4.0, 5.0, 6.0, 7.0], "highest");
    same(&v[2], &[0.0; 6], "lowest since bar 0");
    same(&v[3], &[1.0, 3.0, 6.0, 10.0, 15.0, 21.0], "running sum");
    same(&v[4], &[N, N, N, 3.0, 3.0, 3.0], "close[len]");
    let sd = (2.0_f64 / 3.0).sqrt();
    same(&v[5], &[1.0, 2.0, 2.0 + sd, 4.0, 5.0, 5.0 + sd], "bb");
}

#[test]
fn na_and_invalid_series_lengths() {
    // `na` on the first bars (nothing found yet) gives `na`, not an error.
    let v = run(
        "len = ta.barssince(close == 2) + 1
plot(ta.highest(high, len))
plot(ta.rising(close, len) ? 1 : 0)",
        &bars(4),
    );
    same(&v[0], &[N, 3.0, 4.0, 5.0], "highest since close == 2");
    same(&v[1], &[0.0, 1.0, 1.0, 1.0], "rising");
    let e = runtime_error("plot(ta.sma(close, bar_index))", 2);
    assert!(e.contains("must be > 0"), "{e}");
    let mut rt = Runtime::new(
        compile(&script("plot(ta.sma(close, bar_index + 1))")).unwrap(),
        HostContext::default(),
        Limits {
            max_bars_back: 3,
            ..Limits::default()
        },
    );
    let e = rt.run_history(&bars(5)).unwrap_err().message;
    assert!(e.contains("max_bars_back"), "{e}");
}

#[test]
fn recursive_functions_still_need_a_simple_length() {
    for f in ["ta.ema", "ta.rma", "ta.rsi", "ta.hma"] {
        let e = compile_error(&format!("plot({f}(close, bar_index + 1))"));
        assert!(e.contains("simple int"), "{f}: {e}");
    }
}

#[test]
fn supertrend_accepts_a_series_factor() {
    let a = run(
        "[v, d] = ta.supertrend(2.0, 3)\nplot(v)\nplot(d)",
        &wavy(30),
    );
    let b = run(
        "[v, d] = ta.supertrend(bar_index >= 0 ? 2.0 : 1.0, 3)\nplot(v)\nplot(d)",
        &wavy(30),
    );
    same(&a[0], &b[0], "value");
    same(&a[1], &b[1], "direction");
    // The factor changes on bar 2 (hl2 3, ATR 2.0 on every bar): 3 + 3 * 2 stays above the
    // first band 2 + 1 * 2 (bands only tighten), then nothing moves it.
    let v = run(
        "[v, d] = ta.supertrend(bar_index < 2 ? 1.0 : 0.5, 1)\nplot(v)",
        &bars(3),
    );
    same(&v[0], &[3.0, 3.0, 3.0], "upper band");
}

// ---------------------------------------------------------------- history

#[test]
fn an_na_offset_reads_na() {
    let v = run(
        "n = ta.barssince(close == 2)
x = close * 2
plot(close[n])
plot(x[n])
plot((x + 1)[n])
plot(high[-ta.highestbars(2)])",
        &bars(4),
    );
    same(&v[0], &[N, 2.0, 2.0, 2.0], "built-in series");
    same(&v[1], &[N, 4.0, 4.0, 4.0], "variable");
    same(&v[2], &[N, 5.0, 5.0, 5.0], "expression");
    same(&v[3], &[N, 3.0, 4.0, 5.0], "highestbars");
}

// ------------------------------------------------------------ chart.point

#[test]
fn chart_point_fields_can_be_assigned() {
    let v = run(
        "type Swing
    chart.point p
    int n = 0
var last = chart.point.new(0, 0, 0.0)
last.price += close
last.index := bar_index
var s = Swing.new(chart.point.from_index(0, 1.0))
s.p.price := s.p.price * 2
move(Swing x) =>
    x.p.time := 7
    x.p.time
plot(last.price)
plot(last.index)
plot(s.p.price)
plot(move(s))",
        &bars(3),
    );
    same(&v[0], &[1.0, 3.0, 6.0], "price");
    same(&v[1], &[0.0, 1.0, 2.0], "index");
    same(&v[2], &[2.0, 4.0, 8.0], "field of an object");
    same(&v[3], &[7.0; 3], "inside a method");

    assert!(compile_error("p = chart.point.now(close)\np.foo := 1").contains("no field 'foo'"));
    assert!(
        compile_error("p = chart.point.now(close)\np.price := \"a\"").contains("Cannot assign")
    );
    let e = compile_error("a = array.from(chart.point.now(close))\na.get(0).price := 1");
    assert!(e.contains("copy the point to a variable"), "{e}");
    let e = runtime_error("chart.point p = na\np.price := 1.0", 1);
    assert!(e.contains("na object"), "{e}");
}

#[test]
fn chart_point_changes_on_ticks_roll_back() {
    let mut rt = runtime("var p = chart.point.new(0, 0, 0.0)\np.price += 1\nplot(p.price)");
    for (i, b) in bars(3).iter().enumerate() {
        for _ in 0..3 {
            let o = rt.update(b, false).unwrap();
            assert_eq!(o.plots[0].values[0], (i + 1) as f64);
        }
        rt.update(b, true).unwrap();
    }
}

// ---------------------------------------------------------------- drawings

#[test]
fn text_sizes_may_be_numbers() {
    let mut rt = runtime(
        "if barstate.islast
    l = label.new(bar_index, high, \"a\", size = 14)
    label.new(bar_index, high, \"b\", size = size.huge)
    label.new(bar_index, high, \"c\", size = 0)
    b = box.new(0, 2, 1, 1, text = \"x\", text_size = 9)
    t = table.new(position.top_right, 1, 1)
    table.cell(t, 0, 0, \"y\", text_size = 11)
    l2 = label.copy(l)
    l2.set_size(20)
    box.set_text_size(b, 10)
    table.cell_set_text_size(t, 0, 0, size.small)",
    );
    rt.run_history(&bars(2)).unwrap();
    let d = serde_json::to_value(rt.drawings()).unwrap();
    let sizes: Vec<_> = d["labels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["text"]["size"].clone())
        .collect();
    assert_eq!(
        serde_json::Value::from(sizes),
        serde_json::json!([14, "huge", "auto", 20])
    );
    assert_eq!(d["boxes"][0]["text"]["size"], 10);
    assert_eq!(d["tables"][0]["cells"][0]["text"]["size"], "small");
}

#[test]
fn na_coordinates_pick_the_coordinate_overload() {
    let mut rt = runtime(
        "var a = label.new(na, na, \"\")
var b = line.new(na, na, na, na)
var c = box.new(na, na, na, na)
if barstate.islast
    a.set_xy(bar_index, 5.0)
    a.set_text(\"ok\")",
    );
    rt.run_history(&bars(2)).unwrap();
    let d = rt.drawings();
    assert_eq!((d.lines.len(), d.boxes.len()), (1, 1));
    assert_eq!((d.labels[0].x, d.labels[0].y), (Some(1), 5.0));
}

// ------------------------------------------------------------- odds and ends

#[test]
fn inputs_accept_an_input_as_active() {
    let rt = runtime(
        "on = input.bool(true, \"On\")
len = input.int(5, \"Len\", active = on)
plot(len)",
    );
    assert_eq!(rt.info().inputs.len(), 2);
}

#[test]
fn date_strings_with_a_space_before_the_offset() {
    let v = run(
        "plot(timestamp(\"2024-01-01 00:00 +0000\"))
plot(timestamp(\"2024-01-01T02:30:15 +0230\"))
plot(timestamp(\"2024-01-01 00:00 GMT-1\"))
plot(timestamp(\"01 Jan 2024 00:00 +0000\"))",
        &bars(1),
    );
    let t = 1_704_067_200_000.0;
    same(&v[0], &[t], "+0000");
    same(&v[1], &[t + 15_000.0], "+0230");
    same(&v[2], &[t + 3_600_000.0], "GMT-1");
    same(&v[3], &[t], "words");
}

#[test]
fn pivot_point_levels() {
    // Bars 0 to 2 (high 4, low 0, close 3) give P = 7/3; the anchor is bar 3.
    let body = "a = ta.pivot_point_levels(\"Traditional\", bar_index == 3)
d = ta.pivot_point_levels(\"Traditional\", bar_index == 3, true)
w = ta.pivot_point_levels(\"Woodie\", bar_index == 3)
plot(a.size())
plot(a.get(0))
plot(a.get(1))
plot(a.get(10))
plot(d.get(0))
plot(w.get(0))
plot(w.get(10))";
    let v = run(body, &bars(5));
    same(&v[0], &[11.0; 5], "size");
    same(&v[1], &[N, N, N, 7.0 / 3.0, 7.0 / 3.0], "P");
    same(&v[2], &[N, N, N, 14.0 / 3.0, 14.0 / 3.0], "R1 = 2P - 0");
    // S5 = 4P - (4 * 4 - 0)
    same(&v[3], &[N, N, N, -20.0 / 3.0, -20.0 / 3.0], "S5");
    // Developing: bar i has high i + 2, low 0 (3 after the anchor), close i + 1.
    same(
        &v[4],
        &[1.0, 5.0 / 3.0, 7.0 / 3.0, 4.0, 14.0 / 3.0],
        "developing P",
    );
    // (4 + 0 + 2 * 3.5) / 4
    same(&v[5], &[N, N, N, 2.75, 2.75], "Woodie");
    same(&v[6], &[N; 5], "Woodie has no S5");

    let e = runtime_error("ta.pivot_point_levels(\"Woodie\", true, true)", 1);
    assert!(e.contains("Woodie"), "{e}");
    let e = runtime_error("ta.pivot_point_levels(\"Demark\", true)", 1);
    assert!(e.contains("invalid type"), "{e}");
}

#[test]
fn gradient_fill_output() {
    let body = "p1 = plot(high)
p2 = plot(low)
h1 = hline(10)
h2 = hline(0)
fill(p1, p2, close + 1, close - 1, color.red, close > 1 ? #0000FF80 : na, \"Cloud\")
fill(h1, h2, 10, 0, top_color = color.red, bottom_color = color.blue)
fill(p1, p2, color.red)";
    let mut rt = runtime(body);
    let outs = rt.run_history(&bars(2)).unwrap();
    let kinds: Vec<_> = rt
        .info()
        .plots
        .iter()
        .filter(|p| p.kind == OutputKind::Fill)
        .map(|p| (p.id, p.is_gradient(), p.title().to_owned()))
        .collect();
    assert_eq!(
        kinds,
        [
            (4, true, "Cloud".to_owned()),
            (5, true, String::new()),
            (6, false, String::new()),
        ]
    );
    let red = Some(0xFF52_52FF);
    assert_eq!(outs[0].plots[4].values, [2.0, 0.0]);
    assert_eq!(outs[0].plots[4].colors, [red, None]);
    assert_eq!(outs[1].plots[4].values, [3.0, 1.0]);
    assert_eq!(outs[1].plots[4].colors, [red, Some(0x0000_FF80)]);
    assert_eq!(outs[1].plots[5].values, [10.0, 0.0]);
    // The plain form is unchanged.
    assert!(outs[1].plots[6].values.is_empty());
    assert_eq!(outs[1].plots[6].colors, [red]);
}

// ------------------------------------------------------------------- names

#[test]
fn variables_may_have_the_name_of_a_namespace() {
    let v = run(
        "color = #FF000000
size = 3
array = array.from(1.0, 2.0)
array.push(array, 3.0)
array.push(4.0)
str = \"ab\"
line = line.new(0, 1.0, 1, 2.0, color = color.new(color, 50))
line.set_y1(line, 5.0)
line.set_y2(6.0)
paint(color, math) => color.t(color.new(color, 30)) + math
plot(size + math.max(size, 1))
plot(array.size())
plot(array.size(array))
plot(str.length(str) + str.length(\"abc\"))
plot(line.get_y1() + line.get_y2(line))
plot(paint(color.red, 2))
label.new(0, 0, str.tostring(close) + str, size = size.small)
last = array.copy()
last.concat(array)
plot(last.size())",
        &bars(1),
    );
    let got: Vec<f64> = v.iter().map(|c| c[0]).collect();
    same(&got, &[6., 4., 4., 5., 11., 32., 8.], "values");
    // Objects keep their fields, whatever they are called.
    let v = run(
        "type T
    int small = 7
    method_ m = na
type method_
    int x
size = T.new()
plot(size.small)
copy_ = size.copy()
plot(copy_.small)",
        &bars(1),
    );
    assert_eq!((v[0][0], v[1][0]), (7., 7.));
}

#[test]
fn a_quotient_of_integers_is_accepted_as_a_length() {
    // ta.wma(x, 5 / 2) is ta.wma(x, 2), also through variables and parameters.
    let v = run(
        "len = input.int(5)
hull(src, length) => ta.wma(2 * ta.wma(src, length / 2) - ta.wma(src, length), math.round(math.sqrt(length)))
inner(src, length) => ta.sma(src, length)
half = len / 2
plot(hull(close, len))
plot(ta.hma(close, 5))
plot(ta.sma(close, half))
plot(inner(close, len / 2))
plot(ta.sma(close, 2))
plot(half)",
        &wavy(20),
    );
    same(&v[0], &v[1], "Hull average");
    same(&v[2], &v[4], "variable");
    same(&v[3], &v[4], "parameter");
    assert_eq!(v[5][0], 2.5, "the value itself is not truncated");
    for bad in [
        "plot(ta.sma(close, 2.5))",
        "plot(ta.sma(close, close / 2))",
        "x = 5 / 2\nx := 2.0\nplot(ta.sma(close, x))",
    ] {
        assert!(compile_error(bad).contains("series int"), "{bad}");
    }
}

#[test]
fn a_var_that_never_changes_keeps_its_qualifier() {
    let rt = runtime(
        "var A = \"SMA\"
var B = \"EMA\"
var n = input.int(3)
mode = input.string(A, \"Mode\", options = [A, B])
plot(ta.ema(close, n))",
    );
    assert_eq!(rt.info().inputs.len(), 2);
    let e = compile_error("var n = 3\nn += 1\nplot(ta.ema(close, n))");
    assert!(e.contains("simple int"), "{e}");
    // The contents of an array or object can change without a reassignment.
    for bad in [
        "var a = array.from(3, 4)\nplot(ta.ema(close, a.get(0)))",
        "type P\n    int n = 3\nvar p = P.new()\nplot(ta.ema(close, p.n))",
        "var n = bar_index\nplot(ta.ema(close, n))",
    ] {
        assert!(compile_error(bad).contains("simple int"), "{bad}");
    }
}

#[test]
fn the_same_error_from_every_overload_is_specific() {
    let e = compile_error("plot(ta.valuewhen(close, high, 0))");
    assert!(e.contains("'condition'='close'"), "{e}");
    let e = compile_error("plot(math.abs(\"a\"))");
    assert!(e.contains("math.abs"), "{e}");
}
