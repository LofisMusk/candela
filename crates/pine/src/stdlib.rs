//! Pure built-ins (`math.*`, `str.*`, `color.*`, `nz`, `na`, casts) and the
//! operators. Every function takes its arguments in parameter order; `na`
//! inputs give `na` unless the Pine reference says otherwise.

use std::sync::Arc;

use crate::ast::BinaryOp;
use crate::types::Value;

type R = Result<Value, String>;

fn num(v: &Value) -> f64 {
    v.f64()
}

fn int_of(v: &Value) -> Option<i64> {
    match v {
        Value::Int(i) => Some(*i),
        Value::Float(f) if f.is_finite() => Some(*f as i64),
        _ => None,
    }
}

fn s(v: &Value) -> Option<&str> {
    match v {
        Value::Str(s) => Some(s),
        _ => None,
    }
}

fn arg(args: &[Value], i: usize) -> &Value {
    args.get(i).unwrap_or(&Value::Na)
}

// ---------- operators ----------

/// Applies a binary operator (`and`/`or` are handled by the runtime).
pub(crate) fn binary(op: BinaryOp, a: &Value, b: &Value) -> R {
    use BinaryOp::*;
    match op {
        Eq | Ne => {
            if a.is_na() || b.is_na() {
                return Ok(Value::Bool(false));
            }
            let eq = match (a, b) {
                (Value::Int(_) | Value::Float(_), Value::Int(_) | Value::Float(_)) => {
                    if let (Value::Int(x), Value::Int(y)) = (a, b) {
                        x == y
                    } else {
                        num(a) == num(b)
                    }
                }
                _ => a == b,
            };
            Ok(Value::Bool(if op == Eq { eq } else { !eq }))
        }
        Lt | Le | Gt | Ge => {
            let (x, y) = (num(a), num(b));
            let r = match op {
                Lt => x < y,
                Le => x <= y,
                Gt => x > y,
                _ => x >= y,
            };
            Ok(Value::Bool(r))
        }
        And => Ok(Value::Bool(a.truthy() && b.truthy())),
        Or => Ok(Value::Bool(a.truthy() || b.truthy())),
        Add if matches!(a, Value::Str(_)) || matches!(b, Value::Str(_)) => match (s(a), s(b)) {
            (Some(x), Some(y)) => Ok(Value::Str(Arc::from(format!("{x}{y}")))),
            _ => Ok(Value::Na),
        },
        Add | Sub | Mul | Div | Rem => {
            if a.is_na() || b.is_na() {
                return Ok(Value::Na);
            }
            if let (Value::Int(x), Value::Int(y)) = (a, b) {
                let (x, y) = (*x, *y);
                return Ok(match op {
                    Add => Value::Int(x.wrapping_add(y)),
                    Sub => Value::Int(x.wrapping_sub(y)),
                    Mul => Value::Int(x.wrapping_mul(y)),
                    Div if y == 0 => Value::Na,
                    Div => Value::float(x as f64 / y as f64),
                    _ if y == 0 => Value::Na,
                    _ => Value::Int(x.wrapping_rem(y)),
                });
            }
            let (x, y) = (num(a), num(b));
            Ok(Value::float(match op {
                Add => x + y,
                Sub => x - y,
                Mul => x * y,
                Div if y == 0.0 => f64::NAN,
                Div => x / y,
                _ if y == 0.0 => f64::NAN,
                _ => x % y,
            }))
        }
    }
}

pub(crate) fn neg(v: &Value) -> Value {
    match v {
        Value::Int(i) => Value::Int(i.wrapping_neg()),
        Value::Float(f) => Value::float(-f),
        _ => Value::Na,
    }
}

// ---------- core ----------

pub(crate) fn na(a: &[Value]) -> R {
    Ok(Value::Bool(arg(a, 0).is_na()))
}

pub(crate) fn nz_int(a: &[Value]) -> R {
    Ok(if arg(a, 0).is_na() {
        Value::Int(0)
    } else {
        arg(a, 0).clone()
    })
}

pub(crate) fn nz_float(a: &[Value]) -> R {
    Ok(if arg(a, 0).is_na() {
        Value::Float(0.0)
    } else {
        arg(a, 0).clone()
    })
}

pub(crate) fn nz2(a: &[Value]) -> R {
    Ok(if arg(a, 0).is_na() {
        arg(a, 1).clone()
    } else {
        arg(a, 0).clone()
    })
}

