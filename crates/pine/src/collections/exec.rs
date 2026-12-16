//! Runtime semantics of the collection functions. Arguments arrive in
//! parameter order with defaults filled in and `int` → `float` conversions
//! already applied by the checker.

use std::cmp::Ordering;
use std::collections::VecDeque;

use super::heap::{Heap, Matrix, Obj, PMap, check_matrix, check_size};
use super::linalg::{self, M};
use super::ops::{MPred, Op};
use crate::stdlib;
use crate::types::Value;

type Res<T> = Result<T, String>;

fn arg(a: &[Value], i: usize) -> &Value {
    a.get(i).unwrap_or(&Value::Na)
}

fn int_arg(a: &[Value], i: usize, what: &str) -> Res<i64> {
    match arg(a, i) {
        Value::Int(n) => Ok(*n),
        Value::Float(f) if f.is_finite() => Ok(*f as i64),
        _ => Err(format!("The '{what}' argument is na")),
    }
}

fn opt_int(a: &[Value], i: usize) -> Option<i64> {
    match arg(a, i) {
        Value::Int(n) => Some(*n),
        Value::Float(f) if f.is_finite() => Some(*f as i64),
        _ => None,
    }
}

/// Normalises a possibly negative index (`-1` is the last element).
fn index(i: i64, len: usize) -> Res<usize> {
    let n = len as i64;
    let j = if i < 0 { n + i } else { i };
    if j < 0 || j >= n {
        return Err(format!("Index {i} is out of bounds. Array size is {len}"));
    }
    Ok(j as usize)
}

/// Like [`index`] but `len` itself is allowed (insertion at the end).
fn insert_index(i: i64, len: usize) -> Res<usize> {
    let n = len as i64;
    let j = if i < 0 { n + i } else { i };
    if j < 0 || j > n {
        return Err(format!("Index {i} is out of bounds. Array size is {len}"));
    }
    Ok(j as usize)
}

fn nums<'a>(it: impl Iterator<Item = &'a Value>) -> Vec<f64> {
    it.map(Value::f64).filter(|x| !x.is_nan()).collect()
}

fn mean(xs: &[f64]) -> f64 {
    if xs.is_empty() {
        f64::NAN
    } else {
        xs.iter().sum::<f64>() / xs.len() as f64
    }
}

fn variance(xs: &[f64], biased: bool) -> f64 {
    let n = xs.len();
    if n == 0 || (!biased && n < 2) {
        return f64::NAN;
    }
    let m = mean(xs);
    let ss: f64 = xs.iter().map(|x| (x - m).powi(2)).sum();
    ss / if biased { n as f64 } else { (n - 1) as f64 }
}

fn median(xs: &mut [f64]) -> f64 {
    if xs.is_empty() {
        return f64::NAN;
    }
    xs.sort_by(f64::total_cmp);
    let n = xs.len();
    if n % 2 == 1 {
        xs[n / 2]
    } else {
        (xs[n / 2 - 1] + xs[n / 2]) / 2.0
    }
}

/// Most frequent value; ties go to the smallest one.
fn mode(xs: &mut [f64]) -> f64 {
    if xs.is_empty() {
        return f64::NAN;
    }
    xs.sort_by(f64::total_cmp);
    let (mut best, mut best_n) = (xs[0], 0);
    let mut i = 0;
    while i < xs.len() {
        let mut j = i;
        while j < xs.len() && xs[j] == xs[i] {
            j += 1;
        }
        if j - i > best_n {
            best = xs[i];
            best_n = j - i;
        }
        i = j;
    }
    best
}

/// Back to the element type: integers stay integers.
fn num_out(x: f64, int: bool) -> Value {
    if int && x.is_finite() {
        Value::Int(x as i64)
    } else {
        Value::float(x)
    }
}

/// Sort order: ascending puts `na` last, descending is its reverse.
fn cmp_values(a: &Value, b: &Value) -> Ordering {
    match (a.is_na(), b.is_na()) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        _ => {}
    }
    match (a, b) {
        (Value::Str(x), Value::Str(y)) => x.cmp(y),
        _ => a.f64().total_cmp(&b.f64()),
    }
}

fn descending(order: &Value) -> Res<bool> {
    match order {
        Value::Str(s) if &**s == "descending" => Ok(true),
        Value::Str(s) if &**s == "ascending" => Ok(false),
        Value::Na => Ok(false),
        _ => Err("'order' must be order.ascending or order.descending".to_owned()),
    }
}

fn equal(a: &Value, b: &Value) -> bool {
    if a.is_na() && b.is_na() {
        return true;
    }
    stdlib::binary(crate::ast::BinaryOp::Eq, a, b).is_ok_and(|v| v.truthy())
}

