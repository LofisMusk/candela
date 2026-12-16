//! Exact-value tests for arrays, matrices, maps, user-defined types,
//! methods and enums. Scripts run over synthetic bars where
//! `close = bar_index + 1`, so expected values are computed by hand.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use candela_model::Bar;
use candela_pine::{HostContext, Limits, Lit, Runtime, compile};

fn bars(n: usize) -> Vec<Bar> {
    (0..n)
        .map(|i| {
            let c = (i + 1) as f64;
            Bar {
                time: 1_704_067_200_000 + i as i64 * 3_600_000,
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

/// Runs `body` over `n` bars; returns every plot's value on every bar.
fn run(body: &str, n: usize) -> Vec<Vec<f64>> {
    let src = script(body);
    let prog = match compile(&src) {
        Ok(p) => p,
        Err(d) => panic!("compile failed: {d:#?}\n{src}"),
    };
    let mut rt = Runtime::new(prog, HostContext::default(), Limits::default());
    let outs = match rt.run_history(&bars(n)) {
        Ok(o) => o,
        Err(e) => panic!("runtime error: {e:?}\n{src}"),
    };
    let plots = outs[0].plots.len();
    (0..plots)
        .map(|p| outs.iter().map(|o| o.plots[p].values[0]).collect())
        .collect()
}

/// The last-bar value of every plot.
fn last(body: &str, n: usize) -> Vec<f64> {
    run(body, n)
        .into_iter()
        .map(|v| *v.last().unwrap())
        .collect()
}

fn assert_vals(got: &[f64], want: &[f64]) {
    assert_eq!(got.len(), want.len(), "{got:?} vs {want:?}");
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        let ok = (g.is_nan() && w.is_nan()) || (g - w).abs() < 1e-9;
        assert!(ok, "plot {i}: got {g}, want {w} (all: {got:?})");
    }
}

fn runtime_error(body: &str, n: usize) -> String {
    let prog = compile(&script(body)).unwrap();
    let mut rt = Runtime::new(prog, HostContext::default(), Limits::default());
    rt.run_history(&bars(n)).unwrap_err().message
}

fn errors(body: &str) -> Vec<String> {
    match compile(&script(body)) {
        Ok(_) => panic!("expected a compile error:\n{body}"),
        Err(d) => d.into_iter().map(|d| d.message).collect(),
    }
}

fn has_error(body: &str, needle: &str) {
    let e = errors(body);
    assert!(
        e.iter().any(|m| m.contains(needle)),
        "no error containing {needle:?}: {e:#?}"
    );
}

// ---------------------------------------------------------------- arrays

#[test]
fn array_basics_and_negative_indices() {
    let v = last(
        "a = array.from(1, 2, 3)
a.push(4)
a.unshift(0)
a.insert(2, 10)
plot(a.size())
plot(a.get(0))
plot(a.get(-1))
plot(a.get(2))
plot(a.first())
plot(a.last())
r = a.remove(-2)
plot(r)
plot(a.pop())
plot(a.shift())
plot(a.size())
plot(array.sum(a))
a.set(-1, 7)
plot(a.get(2))",
        1,
    );
    // [0, 1, 10, 2, 3, 4] → remove(-2) = 3 → [0,1,10,2,4] → pop 4 → shift 0 → [1,10,2]
    assert_vals(
        &v,
        &[6.0, 0.0, 4.0, 10.0, 0.0, 4.0, 3.0, 4.0, 0.0, 3.0, 13.0, 7.0],
    );
}

#[test]
fn array_constructors_fill_and_types() {
    let v = last(
        "a = array.new<float>(3, 1.5)
b = array.new_int(2)
c = array.new_string(2, \"x\")
float[] d = array.new_float(0)
d.push(1)
plot(a.sum())
plot(na(b.get(0)) ? 1 : 0)
plot(str.length(c.join(\"-\")))
plot(d.get(0))
e = array.new<int>(5, 0)
e.fill(9, 1, 3)
plot(e.sum())
e.fill(1)
plot(e.sum())",
        1,
    );
    assert_vals(&v, &[4.5, 1.0, 3.0, 1.0, 18.0, 5.0]);
}

#[test]
fn array_statistics() {
    let v = last(
        "a = array.from(4.0, 1.0, 3.0, 2.0, 2.0, na)
plot(a.min())
plot(a.max())
plot(a.min(1))
plot(a.max(2))
plot(a.sum())
plot(a.avg())
plot(a.median())
plot(a.mode())
plot(a.range())
plot(a.variance())
plot(a.variance(false))
plot(a.stdev())
plot(a.percentile_nearest_rank(50))
plot(a.percentile_linear_interpolation(50))
plot(a.percentile_linear_interpolation(25))
plot(a.percentrank(0))
b = array.from(1, 2, 3, 4)
c = array.from(2, 4, 6, 9)
plot(array.covariance(b, c))
plot(array.covariance(b, c, false))
plot(b.sum())
plot(array.from(1, 1, 2, 2, 3).mode())",
        1,
    );
    // values 4,1,3,2,2 (na skipped): mean 2.4, population var = (2.56+1.96+0.36+0.16+0.16)/5 = 1.04
    // sample var = 5.2/4 = 1.3; nearest-rank 50% = ceil(2.5)=3rd of [1,2,2,3,4] = 2
    // linear 50%: pos 2 → 2; 25%: pos 1 → 2; percentrank(0): 4 ≥ all 5 others… n=6 incl. na: 4 others ≤ 4 of 5 → 80
    // covariance: mean b 2.5, c 5.25; Σ = (-1.5)(-3.25)+(-0.5)(-1.25)+(0.5)(0.75)+(1.5)(3.75) = 11.5 → /4 = 2.875, /3 = 3.8333…
    assert_vals(
        &v,
        &[
            1.0,
            4.0,
            2.0,
            2.0,
            12.0,
            2.4,
            2.0,
            2.0,
            3.0,
            1.04,
            1.3,
            1.04f64.sqrt(),
            2.0,
            2.0,
            2.0,
            80.0,
            2.875,
            11.5 / 3.0,
            10.0,
            1.0,
        ],
    );
}

#[test]
fn array_search_sort_and_slices() {
    let v = last(
        "a = array.from(5, 1, 4, 1, 3)
plot(a.indexof(1))
plot(a.lastindexof(1))
plot(a.includes(4) ? 1 : 0)
plot(a.indexof(9))
idx = a.sort_indices(order.descending)
plot(idx.get(0))
a.sort()
plot(a.get(0) * 10000 + a.get(1) * 1000 + a.get(2) * 100 + a.get(3) * 10 + a.get(4))
plot(a.binary_search(4))
plot(a.binary_search(2))
plot(a.binary_search_leftmost(1))
plot(a.binary_search_leftmost(2))
plot(a.binary_search_rightmost(1))
plot(a.binary_search_rightmost(2))
plot(a.binary_search_leftmost(0))
plot(a.binary_search_rightmost(9))
s = a.slice(1, 3)
s.set(0, 100)
plot(a.get(1))
s.push(7)
plot(a.size())
plot(a.get(3))
a.reverse()
plot(a.get(0))
f = array.from(2.0, na, 1.0)
f.sort()
plot(f.get(0))
plot(na(f.get(2)) ? 1 : 0)
f.sort(order.descending)
plot(na(f.get(0)) ? 1 : 0)",
        1,
    );
    // sorted [1,1,3,4,5] → 11345; slice(1,3) = [1,3]; set → a[1]=100; push 7 → a=[1,100,3,7,4,5]
    assert_vals(
        &v,
        &[
            1.0, 3.0, 1.0, -1.0, 0.0, 11345.0, 3.0, -1.0, 0.0, 1.0, 1.0, 2.0, -1.0, 5.0, 100.0,
            6.0, 7.0, 5.0, 1.0, 1.0, 1.0,
        ],
    );
}

#[test]
fn array_copy_concat_standardize_abs_every() {
    let v = last(
        "a = array.from(1, -2, 3)
b = a.copy()
b.push(10)
plot(a.size())
c = array.concat(a, array.from(4, 5))
plot(a.size())
plot(c.size())
plot(a.abs().sum())
s = array.from(1.0, 2.0, 3.0).standardize()
plot(s.get(0))
plot(array.from(true, true).every() ? 1 : 0)
plot(array.from(false, true).every() ? 1 : 0)
plot(array.from(false, true).some() ? 1 : 0)
plot(str.length(str.tostring(array.from(1, 2))))",
        1,
    );
    // concat modifies a and returns it; abs sum of [1,-2,3,4,5] = 15; standardize: (1-2)/sqrt(2/3)
    assert_vals(
        &v,
        &[
            3.0,
            5.0,
            5.0,
            15.0,
            -1.0 / (2.0f64 / 3.0).sqrt(),
            1.0,
            0.0,
            1.0,
            6.0,
        ],
    );
}

#[test]
fn array_runtime_errors() {
    assert!(
        runtime_error("a = array.new<float>()\nplot(a.get(0))", 1)
            .contains("Index 0 is out of bounds. Array size is 0")
    );
    assert!(
        runtime_error("a = array.new<float>()\nplot(a.pop())", 1)
            .contains("Cannot use pop() if array is empty")
    );
    assert!(
        runtime_error("array<float> a = na\nplot(a.size())", 1)
            .contains("Cannot call array methods when the ID of array is 'na'")
    );
    assert!(
        runtime_error("a = array.new<int>(100001)\nplot(a.size())", 1)
            .contains("Array is too large")
    );
}

#[test]
fn var_array_rolling_window_and_history() {
    let v = run(
        "var a = array.new<float>()
a.push(close)
if a.size() > 3
    a.shift()
plot(a.avg())
plot(a.size())
b = array.from(close)
plot(bar_index > 0 ? b[1].get(0) : na)",
        6,
    );
    // closes 1..6, window 3 → avg of last 3
    assert_vals(&v[0], &[1.0, 1.5, 2.0, 3.0, 4.0, 5.0]);
    assert_vals(&v[1], &[1.0, 2.0, 3.0, 3.0, 3.0, 3.0]);
    assert_vals(&v[2][1..], &[1.0, 2.0, 3.0, 4.0, 5.0]);
}

#[test]
fn for_in_over_arrays_maps_and_matrices() {
    let v = last(
        "a = array.from(1, 2, 3)
s = 0
for x in a
    s += x
w = 0
for [i, x] in a
    w += i * x
m = map.new<string, int>()
m.put(\"a\", 1)
m.put(\"b\", 2)
k = \"\"
t = 0
for [key, val] in m
    k += key
    t += val
mx = matrix.new<int>(2, 3, 1)
rows = 0
cells = 0
for row in mx
    rows += 1
    cells += row.size()
plot(s)
plot(w)
plot(str.length(k))
plot(t)
plot(rows)
plot(cells)",
        1,
    );
    assert_vals(&v, &[6.0, 8.0, 2.0, 3.0, 2.0, 6.0]);
}

#[test]
fn per_bar_push_and_shift_stay_fast() {
    // 3000 bars with a 2000-element rolling window and a full pass per bar.
    let v = last(
        "var a = array.new<float>()
a.push(close)
if a.size() > 2000
    a.shift()
plot(a.sum())
plot(a.size())",
        3000,
    );
    let sum: f64 = (1001..=3000).map(f64::from).sum();
    assert_vals(&v, &[sum, 2000.0]);
}

// ---------------------------------------------------------------- matrices

#[test]
fn matrix_basics() {
    let v = last(
        "m = matrix.new<float>(2, 3, 0)
m.set(0, 0, 1)
m.set(0, 1, 2)
m.set(0, 2, 3)
m.set(1, 0, 4)
m.set(1, 1, 5)
m.set(1, 2, 6)
plot(m.rows())
plot(m.columns())
plot(m.elements_count())
plot(m.row(1).sum())
plot(m.col(2).sum())
t = m.transpose()
plot(t.get(2, 1))
p = m.mult(t)
plot(p.get(0, 0))
plot(p.get(0, 1))
plot(p.get(1, 1))
v = m.mult(array.from(1.0, 1.0, 1.0))
plot(v.get(1))
s = m.sum(1)
plot(s.get(1, 2))
d = m.diff(m)
plot(d.get(1, 1))
plot(m.avg())
plot(m.max())
plot(m.min())
plot(m.median())
sub = m.submatrix(0, 2, 1, 3)
plot(sub.get(1, 1))
m.add_row(1, array.from(7.0, 8.0, 9.0))
plot(m.get(1, 2))
r = m.remove_row(0)
plot(r.sum())
m.add_col(0, array.from(-1.0, -2.0))
plot(m.get(1, 0))
m.swap_rows(0, 1)
plot(m.get(0, 1))
m.reshape(4, 2)
plot(m.get(2, 1))
m.reverse()
plot(m.get(0, 0))",
        1,
    );
    // m = [[1,2,3],[4,5,6]]; m·mᵀ = [[14,32],[32,77]]
    // after add_row(1,[7,8,9]): [[1,2,3],[7,8,9],[4,5,6]]; remove_row(0) → [1,2,3] sum 6
    // add_col(0,[-1,-2]): [[-1,7,8,9],[-2,4,5,6]]; swap → [[-2,4,5,6],[-1,7,8,9]]
    // reshape 4x2: [-2,4],[5,6],[-1,7],[8,9]; reverse → first element 9
    assert_vals(
        &v,
        &[
            2.0, 3.0, 6.0, 15.0, 9.0, 6.0, 14.0, 32.0, 77.0, 15.0, 7.0, 0.0, 3.5, 6.0, 1.0, 3.5,
            6.0, 9.0, 6.0, -2.0, 4.0, 7.0, 9.0,
        ],
    );
}

#[test]
fn matrix_linear_algebra() {
    let v = last(
        "m = matrix.new<float>(2, 2, 0)
m.set(0, 0, 4)
m.set(0, 1, 7)
m.set(1, 0, 2)
m.set(1, 1, 6)
plot(m.det())
i = m.inv()
plot(i.get(0, 0))
plot(i.get(0, 1))
plot(i.get(1, 0))
plot(i.get(1, 1))
plot(m.trace())
plot(m.rank())
p = m.pow(2)
plot(p.get(0, 0))
s = matrix.new<float>(2, 2, 1)
s.set(0, 0, 2)
s.set(1, 1, 2)
ev = s.eigenvalues()
plot(ev.get(0))
plot(ev.get(1))
vec = s.eigenvectors()
plot(vec.get(0, 0))
plot(s.is_symmetric() ? 1 : 0)
plot(m.is_symmetric() ? 1 : 0)
plot(s.rank())
sing = matrix.new<float>(2, 2, 1)
plot(sing.rank())
plot(sing.det())
pi = sing.pinv()
plot(pi.get(0, 0))
k = m.kron(s)
plot(k.rows())
plot(k.get(3, 3))
id = matrix.new<int>(2, 2, 0)
id.set(0, 0, 1)
id.set(1, 1, 1)
plot(id.is_identity() ? 1 : 0)
plot(id.is_diagonal() ? 1 : 0)
plot(id.is_binary() ? 1 : 0)
plot(id.is_stochastic() ? 1 : 0)
plot(m.is_square() ? 1 : 0)",
        1,
    );
    // det = 24 - 14 = 10; inv = [[0.6, -0.7], [-0.2, 0.4]]; m² [0][0] = 16 + 14 = 30
    // s = [[2,1],[1,2]] → eigenvalues 3, 1; first eigenvector (1,1)/√2
    // pinv of all-ones 2×2 = all 1/4; kron(m, s)[3][3] = 6·2 = 12
    assert_vals(
        &v,
        &[
            10.0,
            0.6,
            -0.7,
            -0.2,
            0.4,
            10.0,
            2.0,
            30.0,
            3.0,
            1.0,
            0.5f64.sqrt(),
            1.0,
            0.0,
            2.0,
            1.0,
            0.0,
            0.25,
            4.0,
            12.0,
            1.0,
            1.0,
            1.0,
            1.0,
            1.0,
        ],
    );
}

#[test]
fn matrix_sort_fill_concat_copy() {
    let v = last(
        "m = matrix.new<int>(3, 2, 0)
m.set(0, 0, 3)
m.set(1, 0, 1)
m.set(2, 0, 2)
m.set(0, 1, 30)
m.set(1, 1, 10)
m.set(2, 1, 20)
m.sort(0)
plot(m.get(0, 1))
m.sort(1, order.descending)
plot(m.get(0, 0))
c = m.copy()
c.fill(5, 0, 1)
plot(c.get(0, 1))
plot(m.get(0, 1))
m.concat(c)
plot(m.rows())
plot(m.mode())",
        1,
    );
    assert_vals(&v, &[10.0, 3.0, 5.0, 30.0, 6.0, 1.0]);
}

// ---------------------------------------------------------------- maps

#[test]
fn maps() {
    let v = last(
        "m = map.new<string, float>()
plot(na(m.put(\"a\", 1)) ? 1 : 0)
m.put(\"b\", 2)
m.put(\"c\", 3)
plot(m.put(\"a\", 10))
plot(m.get(\"a\"))
plot(na(m.get(\"zz\")) ? 1 : 0)
plot(m.contains(\"b\") ? 1 : 0)
plot(m.remove(\"b\"))
plot(m.size())
k = m.keys()
plot(str.length(k.get(0) + k.get(1)))
plot(m.values().sum())
m2 = m.copy()
m2.put(\"d\", 4)
plot(m.size())
other = map.new<string, float>()
other.put(\"a\", 100)
other.put(\"e\", 5)
m.put_all(other)
plot(m.get(\"a\"))
plot(m.size())
plot(m.keys().indexof(\"a\"))
m.clear()
plot(m.size())
im = map.new<int, string>()
im.put(2, \"two\")
plot(str.length(im.get(2)))",
        1,
    );
    assert_vals(
        &v,
        &[
            1.0, 1.0, 10.0, 1.0, 1.0, 2.0, 2.0, 2.0, 13.0, 2.0, 100.0, 3.0, 0.0, 0.0, 3.0,
        ],
    );
}

#[test]
fn var_map_counts_bars_across_history() {
    let v = last(
        "var counts = map.new<bool, int>()
up = close > close[1]
counts.put(up, nz(counts.get(up)) + 1)
plot(counts.get(true))
plot(counts.get(false))",
        10,
    );
    // bar 0: close[1] is na → false; bars 1..9 up.
    assert_vals(&v, &[9.0, 1.0]);
}

// ---------------------------------------------------------------- UDTs

#[test]
fn udt_fields_defaults_reference_semantics_and_copy() {
    let v = last(
        "type Point
    float x = 1.5
    int y
    string tag = \"p\"
p = Point.new()
plot(p.x)
plot(na(p.y) ? 1 : 0)
q = Point.new(2, 3)
plot(q.x + q.y)
r = Point.new(y = 7)
plot(r.y)
alias = q
alias.x := 10
plot(q.x)
c = q.copy()
c.x := 20
plot(q.x)
c2 = Point.copy(q)
c2.y += 5
plot(c2.y)
plot(q.y)
plot(str.length(p.tag))",
        1,
    );
    assert_vals(&v, &[1.5, 1.0, 5.0, 7.0, 10.0, 10.0, 8.0, 3.0, 1.0]);
}

#[test]
fn udt_nesting_collections_and_na_objects() {
    let v = last(
        "type Inner
    float v
type Outer
    Inner inner
    array<float> xs
o = Outer.new(Inner.new(1), array.new<float>())
o.xs.push(5)
o.inner.v += 2
plot(o.inner.v)
plot(o.xs.get(0))
list = array.new<Inner>()
list.push(Inner.new(4))
list.push(Inner.new(6))
total = 0.0
for it in list
    total += it.v
plot(total)
plot(list.get(1).v)
Inner nothing = na
plot(na(nothing) ? 1 : 0)
var Inner keep = Inner.new(0)
keep.v += 1
plot(keep.v)",
        4,
    );
    assert_vals(&v, &[3.0, 5.0, 10.0, 6.0, 1.0, 4.0]);
    assert!(
        runtime_error("type T\n    float v\nT t = na\nplot(t.v)", 1)
            .contains("Cannot access field 'v' of an na object")
    );
}

#[test]
fn self_referential_type_linked_list() {
    let v = last(
        "type Node
    float value
    Node next
var Node head = na
head := Node.new(close, head)
s = 0.0
n = head
count = 0
while not na(n) and count < 3
    s += n.value
    n := n.next
    count += 1
plot(s)",
        5,
    );
    assert_vals(&v, &[5.0 + 4.0 + 3.0]);
}

// ---------------------------------------------------------------- methods

#[test]
fn methods_on_user_and_builtin_types_with_overloads() {
    let v = last(
        "type Box2
    float lo
    float hi
method width(Box2 this) =>
    this.hi - this.lo
method grow(Box2 this, float by = 1) =>
    this.hi += by
    this
method describe(int x) => x * 2
method describe(float x) => x * 3
method sumsq(array<float> a) =>
    s = 0.0
    for x in a
        s += x * x
    s
b = Box2.new(1, 4)
plot(b.width())
b.grow().grow(2)
plot(b.width())
plot(width(b))
plot((5).describe())
plot((1.5).describe())
plot(array.from(1.0, 2.0).sumsq())
method push(array<float> a, float x) =>
    array.unshift(a, x)
arr = array.from(1.0)
arr.push(9)
plot(arr.get(0))",
        1,
    );
    // user methods override built-in ones of the same name
    assert_vals(&v, &[3.0, 6.0, 6.0, 10.0, 4.5, 5.0, 9.0]);
}

#[test]
fn overloaded_functions() {
    let v = last(
        "f(int x) => x + 1
f(float x) => x + 0.5
f(string s) => str.length(s)
plot(f(1))
plot(f(1.0))
plot(f(\"abc\"))",
        1,
    );
    assert_vals(&v, &[2.0, 1.5, 3.0]);
}

// ---------------------------------------------------------------- enums

#[test]
fn enums_titles_switch_and_map_keys() {
    let v = last(
        "enum Signal
    buy = \"Buy now\"
    sell
    hold
s = close > 2 ? Signal.buy : Signal.sell
plot(str.length(str.tostring(s)))
plot(str.length(str.tostring(Signal.sell)))
x = switch s
    Signal.buy => 1
    Signal.sell => 2
    => 3
plot(x)
plot(s == Signal.buy ? 1 : 0)
m = map.new<Signal, int>()
m.put(Signal.hold, 7)
plot(m.get(Signal.hold))
plot(m.contains(Signal.buy) ? 1 : 0)
Signal maybe = na
plot(na(maybe) ? 1 : 0)",
        3,
    );
    assert_vals(&v, &[7.0, 4.0, 1.0, 1.0, 7.0, 0.0, 1.0]);
}

#[test]
fn input_enum_is_a_string_input_with_member_titles() {
    let src = script(
        "enum Mode
    fast = \"Fast\"
    slow = \"Slow\"
m = input.enum(Mode.slow, \"Mode\")
plot(m == Mode.fast ? 1 : 2)",
    );
    let prog = compile(&src).unwrap();
    let inp = &prog.info().inputs[0];
    assert_eq!(inp.defval, Lit::Str("Slow".into()));
    assert_eq!(
        inp.options,
        vec![Lit::Str("Fast".into()), Lit::Str("Slow".into())]
    );
    let run_with = |v: Option<&str>| {
        let mut host = HostContext::default();
        if let Some(v) = v {
            host.inputs.insert(0, Lit::Str(v.into()));
        }
        let mut rt = Runtime::new(prog.clone(), host, Limits::default());
        rt.run_history(&bars(1)).unwrap()[0].plots[0].values[0]
    };
    assert_eq!(run_with(None), 2.0);
    assert_eq!(run_with(Some("Fast")), 1.0);
    assert_eq!(run_with(Some("nope")), 2.0);
}

// ---------------------------------------------------------------- realtime

/// Feeds the last bar as two unconfirmed ticks, then confirms it.
fn ticks(body: &str, n: usize, rolls_back: bool) -> (Vec<f64>, Vec<f64>) {
    let prog = compile(&script(body)).unwrap();
    let all = bars(n);
    let mut rt = Runtime::new(prog.clone(), HostContext::default(), Limits::default());
    for b in &all[..n - 1] {
        rt.update(b, true).unwrap();
    }
    let last = all[n - 1];
    let mut tick = last;
    tick.close = last.close - 0.25;
    let t1 = rt.update(&tick, false).unwrap();
    let t2 = rt.update(&tick, false).unwrap();
    let fin = rt.update(&last, true).unwrap();
    let vals = |o: &candela_pine::ScriptOutput| o.plots.iter().map(|p| p.values[0]).collect();
    if rolls_back {
        assert_eq!(vals(&t1), vals(&t2) as Vec<f64>, "ticks must roll back");
    }
    (vals(&t2), vals(&fin))
}

#[test]
fn var_collections_roll_back_on_unconfirmed_ticks() {
    let (tick, fin) = ticks(
        "var a = array.new<float>()
a.push(close)
var m = map.new<int, float>()
m.put(bar_index, close)
type C
    int n
var c = C.new(0)
c.n += 1
plot(a.size())
plot(a.sum())
plot(m.size())
plot(c.n)",
        4,
        true,
    );
    assert_vals(&tick, &[4.0, 1.0 + 2.0 + 3.0 + 3.75, 4.0, 4.0]);
    assert_vals(&fin, &[4.0, 10.0, 4.0, 4.0]);
}

#[test]
fn varip_collections_and_fields_keep_tick_updates() {
    let (tick, fin) = ticks(
        "varip a = array.new<float>()
a.push(close)
type C
    varip int ticks
    int bars
var c = C.new(0, 0)
c.ticks += 1
c.bars += 1
plot(a.size())
plot(c.ticks)
plot(c.bars)",
        3,
        false,
    );
    // varip keeps every update: 2 confirmed bars + 2 ticks (+ the close).
    assert_vals(&tick, &[4.0, 4.0, 3.0]);
    assert_vals(&fin, &[5.0, 5.0, 3.0]);
}

// ---------------------------------------------------------------- type errors

#[test]
fn type_errors_are_readable() {
    has_error(
        "a = array.new<float>()\na.push(\"x\")",
        "'float' is expected",
    );
    has_error("a = array.new()\nplot(0)", "needs 1 type argument");
    has_error("a = array.from(1, \"x\")\nplot(0)", "must have one type");
    has_error("a = array.from(\"a\")\nplot(a.sum())", "int or float");
    has_error(
        "m = map.new<array<int>, float>()\nplot(0)",
        "cannot be a map key",
    );
    has_error(
        "type P\n    float x\np = P.new()\nplot(p.y)",
        "has no field 'y'",
    );
    has_error(
        "type P\n    float x\np = P.new(z = 1)\nplot(0)",
        "has no field 'z'",
    );
    has_error(
        "type P\n    float x\np = P.new(\"s\")\nplot(0)",
        "Cannot assign a value of type 'string' to field 'x' of type 'float'",
    );
    has_error("x = 1\nx.foo()\nplot(0)", "Could not find method 'foo'");
    has_error(
        "enum E\n    a\nplot(E.b == E.a ? 1 : 0)",
        "has no member 'b'",
    );
    has_error(
        "enum E\n    a\nenum F\n    a\nplot(E.a == F.a ? 1 : 0)",
        "Cannot apply operator '=='",
    );
    has_error("method m(x) => x\nplot(0)", "must have a type");
    has_error("f(int x) => x\nf(int y) => y\nplot(0)", "already defined");
    has_error("array<foo> a = na\nplot(0)", "Unknown type 'foo'");
    has_error(
        "export f() => 1\nplot(f())",
        "'export' is only allowed in libraries",
    );
    has_error(
        "a = array.new<float>()\nfor [k, v] in map.new<int, int>()\n    a.push(v)\nfor x in map.new<int, int>()\n    a.push(x)\nplot(0)",
        "for [key, value] in m",
    );
    has_error(
        "import user/lib/1\nplot(0)",
        "Importing libraries is not supported yet",
    );
}

#[test]
fn export_is_accepted_in_libraries() {
    let src = "//@version=6\nlibrary(\"L\")\nexport type P\n    float x\nexport f(float x) => x\n";
    let errs = compile(src).unwrap_err();
    assert!(
        errs.iter().all(|d| !d.message.contains("export")),
        "{errs:#?}"
    );
}

#[test]
fn method_syntax_on_strings_and_named_constructor_arguments() {
    let v = last(
        "type P
    float x = 1.0
    float y = 2.0
    string tag = \"p\"
p = P.new(y = 5.0)
plot(p.x)
plot(p.y)
s = \"hello\"
plot(s.length())
plot(p.tag.length())
plot(str.length(s.upper()))",
        1,
    );
    assert_vals(&v, &[1.0, 5.0, 5.0, 1.0, 5.0]);
    assert_eq!(
        runtime_error("a = array.from(1, 2, 3)\nplot(a.get(5))", 1),
        "Index 5 is out of bounds. Array size is 3"
    );
}

#[test]
fn str_split_returns_a_string_array() {
    let v = last(
        "parts = str.split(\"a,bb,,c\", \",\")
plot(parts.size())
plot(str.length(parts.get(1)))
plot(str.length(parts.get(2)))
chars = \"xyz\".split(\"\")
plot(chars.size())
plot(chars.get(-1) == \"z\" ? 1 : 0)
plot(str.split(separator = \"-\", string = \"1-2\").size())",
        1,
    );
    assert_vals(&v, &[4.0, 2.0, 0.0, 3.0, 1.0, 2.0]);
    has_error(
        "x = str.split(1, \",\")\nplot(0)",
        "Cannot call 'str.split' with argument 'string' of type",
    );
}