pub(crate) fn ident(a: &[Value]) -> R {
    Ok(arg(a, 0).clone())
}

pub(crate) fn to_int(a: &[Value]) -> R {
    Ok(int_of(arg(a, 0)).map_or(Value::Na, Value::Int))
}

pub(crate) fn to_float(a: &[Value]) -> R {
    Ok(Value::float(num(arg(a, 0))))
}

pub(crate) fn to_bool(a: &[Value]) -> R {
    let x = num(arg(a, 0));
    Ok(Value::Bool(!x.is_nan() && x != 0.0))
}

// ---------- math ----------

fn map_f(a: &[Value], f: impl Fn(f64) -> f64) -> R {
    Ok(Value::float(f(num(arg(a, 0)))))
}

pub(crate) fn abs(a: &[Value]) -> R {
    Ok(match arg(a, 0) {
        Value::Int(i) => Value::Int(i.wrapping_abs()),
        v => Value::float(num(v).abs()),
    })
}

pub(crate) fn sign(a: &[Value]) -> R {
    map_f(a, |x| {
        if x > 0.0 {
            1.0
        } else if x < 0.0 {
            -1.0
        } else {
            x
        }
    })
}

fn to_int_val(x: f64) -> Value {
    if x.is_finite() {
        Value::Int(x as i64)
    } else {
        Value::Na
    }
}

pub(crate) fn ceil(a: &[Value]) -> R {
    Ok(to_int_val(num(arg(a, 0)).ceil()))
}

pub(crate) fn floor(a: &[Value]) -> R {
    Ok(to_int_val(num(arg(a, 0)).floor()))
}

pub(crate) fn round(a: &[Value]) -> R {
    Ok(to_int_val(num(arg(a, 0)).round()))
}

pub(crate) fn round_prec(a: &[Value]) -> R {
    let p = int_of(arg(a, 1)).unwrap_or(0).clamp(0, 15) as i32;
    let m = 10f64.powi(p);
    map_f(a, |x| (x * m).round() / m)
}

pub(crate) fn sqrt(a: &[Value]) -> R {
    map_f(a, f64::sqrt)
}

pub(crate) fn pow(a: &[Value]) -> R {
    Ok(Value::float(num(arg(a, 0)).powf(num(arg(a, 1)))))
}

pub(crate) fn exp(a: &[Value]) -> R {
    map_f(a, f64::exp)
}

pub(crate) fn ln(a: &[Value]) -> R {
    map_f(a, f64::ln)
}

pub(crate) fn log10(a: &[Value]) -> R {
    map_f(a, f64::log10)
}

pub(crate) fn sin(a: &[Value]) -> R {
    map_f(a, f64::sin)
}

pub(crate) fn cos(a: &[Value]) -> R {
    map_f(a, f64::cos)
}

pub(crate) fn tan(a: &[Value]) -> R {
    map_f(a, f64::tan)
}

pub(crate) fn asin(a: &[Value]) -> R {
    map_f(a, f64::asin)
}

pub(crate) fn acos(a: &[Value]) -> R {
    map_f(a, f64::acos)
}

pub(crate) fn atan(a: &[Value]) -> R {
    map_f(a, f64::atan)
}

pub(crate) fn todegrees(a: &[Value]) -> R {
    map_f(a, f64::to_degrees)
}

pub(crate) fn toradians(a: &[Value]) -> R {
    map_f(a, f64::to_radians)
}

fn fold_minmax(a: &[Value], pick_max: bool) -> R {
    if a.iter().any(Value::is_na) {
        return Ok(Value::Na);
    }
    if a.iter().all(|v| matches!(v, Value::Int(_))) {
        let it = a.iter().filter_map(int_of);
        return Ok(if pick_max { it.max() } else { it.min() }.map_or(Value::Na, Value::Int));
    }
    let it = a.iter().map(num);
    Ok(Value::float(if pick_max {
        it.fold(f64::NEG_INFINITY, f64::max)
    } else {
        it.fold(f64::INFINITY, f64::min)
    }))
}

pub(crate) fn max(a: &[Value]) -> R {
    fold_minmax(a, true)
}

pub(crate) fn min(a: &[Value]) -> R {
    fold_minmax(a, false)
}