fn to_m(m: &Matrix) -> M {
    M {
        r: m.rows,
        c: m.cols,
        d: m.data.iter().map(Value::f64).collect(),
    }
}

fn from_m(m: &M, int: bool) -> Matrix {
    Matrix {
        rows: m.r,
        cols: m.c,
        data: m.d.iter().map(|&x| num_out(x, int)).collect(),
    }
}

fn mat_index(i: i64, n: usize, what: &str) -> Res<usize> {
    if i < 0 || i as u64 >= n as u64 {
        return Err(format!(
            "The {what} index ({i}) is out of bounds, {what} size is ({n})"
        ));
    }
    Ok(i as usize)
}

fn square(m: &Matrix, fname: &str) -> Res<()> {
    if m.rows != m.cols {
        return Err(format!(
            "'{fname}' needs a square matrix, got {}x{}",
            m.rows, m.cols
        ));
    }
    Ok(())
}

/// Executes one collection operation.
pub(crate) fn exec(op: Op, int: bool, heap: &mut Heap, a: Vec<Value>) -> Res<Value> {
    let id = arg(&a, 0).clone();
    match op {
        // ---------------- arrays ----------------
        Op::ArrNew => {
            let n = int_arg(&a, 0, "size")?;
            if n < 0 {
                return Err("Cannot create an array with a negative size".to_owned());
            }
            check_size(n as usize)?;
            heap.new_array(std::iter::repeat_n(arg(&a, 1).clone(), n as usize).collect())
        }
        Op::ArrFrom => heap.new_array(a.into_iter().collect()),
        Op::Push => {
            let v = arg(&a, 1).clone();
            heap.array_mut(&id, |d| {
                d.push_back(v);
                Ok(())
            })?;
            Ok(Value::Void)
        }
        Op::Unshift => {
            let v = arg(&a, 1).clone();
            heap.array_mut(&id, |d| {
                d.push_front(v);
                Ok(())
            })?;
            Ok(Value::Void)
        }
        Op::Pop => heap.array_mut(&id, |d| {
            d.pop_back()
                .ok_or_else(|| "Cannot use pop() if array is empty".to_owned())
        }),
        Op::Shift => heap.array_mut(&id, |d| {
            d.pop_front()
                .ok_or_else(|| "Cannot use shift() if array is empty".to_owned())
        }),
        Op::Insert => {
            let i = int_arg(&a, 1, "index")?;
            let v = arg(&a, 2).clone();
            heap.array_mut(&id, |d| {
                let j = insert_index(i, d.len())?;
                d.insert(j, v);
                Ok(())
            })?;
            Ok(Value::Void)
        }
        Op::Remove => {
            let i = int_arg(&a, 1, "index")?;
            heap.array_mut(&id, |d| {
                let j = index(i, d.len())?;
                Ok(d.remove(j).unwrap_or(Value::Na))
            })
        }
        Op::Set => {
            let i = int_arg(&a, 1, "index")?;
            let v = arg(&a, 2).clone();
            heap.array_mut(&id, |d| {
                let j = index(i, d.len())?;
                d[j] = v;
                Ok(())
            })?;
            Ok(Value::Void)
        }
        Op::Get => {
            let i = int_arg(&a, 1, "index")?;
            let v = heap.array(&id)?;
            Ok(v.get(index(i, v.len())?).clone())
        }
        Op::First | Op::Last => {
            let v = heap.array(&id)?;
            if v.len() == 0 {
                return Err(format!(
                    "Cannot use {}() if array is empty",
                    if op == Op::First { "first" } else { "last" }
                ));
            }
            Ok(v.get(if op == Op::First { 0 } else { v.len() - 1 }).clone())
        }
        Op::Size => Ok(Value::Int(heap.array(&id)?.len() as i64)),
        Op::Clear => {
            heap.array_mut(&id, |d| {
                d.clear();
                Ok(())
            })?;
            Ok(Value::Void)
        }
        Op::Concat => {
            let other = heap.array(arg(&a, 1))?.to_vec();
            heap.array_mut(&id, |d| {
                d.extend(other);
                Ok(())
            })?;
            Ok(id)
        }
        Op::Copy => {
            let items = heap.array(&id)?.iter().cloned().collect();
            heap.new_array(items)
        }
        Op::Slice => {
            let len = heap.array(&id)?.len();
            let from = int_arg(&a, 1, "index_from")?;
            let to = int_arg(&a, 2, "index_to")?;
            if from < 0 || to < 0 || from as usize > len || to as usize > len {
                return Err("Slice is out of bounds of the parent array".to_owned());
            }
            if from > to {
                return Err("Index 'from' should be less than index 'to'".to_owned());
            }
            heap.slice(&id, from as usize, to as usize)
        }
        Op::Reverse => {
            heap.array_mut(&id, |d| {
                d.make_contiguous().reverse();
                Ok(())
            })?;
            Ok(Value::Void)
        }
        Op::Sort => {
            let desc = descending(arg(&a, 1))?;
            heap.array_mut(&id, |d| {
                let s = d.make_contiguous();
                s.sort_by(cmp_values);
                if desc {
                    s.reverse();
                }
                Ok(())
            })?;
            Ok(Value::Void)
        }
        Op::SortIndices => {
            let desc = descending(arg(&a, 1))?;
            let items = heap.array(&id)?.to_vec();
            let mut idx: Vec<usize> = (0..items.len()).collect();
            idx.sort_by(|&x, &y| cmp_values(&items[x], &items[y]));
            if desc {
                idx.reverse();
            }
            heap.new_array(idx.into_iter().map(|i| Value::Int(i as i64)).collect())
        }
        Op::Includes | Op::IndexOf | Op::LastIndexOf => {
            let v = heap.array(&id)?;
            let x = arg(&a, 1);
            let pos = if op == Op::LastIndexOf {
                v.iter().rposition(|e| equal(e, x))
            } else {
                v.iter().position(|e| equal(e, x))
            };
            Ok(match op {
                Op::Includes => Value::Bool(pos.is_some()),
                _ => Value::Int(pos.map_or(-1, |p| p as i64)),
            })
        }
        Op::BSearch | Op::BSearchLeft | Op::BSearchRight => {
            let v = heap.array(&id)?;
            let x = arg(&a, 1).f64();
            let xs: Vec<f64> = v.iter().map(Value::f64).collect();
            // First index with xs[i] >= x, and first with xs[i] > x.
            let lo = xs.partition_point(|e| *e < x);
            let hi = xs.partition_point(|e| *e <= x);
            let found = lo < hi;
            Ok(Value::Int(match op {
                Op::BSearch if found => lo as i64,
                Op::BSearch => -1,
                Op::BSearchLeft if found => lo as i64,
                Op::BSearchLeft => lo as i64 - 1,
                _ if found => hi as i64 - 1,
                _ => hi as i64,
            }))
        }
        Op::Fill => {
            let v = arg(&a, 1).clone();
            let from = opt_int(&a, 2).unwrap_or(0);
            let to = opt_int(&a, 3);
            heap.array_mut(&id, |d| {
                let n = d.len() as i64;
                let from = from.clamp(0, n) as usize;
                let to = to.unwrap_or(n).clamp(0, n) as usize;
                for x in d.range_mut(from..to.max(from)) {
                    *x = v.clone();
                }
                Ok(())
            })?;
            Ok(Value::Void)
        }
        Op::Join => {
            let sep = match arg(&a, 1) {
                Value::Str(s) => s.to_string(),
                _ => String::new(),
            };
            let parts: Vec<String> = heap.array(&id)?.iter().map(stdlib::to_string).collect();
            Ok(Value::str(&parts.join(&sep)))
        }
        Op::StrSplit => {
            let (Value::Str(s), Value::Str(sep)) = (&id, arg(&a, 1)) else {
                return Ok(Value::Na);
            };
            // An empty separator splits into characters.
            let parts: VecDeque<Value> = if sep.is_empty() {
                s.chars()
                    .map(|c| Value::str(c.encode_utf8(&mut [0; 4])))
                    .collect()
            } else {
                s.split(&**sep).map(Value::str).collect()
            };
            check_size(parts.len())?;
            heap.new_array(parts)
        }
        Op::ArrToString => {
            let parts: Vec<String> = heap.array(&id)?.iter().map(stdlib::to_string).collect();
            Ok(Value::str(&format!("[{}]", parts.join(", "))))
        }
        Op::Min | Op::Max => {
            let mut xs = nums(heap.array(&id)?.iter());
            let nth = opt_int(&a, 1).unwrap_or(0);
            xs.sort_by(f64::total_cmp);
            if op == Op::Max {
                xs.reverse();
            }
            Ok(if nth < 0 || nth as usize >= xs.len() {
                Value::Na
            } else {
                num_out(xs[nth as usize], int)
            })
        }
        Op::Sum => {
            let xs = nums(heap.array(&id)?.iter());
            if xs.is_empty() {
                return Ok(Value::Na);
            }
            if int {
                let s = heap
                    .array(&id)?
                    .iter()
                    .filter_map(|v| match v {
                        Value::Int(i) => Some(*i),
                        _ => None,
                    })
                    .fold(0i64, i64::wrapping_add);
                return Ok(Value::Int(s));
            }
            Ok(Value::float(xs.iter().sum()))
        }
        Op::Avg => Ok(Value::float(mean(&nums(heap.array(&id)?.iter())))),
        Op::Median => Ok(Value::float(median(&mut nums(heap.array(&id)?.iter())))),
        Op::Mode => Ok(num_out(mode(&mut nums(heap.array(&id)?.iter())), int)),
        Op::Range => {
            let xs = nums(heap.array(&id)?.iter());
            if xs.is_empty() {
                return Ok(Value::Na);
            }
            let mx = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let mn = xs.iter().copied().fold(f64::INFINITY, f64::min);
            Ok(num_out(mx - mn, int))
        }
        Op::Stdev | Op::Variance => {
            let biased = !matches!(arg(&a, 1), Value::Bool(false));
            let v = variance(&nums(heap.array(&id)?.iter()), biased);
            Ok(Value::float(if op == Op::Stdev { v.sqrt() } else { v }))
        }
        Op::Covariance => {
            let biased = !matches!(arg(&a, 2), Value::Bool(false));
            let x: Vec<f64> = heap.array(&id)?.iter().map(Value::f64).collect();
            let y: Vec<f64> = heap.array(arg(&a, 1))?.iter().map(Value::f64).collect();
            if x.len() != y.len() {
                return Err(format!(
                    "array.covariance: the arrays have different sizes ({} and {})",
                    x.len(),
                    y.len()
                ));
            }
            let pairs: Vec<(f64, f64)> = x
                .into_iter()
                .zip(y)
                .filter(|(a, b)| !a.is_nan() && !b.is_nan())
                .collect();
            let n = pairs.len();
            if n == 0 || (!biased && n < 2) {
                return Ok(Value::Na);
            }
            let mx = pairs.iter().map(|p| p.0).sum::<f64>() / n as f64;
            let my = pairs.iter().map(|p| p.1).sum::<f64>() / n as f64;
            let s: f64 = pairs.iter().map(|(a, b)| (a - mx) * (b - my)).sum();
            Ok(Value::float(
                s / if biased { n as f64 } else { (n - 1) as f64 },
            ))
        }
        Op::PctNearest | Op::PctLinear => {
            let mut xs = nums(heap.array(&id)?.iter());
            let p = arg(&a, 1).f64();
            if xs.is_empty() || !(0.0..=100.0).contains(&p) {
                return Ok(Value::Na);
            }
            xs.sort_by(f64::total_cmp);
            let n = xs.len();
            if op == Op::PctNearest {
                let rank = (p / 100.0 * n as f64).ceil() as usize;
                return Ok(num_out(xs[rank.max(1) - 1], int));
            }
            let pos = p / 100.0 * (n - 1) as f64;
            let lo = pos.floor() as usize;
            let hi = (lo + 1).min(n - 1);
            Ok(Value::float(xs[lo] + (xs[hi] - xs[lo]) * (pos - lo as f64)))
        }
        Op::PercentRank => {
            let v = heap.array(&id)?;
            let i = index(int_arg(&a, 1, "index")?, v.len())?;
            let x = v.get(i).f64();
            if x.is_nan() || v.len() < 2 {
                return Ok(Value::Na);
            }
            let le = v
                .iter()
                .enumerate()
                .filter(|(j, e)| *j != i && e.f64() <= x)
                .count();
            Ok(Value::float(le as f64 / (v.len() - 1) as f64 * 100.0))
        }
        Op::Standardize => {
            let v: Vec<f64> = heap.array(&id)?.iter().map(Value::f64).collect();
            let xs: Vec<f64> = v.iter().copied().filter(|x| !x.is_nan()).collect();
            let (m, sd) = (mean(&xs), variance(&xs, true).sqrt());
            heap.new_array(v.iter().map(|x| Value::float((x - m) / sd)).collect())
        }
        Op::Abs => {
            let items = heap
                .array(&id)?
                .iter()
                .map(|v| match v {
                    Value::Int(i) => Value::Int(i.wrapping_abs()),
                    v => Value::float(v.f64().abs()),
                })
                .collect();
            heap.new_array(items)
        }
        Op::Every => Ok(Value::Bool(heap.array(&id)?.iter().all(Value::truthy))),
        Op::Some => Ok(Value::Bool(heap.array(&id)?.iter().any(Value::truthy))),
        // ---------------- matrices ----------------
        Op::MNew => {
            let r = int_arg(&a, 0, "rows")?;
            let c = int_arg(&a, 1, "columns")?;
            if r < 0 || c < 0 {
                return Err("Cannot create a matrix with a negative size".to_owned());
            }
            let (r, c) = (r as usize, c as usize);
            check_matrix(r.saturating_mul(c))?;
            heap.new_matrix(Matrix::new(r, c, arg(&a, 2).clone()))
        }
        Op::MRow | Op::MCol => {
            let m = heap.matrix(&id)?;
            let items: VecDeque<Value> = if op == Op::MRow {
                let r = mat_index(int_arg(&a, 1, "row")?, m.rows, "row")?;
                m.data[r * m.cols..(r + 1) * m.cols]
                    .iter()
                    .cloned()
                    .collect()
            } else {
                let c = mat_index(int_arg(&a, 1, "column")?, m.cols, "column")?;
                (0..m.rows).map(|r| m.at(r, c).clone()).collect()
            };
            heap.new_array(items)
        }
        Op::MGet => {
            let m = heap.matrix(&id)?;
            let r = mat_index(int_arg(&a, 1, "row")?, m.rows, "row")?;
            let c = mat_index(int_arg(&a, 2, "column")?, m.cols, "column")?;
            Ok(m.at(r, c).clone())
        }
        Op::MSet => {
            let v = arg(&a, 3).clone();
            let (ri, ci) = (int_arg(&a, 1, "row")?, int_arg(&a, 2, "column")?);
            let m = heap.matrix_mut(&id)?;
            let r = mat_index(ri, m.rows, "row")?;
            let c = mat_index(ci, m.cols, "column")?;
            let cols = m.cols;
            m.data[r * cols + c] = v;
            Ok(Value::Void)
        }
        Op::MRows => Ok(Value::Int(heap.matrix(&id)?.rows as i64)),
        Op::MCols => Ok(Value::Int(heap.matrix(&id)?.cols as i64)),
        Op::MCount => {
            let m = heap.matrix(&id)?;
            Ok(Value::Int((m.rows * m.cols) as i64))
        }
        Op::MAddRow | Op::MAddCol => {
            let row = op == Op::MAddRow;
            let items = match arg(&a, 2) {
                Value::Na => None,
                v => Some(heap.array(v)?.to_vec()),
            };
            let pos = opt_int(&a, 1);
            let m = heap.matrix_mut(&id)?;
            let (count, other) = if row {
                (m.rows, m.cols)
            } else {
                (m.cols, m.rows)
            };
            let at = pos.unwrap_or(count as i64);
            if at < 0 || at as usize > count {
                let what = if row { "row" } else { "column" };
                return Err(format!(
                    "The {what} index ({at}) is out of bounds, {what} size is ({count})"
                ));
            }
            let at = at as usize;
            let empty = m.rows == 0 && m.cols == 0;
            let items = match items {
                Some(it) if empty || it.len() == other => it,
                Some(it) => {
                    return Err(format!(
                        "The array size ({}) does not match the matrix {} size ({other})",
                        it.len(),
                        if row { "row" } else { "column" }
                    ));
                }
                None => vec![Value::Na; other],
            };
            check_matrix(m.rows * m.cols + items.len())?;
            if empty {
                *m = if row {
                    Matrix {
                        rows: 1,
                        cols: items.len(),
                        data: items,
                    }
                } else {
                    Matrix {
                        rows: items.len(),
                        cols: 1,
                        data: items,
                    }
                };
            } else if row {
                let start = at * m.cols;
                m.data.splice(start..start, items);
                m.rows += 1;
            } else {
                let cols = m.cols;
                let mut data = Vec::with_capacity(m.data.len() + m.rows);
                for (r, x) in items.into_iter().enumerate() {
                    data.extend_from_slice(&m.data[r * cols..r * cols + at]);
                    data.push(x);
                    data.extend_from_slice(&m.data[r * cols + at..(r + 1) * cols]);
                }
                m.data = data;
                m.cols += 1;
            }
            Ok(Value::Void)
        }
        Op::MRemoveRow | Op::MRemoveCol => {
            let row = op == Op::MRemoveRow;
            let pos = opt_int(&a, 1);
            let m = heap.matrix_mut(&id)?;
            let count = if row { m.rows } else { m.cols };
            let what = if row { "row" } else { "column" };
            let at = mat_index(pos.unwrap_or(count as i64 - 1), count, what)?;
            let removed: VecDeque<Value> = if row {
                let cols = m.cols;
                let out = m.data.drain(at * cols..(at + 1) * cols).collect();
                m.rows -= 1;
                out
            } else {
                let cols = m.cols;
                let mut out = VecDeque::new();
                let mut data = Vec::with_capacity(m.data.len());
                for (i, x) in m.data.drain(..).enumerate() {
                    if i % cols == at {
                        out.push_back(x);
                    } else {
                        data.push(x);
                    }
                }
                m.data = data;
                m.cols -= 1;
                out
            };
            if m.rows == 0 || m.cols == 0 {
                *m = Matrix::default();
            }
            heap.new_array(removed)
        }
        Op::MSwapRows | Op::MSwapCols => {
            let (x, y) = (int_arg(&a, 1, "index")?, int_arg(&a, 2, "index")?);
            let m = heap.matrix_mut(&id)?;
            let cols = m.cols;
            if op == Op::MSwapRows {
                let (x, y) = (mat_index(x, m.rows, "row")?, mat_index(y, m.rows, "row")?);
                for c in 0..cols {
                    m.data.swap(x * cols + c, y * cols + c);
                }
            } else {
                let (x, y) = (mat_index(x, cols, "column")?, mat_index(y, cols, "column")?);
                for r in 0..m.rows {
                    m.data.swap(r * cols + x, r * cols + y);
                }
            }
            Ok(Value::Void)
        }
        Op::MFill => {
            let v = arg(&a, 1).clone();
            let m = heap.matrix_mut(&id)?;
            let (r0, r1) = (opt_int(&a, 2).unwrap_or(0), opt_int(&a, 3));
            let (c0, c1) = (opt_int(&a, 4).unwrap_or(0), opt_int(&a, 5));
            let clamp = |x: i64, n: usize| x.clamp(0, n as i64) as usize;
            let (r0, r1) = (
                clamp(r0, m.rows),
                clamp(r1.unwrap_or(m.rows as i64), m.rows),
            );
            let (c0, c1) = (
                clamp(c0, m.cols),
                clamp(c1.unwrap_or(m.cols as i64), m.cols),
            );
            let cols = m.cols;
            for r in r0..r1 {
                for c in c0..c1 {
                    m.data[r * cols + c] = v.clone();
                }
            }
            Ok(Value::Void)
        }
        Op::MCopy => {
            let m = heap.matrix(&id)?.clone();
            heap.new_matrix(m)
        }
        Op::MSub => {
            let m = heap.matrix(&id)?;
            let (r0, r1) = (opt_int(&a, 1).unwrap_or(0), opt_int(&a, 2));
            let (c0, c1) = (opt_int(&a, 3).unwrap_or(0), opt_int(&a, 4));
            let r1 = r1.unwrap_or(m.rows as i64);
            let c1 = c1.unwrap_or(m.cols as i64);
            if r0 < 0 || c0 < 0 || r1 as u64 > m.rows as u64 || c1 as u64 > m.cols as u64 {
                return Err("The submatrix is out of bounds of the matrix".to_owned());
            }
            if r0 >= r1 || c0 >= c1 {
                return Err(
                    "The 'from' index of a submatrix must be less than its 'to' index".to_owned(),
                );
            }
            let (r0, r1, c0, c1) = (r0 as usize, r1 as usize, c0 as usize, c1 as usize);
            let mut data = Vec::with_capacity((r1 - r0) * (c1 - c0));
            for r in r0..r1 {
                data.extend_from_slice(&m.data[r * m.cols + c0..r * m.cols + c1]);
            }
            heap.new_matrix(Matrix {
                rows: r1 - r0,
                cols: c1 - c0,
                data,
            })
        }
        Op::MReshape => {
            let (r, c) = (int_arg(&a, 1, "rows")?, int_arg(&a, 2, "columns")?);
            let m = heap.matrix_mut(&id)?;
            if r < 0 || c < 0 || (r as usize) * (c as usize) != m.data.len() {
                return Err(format!(
                    "Cannot reshape a matrix of {} elements to {r}x{c}",
                    m.data.len()
                ));
            }
            m.rows = r as usize;
            m.cols = c as usize;
            Ok(Value::Void)
        }
        Op::MReverse => {
            heap.matrix_mut(&id)?.data.reverse();
            Ok(Value::Void)
        }
        Op::MTranspose => {
            let m = heap.matrix(&id)?;
            let mut data = Vec::with_capacity(m.data.len());
            for c in 0..m.cols {
                for r in 0..m.rows {
                    data.push(m.at(r, c).clone());
                }
            }
            let t = Matrix {
                rows: m.cols,
                cols: m.rows,
                data,
            };
            heap.new_matrix(t)
        }
        Op::MConcat => {
            let other = heap.matrix(arg(&a, 1))?.clone();
            let m = heap.matrix_mut(&id)?;
            if m.data.is_empty() {
                *m = other;
            } else if !other.data.is_empty() {
                if other.cols != m.cols {
                    return Err(format!(
                        "matrix.concat: the matrices have different numbers of columns ({} and {})",
                        m.cols, other.cols
                    ));
                }
                check_matrix(m.data.len() + other.data.len())?;
                m.data.extend(other.data);
                m.rows += other.rows;
            }
            Ok(id)
        }
        Op::MSort => {
            let desc = descending(arg(&a, 2))?;
            let col = int_arg(&a, 1, "column")?;
            let m = heap.matrix_mut(&id)?;
            let c = mat_index(col, m.cols, "column")?;
            let cols = m.cols;
            let mut rows: Vec<Vec<Value>> =
                m.data.chunks(cols.max(1)).map(<[Value]>::to_vec).collect();
            rows.sort_by(|x, y| cmp_values(&x[c], &y[c]));
            if desc {
                rows.reverse();
            }
            m.data = rows.into_iter().flatten().collect();
            Ok(Value::Void)
        }
        Op::MSum | Op::MDiff | Op::MSumS | Op::MDiffS | Op::MMultS => {
            let m = heap.matrix(&id)?;
            let mut out = to_m(m);
            if matches!(op, Op::MSum | Op::MDiff) {
                let o = heap.matrix(arg(&a, 1))?;
                if (o.rows, o.cols) != (m.rows, m.cols) {
                    return Err(format!(
                        "The matrices must have the same size ({}x{} and {}x{})",
                        m.rows, m.cols, o.rows, o.cols
                    ));
                }
                for (x, y) in out.d.iter_mut().zip(&o.data) {
                    *x = if op == Op::MSum {
                        *x + y.f64()
                    } else {
                        *x - y.f64()
                    };
                }
            } else {
                let s = arg(&a, 1).f64();
                for x in &mut out.d {
                    *x = match op {
                        Op::MSumS => *x + s,
                        Op::MDiffS => *x - s,
                        _ => *x * s,
                    };
                }
            }
            heap.new_matrix(from_m(&out, int))
        }
        Op::MMult | Op::MKron => {
            let x = to_m(heap.matrix(&id)?);
            let y = to_m(heap.matrix(arg(&a, 1))?);
            let out = if op == Op::MMult {
                if x.c != y.r {
                    return Err(format!(
                        "Cannot multiply a {}x{} matrix by a {}x{} matrix",
                        x.r, x.c, y.r, y.c
                    ));
                }
                x.mul(&y)
            } else {
                let mut k = M::zeros(x.r * y.r, x.c * y.c);
                for i in 0..x.r {
                    for j in 0..x.c {
                        for p in 0..y.r {
                            for q in 0..y.c {
                                k.d[(i * y.r + p) * k.c + j * y.c + q] = x.at(i, j) * y.at(p, q);
                            }
                        }
                    }
                }
                k
            };
            check_matrix(out.d.len())?;
            heap.new_matrix(from_m(&out, int))
        }
        Op::MMultV => {
            let x = to_m(heap.matrix(&id)?);
            let v: Vec<f64> = heap.array(arg(&a, 1))?.iter().map(Value::f64).collect();
            if v.len() != x.c {
                return Err(format!(
                    "Cannot multiply a {}x{} matrix by an array of size {}",
                    x.r,
                    x.c,
                    v.len()
                ));
            }
            let out = (0..x.r)
                .map(|i| num_out((0..x.c).map(|j| x.at(i, j) * v[j]).sum(), int))
                .collect();
            heap.new_array(out)
        }
        Op::MPow => {
            let m = heap.matrix(&id)?;
            square(m, "matrix.pow")?;
            let p = int_arg(&a, 1, "power")?;
            if p < 0 {
                return Err("matrix.pow: the power cannot be negative".to_owned());
            }
            let base = to_m(m);
            let mut out = M::identity(base.r);
            for _ in 0..p {
                out = out.mul(&base);
            }
            heap.new_matrix(from_m(&out, int))
        }
        Op::MDet => {
            let m = heap.matrix(&id)?;
            square(m, "matrix.det")?;
            Ok(Value::float(linalg::det(&to_m(m))))
        }
        Op::MInv => {
            let m = heap.matrix(&id)?;
            square(m, "matrix.inv")?;
            let x = to_m(m);
            let out = linalg::inv(&x).unwrap_or_else(|| M {
                r: x.r,
                c: x.c,
                d: vec![f64::NAN; x.d.len()],
            });
            heap.new_matrix(from_m(&out, false))
        }
        Op::MPinv => {
            let out = linalg::pinv(&to_m(heap.matrix(&id)?));
            heap.new_matrix(from_m(&out, false))
        }
        Op::MRank => Ok(Value::Int(linalg::rank(&to_m(heap.matrix(&id)?)) as i64)),
        Op::MTrace => {
            let m = heap.matrix(&id)?;
            square(m, "matrix.trace")?;
            let t = (0..m.rows).map(|i| m.at(i, i).f64()).sum();
            Ok(num_out(t, int))
        }
        Op::MEigenvalues | Op::MEigenvectors => {
            let m = heap.matrix(&id)?;
            square(
                m,
                if op == Op::MEigenvalues {
                    "matrix.eigenvalues"
                } else {
                    "matrix.eigenvectors"
                },
            )?;
            let (vals, vecs) = linalg::eigen(&to_m(m));
            if op == Op::MEigenvalues {
                heap.new_array(vals.into_iter().map(Value::float).collect())
            } else {
                heap.new_matrix(from_m(&vecs, false))
            }
        }
        Op::MAvg | Op::MMin | Op::MMax | Op::MMedian | Op::MMode => {
            let mut xs = nums(heap.matrix(&id)?.data.iter());
            if xs.is_empty() {
                return Ok(Value::Na);
            }
            Ok(match op {
                Op::MAvg => Value::float(mean(&xs)),
                Op::MMin => num_out(xs.iter().copied().fold(f64::INFINITY, f64::min), int),
                Op::MMax => num_out(xs.iter().copied().fold(f64::NEG_INFINITY, f64::max), int),
                Op::MMedian => Value::float(median(&mut xs)),
                _ => num_out(mode(&mut xs), int),
            })
        }
        Op::MIs(p) => Ok(Value::Bool(predicate(p, heap.matrix(&id)?))),
        // ---------------- maps ----------------
        Op::MapNew => Ok(heap.alloc(Obj::Map(PMap::default()))),
        Op::MapPut => {
            let (k, v) = (arg(&a, 1).clone(), arg(&a, 2).clone());
            Ok(heap.map_mut(&id)?.put(k, v)?.unwrap_or(Value::Na))
        }
        Op::MapGet => Ok(heap.map(&id)?.get(arg(&a, 1)).cloned().unwrap_or(Value::Na)),
        Op::MapContains => Ok(Value::Bool(heap.map(&id)?.contains(arg(&a, 1)))),
        Op::MapRemove => Ok(heap.map_mut(&id)?.remove(arg(&a, 1)).unwrap_or(Value::Na)),
        Op::MapKeys | Op::MapValues => {
            let items = heap
                .map(&id)?
                .iter()
                .map(|(k, v)| {
                    if op == Op::MapKeys {
                        k.clone()
                    } else {
                        v.clone()
                    }
                })
                .collect();
            heap.new_array(items)
        }
        Op::MapSize => Ok(Value::Int(heap.map(&id)?.len() as i64)),
        Op::MapClear => {
            heap.map_mut(&id)?.clear();
            Ok(Value::Void)
        }
        Op::MapCopy => {
            let m = heap.map(&id)?.clone();
            Ok(heap.alloc(Obj::Map(m)))
        }
        Op::MapPutAll => {
            let pairs: Vec<(Value, Value)> = heap
                .map(arg(&a, 1))?
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            let m = heap.map_mut(&id)?;
            for (k, v) in pairs {
                m.put(k, v)?;
            }
            Ok(Value::Void)
        }
        // ---------------- objects ----------------
        Op::UdtCopy => match heap.get(&id) {
            Some(Obj::Udt(u)) => {
                let u = u.clone();
                Ok(heap.alloc(Obj::Udt(u)))
            }
            _ => Ok(Value::Na),
        },
    }
}