pub(crate) fn avg(a: &[Value]) -> R {
    if a.is_empty() || a.iter().any(Value::is_na) {
        return Ok(Value::Na);
    }
    Ok(Value::float(
        a.iter().map(num).sum::<f64>() / a.len() as f64,
    ))
}

/// `math.round_to_mintick`: rounds to the nearest multiple of `mintick`.
pub(crate) fn round_to(x: f64, mintick: f64) -> Value {
    if mintick > 0.0 {
        Value::float((x / mintick).round() * mintick)
    } else {
        Value::float(x)
    }
}

// ---------- str ----------

/// Default number formatting: integers without decimals, floats with up to
/// 10 significant decimals and no trailing zeros.
pub(crate) fn fmt_num(x: f64) -> String {
    if x.is_nan() {
        return "NaN".to_owned();
    }
    if x.fract() == 0.0 && x.abs() < 1e15 {
        return format!("{}", x as i64);
    }
    trim_zeros(format!("{x:.10}"))
}

fn trim_zeros(mut s: String) -> String {
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    s
}

/// Formats with a `#.##` / `0.00` style pattern or a `format.*` name.
pub(crate) fn fmt_pattern(x: f64, pattern: &str) -> String {
    if x.is_nan() {
        return "NaN".to_owned();
    }
    match pattern {
        "percent" => return format!("{}%", fmt_pattern(x, "#.##")),
        "mintick" | "price" => return fmt_pattern(x, "0.00"),
        "volume" => {
            let (div, suf) = match x.abs() {
                v if v >= 1e9 => (1e9, "B"),
                v if v >= 1e6 => (1e6, "M"),
                v if v >= 1e3 => (1e3, "K"),
                _ => (1.0, ""),
            };
            return format!("{}{suf}", fmt_pattern(x / div, "#.###"));
        }
        "integer" => return format!("{}", x.round() as i64),
        "inherit" | "" => return fmt_num(x),
        _ => {}
    }
    let (prefix, pat, suffix) = split_pattern(pattern);
    let (keep, opt) = match pat.split_once('.') {
        Some((_, dec)) => (
            dec.chars().filter(|c| *c == '0').count(),
            dec.chars().filter(|c| *c == '#').count(),
        ),
        None => (0, 0),
    };
    let mut out = format!("{x:.*}", keep + opt);
    if opt > 0 {
        let min_len = out.find('.').map_or(out.len(), |d| d + 1 + keep);
        while out.len() > min_len && out.ends_with('0') {
            out.pop();
        }
        if out.ends_with('.') {
            out.pop();
        }
    }
    format!("{prefix}{out}{suffix}")
}

fn split_pattern(p: &str) -> (&str, &str, &str) {
    let start = p.find(['#', '0', '.']).unwrap_or(p.len());
    let end = p.rfind(['#', '0', '.']).map_or(start, |e| e + 1);
    (&p[..start], &p[start..end.max(start)], &p[end.max(start)..])
}

pub(crate) fn to_string(v: &Value) -> String {
    match v {
        Value::Na => "NaN".to_owned(),
        Value::Bool(b) => b.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => fmt_num(*f),
        Value::Str(s) => s.to_string(),
        Value::Color(c) => format!("#{c:08X}"),
        Value::Id(i) => i.to_string(),
        Value::Tuple(items) => {
            let parts: Vec<String> = items.iter().map(to_string).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Void => String::new(),
    }
}

pub(crate) fn tostring(a: &[Value]) -> R {
    Ok(Value::str(&to_string(arg(a, 0))))
}

pub(crate) fn tostring_fmt(a: &[Value]) -> R {
    let Some(pat) = s(arg(a, 1)) else {
        return tostring(a);
    };
    Ok(Value::str(&fmt_pattern(num(arg(a, 0)), pat)))
}

pub(crate) fn tonumber(a: &[Value]) -> R {
    Ok(s(arg(a, 0))
        .and_then(|t| t.trim().parse::<f64>().ok())
        .map_or(Value::Na, Value::float))
}

fn str1(a: &[Value], f: impl Fn(&str) -> Value) -> R {
    Ok(s(arg(a, 0)).map_or(Value::Na, f))
}

fn str2(a: &[Value], f: impl Fn(&str, &str) -> Value) -> R {
    Ok(match (s(arg(a, 0)), s(arg(a, 1))) {
        (Some(x), Some(y)) => f(x, y),
        _ => Value::Na,
    })
}

pub(crate) fn str_length(a: &[Value]) -> R {
    str1(a, |x| Value::Int(x.chars().count() as i64))
}

pub(crate) fn str_contains(a: &[Value]) -> R {
    str2(a, |x, y| Value::Bool(x.contains(y)))
}

pub(crate) fn str_startswith(a: &[Value]) -> R {
    str2(a, |x, y| Value::Bool(x.starts_with(y)))
}

pub(crate) fn str_endswith(a: &[Value]) -> R {
    str2(a, |x, y| Value::Bool(x.ends_with(y)))
}

pub(crate) fn str_pos(a: &[Value]) -> R {
    str2(a, |x, y| {
        x.find(y)
            .map_or(Value::Na, |b| Value::Int(x[..b].chars().count() as i64))
    })
}

pub(crate) fn str_substring(a: &[Value]) -> R {
    let Some(src) = s(arg(a, 0)) else {
        return Ok(Value::Na);
    };
    let chars: Vec<char> = src.chars().collect();
    let len = chars.len() as i64;
    let begin = int_of(arg(a, 1)).unwrap_or(0).clamp(0, len) as usize;
    let end = match a.get(2) {
        Some(v) => int_of(v).unwrap_or(len).clamp(0, len) as usize,
        None => len as usize,
    };
    Ok(Value::str(
        &chars[begin..end.max(begin)].iter().collect::<String>(),
    ))
}

pub(crate) fn str_upper(a: &[Value]) -> R {
    str1(a, |x| Value::str(&x.to_uppercase()))
}

pub(crate) fn str_lower(a: &[Value]) -> R {
    str1(a, |x| Value::str(&x.to_lowercase()))
}

pub(crate) fn str_trim(a: &[Value]) -> R {
    str1(a, |x| Value::str(x.trim()))
}

pub(crate) fn str_replace(a: &[Value]) -> R {
    let (Some(src), Some(target), Some(rep)) = (s(arg(a, 0)), s(arg(a, 1)), s(arg(a, 2))) else {
        return Ok(Value::Na);
    };
    let occ = int_of(arg(a, 3)).unwrap_or(0).max(0) as usize;
    if target.is_empty() {
        return Ok(Value::str(src));
    }
    match src.match_indices(target).nth(occ) {
        Some((i, _)) => Ok(Value::str(&format!(
            "{}{rep}{}",
            &src[..i],
            &src[i + target.len()..]
        ))),
        None => Ok(Value::str(src)),
    }
}

pub(crate) fn str_replace_all(a: &[Value]) -> R {
    let (Some(src), Some(target), Some(rep)) = (s(arg(a, 0)), s(arg(a, 1)), s(arg(a, 2))) else {
        return Ok(Value::Na);
    };
    if target.is_empty() {
        return Ok(Value::str(src));
    }
    Ok(Value::str(&src.replace(target, rep)))
}

pub(crate) fn str_repeat(a: &[Value]) -> R {
    let Some(src) = s(arg(a, 0)) else {
        return Ok(Value::Na);
    };
    let n = int_of(arg(a, 1)).unwrap_or(0);
    if !(0..=10_000).contains(&n) {
        return Err(format!("invalid `repeat` count {n} in str.repeat"));
    }
    let sep = s(arg(a, 2)).unwrap_or("");
    Ok(Value::str(&vec![src; n as usize].join(sep)))
}

/// `str.format`: `{0}` placeholders, optionally `{0,number,#.##}`.
pub(crate) fn str_format(a: &[Value]) -> R {
    let Some(fmt) = s(arg(a, 0)) else {
        return Ok(Value::Na);
    };
    let mut out = String::new();
    let mut rest = fmt;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('}') else {
            out.push_str(&rest[open..]);
            rest = "";
            break;
        };
        let spec = &rest[open + 1..open + close];
        let mut parts = spec.splitn(3, ',');
        let idx = parts.next().and_then(|i| i.trim().parse::<usize>().ok());
        let kind = parts.next().map(str::trim);
        let pat = parts.next().map(str::trim);
        match idx.and_then(|i| a.get(i + 1)) {
            Some(v) => match (kind, v) {
                (Some("number"), Value::Int(_) | Value::Float(_)) => {
                    out.push_str(&fmt_pattern(num(v), pat.unwrap_or("#.###")));
                }
                _ => out.push_str(&to_string(v)),
            },
            None => out.push_str(&rest[open..=open + close]),
        }
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    Ok(Value::str(&out))
}

// ---------- color ----------

fn alpha_from_transp(t: f64) -> u32 {
    let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 100.0) };
    ((100.0 - t) * 255.0 / 100.0).round() as u32
}