fn predicate(p: MPred, m: &Matrix) -> bool {
    let sq = m.rows == m.cols && m.rows > 0;
    let x = |r: usize, c: usize| m.at(r, c).f64();
    let all = |f: &dyn Fn(usize, usize) -> bool| (0..m.rows).all(|r| (0..m.cols).all(|c| f(r, c)));
    match p {
        MPred::Square => m.rows == m.cols,
        MPred::Zero => !m.data.is_empty() && all(&|r, c| x(r, c) == 0.0),
        MPred::Binary => !m.data.is_empty() && all(&|r, c| x(r, c) == 0.0 || x(r, c) == 1.0),
        MPred::Identity => sq && all(&|r, c| x(r, c) == if r == c { 1.0 } else { 0.0 }),
        MPred::Diagonal => sq && all(&|r, c| r == c || x(r, c) == 0.0),
        MPred::Antidiagonal => sq && all(&|r, c| r + c == m.cols - 1 || x(r, c) == 0.0),
        MPred::Symmetric => sq && all(&|r, c| x(r, c) == x(c, r)),
        MPred::Antisymmetric => sq && all(&|r, c| x(r, c) == -x(c, r)),
        MPred::Triangular => {
            sq && (all(&|r, c| c <= r || x(r, c) == 0.0) || all(&|r, c| c >= r || x(r, c) == 0.0))
        }
        MPred::Stochastic => {
            sq && all(&|r, c| x(r, c) >= 0.0)
                && (0..m.rows)
                    .all(|r| ((0..m.cols).map(|c| x(r, c)).sum::<f64>() - 1.0).abs() < 1e-9)
        }
    }
}