fn channel(x: f64) -> u32 {
    if x.is_nan() {
        0
    } else {
        x.round().clamp(0.0, 255.0) as u32
    }
}

pub(crate) fn color_new(a: &[Value]) -> R {
    let Value::Color(c) = arg(a, 0) else {
        return Ok(Value::Na);
    };
    Ok(Value::Color(
        (c & 0xFFFF_FF00) | alpha_from_transp(num(arg(a, 1))),
    ))
}

pub(crate) fn color_rgb(a: &[Value]) -> R {
    if a[..3.min(a.len())].iter().any(Value::is_na) {
        return Ok(Value::Na);
    }
    let (r, g, b) = (
        channel(num(arg(a, 0))),
        channel(num(arg(a, 1))),
        channel(num(arg(a, 2))),
    );
    Ok(Value::Color(
        (r << 24) | (g << 16) | (b << 8) | alpha_from_transp(num(arg(a, 3))),
    ))
}

fn color_part(a: &[Value], shift: u32) -> R {
    Ok(match arg(a, 0) {
        Value::Color(c) => Value::Float(f64::from((c >> shift) & 0xFF)),
        _ => Value::Na,
    })
}

pub(crate) fn color_r(a: &[Value]) -> R {
    color_part(a, 24)
}

pub(crate) fn color_g(a: &[Value]) -> R {
    color_part(a, 16)
}

pub(crate) fn color_b(a: &[Value]) -> R {
    color_part(a, 8)
}

pub(crate) fn color_t(a: &[Value]) -> R {
    Ok(match arg(a, 0) {
        Value::Color(c) => Value::Float((f64::from(255 - (c & 0xFF)) * 100.0 / 255.0).round()),
        _ => Value::Na,
    })
}

pub(crate) fn color_gradient(a: &[Value]) -> R {
    let (v, lo, hi) = (num(arg(a, 0)), num(arg(a, 1)), num(arg(a, 2)));
    let (Value::Color(c0), Value::Color(c1)) = (arg(a, 3), arg(a, 4)) else {
        return Ok(Value::Na);
    };
    if v.is_nan() || lo.is_nan() || hi.is_nan() {
        return Ok(Value::Na);
    }
    let t = if hi == lo {
        0.0
    } else {
        ((v - lo) / (hi - lo)).clamp(0.0, 1.0)
    };
    let mut out = 0u32;
    for shift in [24u32, 16, 8, 0] {
        let x = f64::from((c0 >> shift) & 0xFF);
        let y = f64::from((c1 >> shift) & 0xFF);
        out |= ((x + (y - x) * t).round() as u32 & 0xFF) << shift;
    }
    Ok(Value::Color(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_formatting() {
        assert_eq!(fmt_num(3.0), "3");
        assert_eq!(fmt_num(0.1 + 0.2), "0.3");
        assert_eq!(fmt_pattern(1.23456, "#.##"), "1.23");
        assert_eq!(fmt_pattern(1.5, "0.000"), "1.500");
        assert_eq!(fmt_pattern(2.0, "#.##"), "2");
        assert_eq!(fmt_pattern(12.345, "percent"), "12.35%");
    }

    #[test]
    fn colors() {
        let red = Value::Color(0xFF52_52FF);
        let c = color_new(&[red, Value::Int(50)]).unwrap_or(Value::Na);
        assert_eq!(c, Value::Color(0xFF52_5280));
        assert_eq!(color_t(&[c]).unwrap_or(Value::Na), Value::Float(50.0));
        let rgb = color_rgb(&[Value::Int(1), Value::Int(2), Value::Int(3)]).unwrap_or(Value::Na);
        assert_eq!(rgb, Value::Color(0x0102_03FF));
    }

    #[test]
    fn str_format_placeholders() {
        let r = str_format(&[
            Value::str("{0} is {1,number,#.#}"),
            Value::str("x"),
            Value::Float(1.26),
        ]);
        assert_eq!(r, Ok(Value::str("x is 1.3")));
    }
}
