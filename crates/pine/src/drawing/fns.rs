//! Built-in functions and constants of the drawing namespaces, registered in
//! [`crate::builtins`] through [`rows`] and [`constants`]. Signatures follow
//! the Pine v6 reference (parameter names matter: scripts pass them by name).

use std::sync::Arc;

use super::model::{
    BoxObj, CellMerge, Extend, FontFamily, HAlign, LabelObj, LabelStyle, LineObj, LineStyle,
    PolyPoint, PolylineObj, Position, TableCell, TextFormat, TextSize, TextStyle, TextWrap, VAlign,
    XLoc, YLoc,
};
use super::store::{Store, Table};
use super::{ChartPoint, Handle, ObjKind};
use crate::builtins::Impl;
use crate::collections::Heap;
use crate::types::Value;

/// What a drawing function may use besides its arguments.
pub(crate) struct DrawEnv<'h> {
    pub bar_index: i64,
    pub time: i64,
    /// Arrays: `polyline.new` reads its points, `line.all` and the like
    /// allocate the array they return.
    pub heap: &'h mut Heap,
}

/// A drawing built-in: arguments in parameter order, `Err` is a runtime error.
pub(crate) type DrawFn = fn(&mut Store, &mut DrawEnv<'_>, &[Value]) -> Result<Value, String>;

type R = Result<Value, String>;
type Row = (&'static str, &'static str, &'static str, Impl);

/// How far into the future `xloc.bar_index` objects may be placed.
const MAX_FUTURE_BARS: i64 = 500;

// ---------- argument helpers ----------

fn arg(a: &[Value], i: usize) -> &Value {
    a.get(i).unwrap_or(&Value::Na)
}

fn id_of(v: &Value, kind: ObjKind) -> Option<u32> {
    match v {
        Value::Obj(Handle { kind: k, id }) if *k == kind => Some(*id),
        _ => None,
    }
}

fn x_of(v: &Value) -> Option<i64> {
    match v {
        Value::Int(i) => Some(*i),
        Value::Float(f) if f.is_finite() => Some(*f as i64),
        _ => None,
    }
}

fn opt_int(x: Option<i64>) -> Value {
    x.map_or(Value::Na, Value::Int)
}

fn str_of(v: &Value) -> &str {
    match v {
        Value::Str(s) => s,
        _ => "",
    }
}

fn color_of(v: &Value) -> Option<u32> {
    match v {
        Value::Color(c) => Some(*c),
        _ => None,
    }
}

fn width_of(v: &Value, min: i64) -> u32 {
    x_of(v).map_or(min, |w| w.clamp(min, 1000)) as u32
}

fn bool_of(v: &Value) -> bool {
    v.truthy()
}

fn point_of(v: &Value) -> Option<ChartPoint> {
    match v {
        Value::Point(p) => Some(**p),
        _ => None,
    }
}

fn xloc_of(v: &Value) -> Result<XLoc, String> {
    match v {
        Value::Na => Ok(XLoc::BarIndex),
        v => XLoc::parse(str_of(v)).ok_or_else(|| {
            format!(
                "invalid xloc \"{}\"; use xloc.bar_index or xloc.bar_time",
                str_of(v)
            )
        }),
    }
}

fn extend_of(v: &Value) -> Extend {
    Extend::parse(str_of(v)).unwrap_or_default()
}

fn line_style_of(v: &Value) -> LineStyle {
    LineStyle::parse(str_of(v)).unwrap_or_default()
}

/// A `size.*` constant or a size in points; `0` is `size.auto`.
fn size_of(v: &Value) -> TextSize {
    match v {
        Value::Int(n) if *n > 0 => TextSize::Points(u32::try_from(*n).unwrap_or(u32::MAX)),
        Value::Int(_) => TextSize::Auto,
        v => TextSize::parse(str_of(v)).unwrap_or_default(),
    }
}

fn halign_of(v: &Value) -> HAlign {
    HAlign::parse(str_of(v)).unwrap_or_default()
}

fn valign_of(v: &Value) -> VAlign {
    VAlign::parse(str_of(v)).unwrap_or_default()
}

fn font_of(v: &Value) -> FontFamily {
    FontFamily::parse(str_of(v)).unwrap_or_default()
}

fn format_of(v: &Value) -> TextFormat {
    TextFormat::from_bits(x_of(v).unwrap_or(0))
}

/// The x of a `chart.point` for an object with `xloc`.
fn point_x(p: &ChartPoint, xloc: XLoc) -> Option<i64> {
    match xloc {
        XLoc::BarIndex => p.index,
        XLoc::BarTime => p.time,
    }
}

fn check_x(env: &DrawEnv<'_>, xloc: XLoc, x: Option<i64>) -> Result<(), String> {
    match (xloc, x) {
        (XLoc::BarIndex, Some(x)) if x > env.bar_index + MAX_FUTURE_BARS => Err(format!(
            "objects positioned with xloc.bar_index cannot be drawn more than {MAX_FUTURE_BARS} \
             bars into the future (x = {x}, bar_index = {})",
            env.bar_index
        )),
        _ => Ok(()),
    }
}

fn point_value(p: ChartPoint) -> Value {
    Value::Point(Arc::new(p))
}

// ---------- line ----------

fn line_new_xy(s: &mut Store, env: &mut DrawEnv<'_>, a: &[Value]) -> R {
    let xloc = xloc_of(arg(a, 4))?;
    let (x1, x2) = (x_of(arg(a, 0)), x_of(arg(a, 2)));
    check_x(env, xloc, x1)?;
    check_x(env, xloc, x2)?;
    let id = s.alloc();
    Ok(s.insert_line(LineObj {
        id,
        x1,
        y1: arg(a, 1).f64(),
        x2,
        y2: arg(a, 3).f64(),
        xloc,
        extend: extend_of(arg(a, 5)),
        color: color_of(arg(a, 6)),
        style: line_style_of(arg(a, 7)),
        width: width_of(arg(a, 8), 1),
        force_overlay: bool_of(arg(a, 9)),
    }))
}

fn line_new_pt(s: &mut Store, env: &mut DrawEnv<'_>, a: &[Value]) -> R {
    let xloc = xloc_of(arg(a, 2))?;
    let (p1, p2) = (point_of(arg(a, 0)), point_of(arg(a, 1)));
    let xy = |p: Option<ChartPoint>| match p {
        Some(p) => (opt_int(point_x(&p, xloc)), Value::float(p.price)),
        None => (Value::Na, Value::Na),
    };
    let ((x1, y1), (x2, y2)) = (xy(p1), xy(p2));
    let mut args = vec![x1, y1, x2, y2];
    args.extend(a.iter().skip(2).cloned());
    line_new_xy(s, env, &args)
}

fn with_line(s: &mut Store, a: &[Value], f: impl FnOnce(&mut LineObj) -> Result<(), String>) -> R {
    if let Some(id) = id_of(arg(a, 0), ObjKind::Line)
        && let Some(l) = s.lines.get_mut(&id)
    {
        f(l)?;
        s.changed = true;
    }
    Ok(Value::Void)
}

fn get_line(s: &Store, a: &[Value], f: impl FnOnce(&LineObj) -> Value) -> R {
    Ok(id_of(arg(a, 0), ObjKind::Line)
        .and_then(|id| s.lines.get(&id))
        .map_or(Value::Na, f))
}

fn line_set_x(s: &mut Store, env: &mut DrawEnv<'_>, a: &[Value], second: bool) -> R {
    let x = x_of(arg(a, 1));
    with_line(s, a, |l| {
        check_x(env, l.xloc, x)?;
        if second {
            l.x2 = x
        } else {
            l.x1 = x
        }
        Ok(())
    })
}

fn line_set_xy(s: &mut Store, env: &mut DrawEnv<'_>, a: &[Value], second: bool) -> R {
    let (x, y) = (x_of(arg(a, 1)), arg(a, 2).f64());
    with_line(s, a, |l| {
        check_x(env, l.xloc, x)?;
        if second {
            (l.x2, l.y2) = (x, y);
        } else {
            (l.x1, l.y1) = (x, y);
        }
        Ok(())
    })
}

fn line_set_point(s: &mut Store, env: &mut DrawEnv<'_>, a: &[Value], second: bool) -> R {
    let p = point_of(arg(a, 1));
    with_line(s, a, |l| {
        let (x, y) = p.map_or((None, f64::NAN), |p| (point_x(&p, l.xloc), p.price));
        check_x(env, l.xloc, x)?;
        if second {
            (l.x2, l.y2) = (x, y);
        } else {
            (l.x1, l.y1) = (x, y);
        }
        Ok(())
    })
}

fn line_get_price(s: &mut Store, _: &mut DrawEnv<'_>, a: &[Value]) -> R {
    let x = arg(a, 1).f64();
    get_line(s, a, |l| match (l.x1, l.x2) {
        (Some(x1), Some(x2)) if x1 != x2 && !x.is_nan() => {
            let t = (x - x1 as f64) / (x2 - x1) as f64;
            Value::float(l.y1 + (l.y2 - l.y1) * t)
        }
        (Some(_), Some(_)) if !x.is_nan() => Value::float(l.y1),
        _ => Value::Na,
    })
}

fn line_copy(s: &mut Store, _: &mut DrawEnv<'_>, a: &[Value]) -> R {
    let Some(mut l) = id_of(arg(a, 0), ObjKind::Line).and_then(|id| s.lines.get(&id).cloned())
    else {
        return Ok(Value::Na);
    };
    l.id = s.alloc();
    Ok(s.insert_line(l))
}

// ---------- label ----------

fn label_new_xy(s: &mut Store, env: &mut DrawEnv<'_>, a: &[Value]) -> R {
    let xloc = xloc_of(arg(a, 3))?;
    let x = x_of(arg(a, 0));
    check_x(env, xloc, x)?;
    let id = s.alloc();
    Ok(s.insert_label(LabelObj {
        id,
        x,
        y: arg(a, 1).f64(),
        xloc,
        yloc: YLoc::parse(str_of(arg(a, 4))).unwrap_or_default(),
        style: LabelStyle::parse(str_of(arg(a, 6))).unwrap_or_default(),
        color: color_of(arg(a, 5)),
        text: TextStyle {
            text: str_of(arg(a, 2)).to_owned(),
            color: color_of(arg(a, 7)),
            size: size_of(arg(a, 8)),
            halign: halign_of(arg(a, 9)),
            font: font_of(arg(a, 11)),
            format: format_of(arg(a, 13)),
            ..TextStyle::default()
        },
        tooltip: str_of(arg(a, 10)).to_owned(),
        force_overlay: bool_of(arg(a, 12)),
    }))
}

fn label_new_pt(s: &mut Store, env: &mut DrawEnv<'_>, a: &[Value]) -> R {
    let xloc = xloc_of(arg(a, 2))?;
    let (x, y) = match point_of(arg(a, 0)) {
        Some(p) => (opt_int(point_x(&p, xloc)), Value::float(p.price)),
        None => (Value::Na, Value::Na),
    };
    let mut args = vec![x, y];
    args.extend(a.iter().skip(1).cloned());
    label_new_xy(s, env, &args)
}

fn with_label(
    s: &mut Store,
    a: &[Value],
    f: impl FnOnce(&mut LabelObj) -> Result<(), String>,
) -> R {
    if let Some(id) = id_of(arg(a, 0), ObjKind::Label)
        && let Some(l) = s.labels.get_mut(&id)
    {
        f(l)?;
        s.changed = true;
    }
    Ok(Value::Void)
}

fn get_label(s: &Store, a: &[Value], f: impl FnOnce(&LabelObj) -> Value) -> R {
    Ok(id_of(arg(a, 0), ObjKind::Label)
        .and_then(|id| s.labels.get(&id))
        .map_or(Value::Na, f))
}

fn label_copy(s: &mut Store, _: &mut DrawEnv<'_>, a: &[Value]) -> R {
    let Some(mut l) = id_of(arg(a, 0), ObjKind::Label).and_then(|id| s.labels.get(&id).cloned())
    else {
        return Ok(Value::Na);
    };
    l.id = s.alloc();
    Ok(s.insert_label(l))
}

// ---------- box ----------

fn box_new_xy(s: &mut Store, env: &mut DrawEnv<'_>, a: &[Value]) -> R {
    let xloc = xloc_of(arg(a, 8))?;
    let (left, right) = (x_of(arg(a, 0)), x_of(arg(a, 2)));
    check_x(env, xloc, left)?;
    check_x(env, xloc, right)?;
    let id = s.alloc();
    Ok(s.insert_box(BoxObj {
        id,
        left,
        top: arg(a, 1).f64(),
        right,
        bottom: arg(a, 3).f64(),
        xloc,
        extend: extend_of(arg(a, 7)),
        border_color: color_of(arg(a, 4)),
        border_width: width_of(arg(a, 5), 0),
        border_style: line_style_of(arg(a, 6)),
        bgcolor: color_of(arg(a, 9)),
        text: TextStyle {
            text: str_of(arg(a, 10)).to_owned(),
            size: size_of(arg(a, 11)),
            color: color_of(arg(a, 12)),
            halign: halign_of(arg(a, 13)),
            valign: valign_of(arg(a, 14)),
            wrap: TextWrap::parse(str_of(arg(a, 15))).unwrap_or_default(),
            font: font_of(arg(a, 16)),
            format: format_of(arg(a, 18)),
        },
        force_overlay: bool_of(arg(a, 17)),
    }))
}

fn box_new_pt(s: &mut Store, env: &mut DrawEnv<'_>, a: &[Value]) -> R {
    let xloc = xloc_of(arg(a, 6))?;
    let xy = |p: Option<ChartPoint>| match p {
        Some(p) => (opt_int(point_x(&p, xloc)), Value::float(p.price)),
        None => (Value::Na, Value::Na),
    };
    let ((l, t), (r, b)) = (xy(point_of(arg(a, 0))), xy(point_of(arg(a, 1))));
    let mut args = vec![l, t, r, b];
    args.extend(a.iter().skip(2).cloned());
    box_new_xy(s, env, &args)
}

fn with_box(s: &mut Store, a: &[Value], f: impl FnOnce(&mut BoxObj) -> Result<(), String>) -> R {
    if let Some(id) = id_of(arg(a, 0), ObjKind::Box)
        && let Some(b) = s.boxes.get_mut(&id)
    {
        f(b)?;
        s.changed = true;
    }
    Ok(Value::Void)
}

fn get_box(s: &Store, a: &[Value], f: impl FnOnce(&BoxObj) -> Value) -> R {
    Ok(id_of(arg(a, 0), ObjKind::Box)
        .and_then(|id| s.boxes.get(&id))
        .map_or(Value::Na, f))
}

fn box_copy(s: &mut Store, _: &mut DrawEnv<'_>, a: &[Value]) -> R {
    let Some(mut b) = id_of(arg(a, 0), ObjKind::Box).and_then(|id| s.boxes.get(&id).cloned())
    else {
        return Ok(Value::Na);
    };
    b.id = s.alloc();
    Ok(s.insert_box(b))
}

fn box_set_x(s: &mut Store, env: &mut DrawEnv<'_>, a: &[Value], right: bool) -> R {
    let x = x_of(arg(a, 1));
    with_box(s, a, |b| {
        check_x(env, b.xloc, x)?;
        if right {
            b.right = x
        } else {
            b.left = x
        }
        Ok(())
    })
}

fn box_set_corner(s: &mut Store, env: &mut DrawEnv<'_>, a: &[Value], br: bool, point: bool) -> R {
    let p = point_of(arg(a, 1));
    let (px, py) = (x_of(arg(a, 1)), arg(a, 2).f64());
    with_box(s, a, |b| {
        let (x, y) = if point {
            p.map_or((None, f64::NAN), |p| (point_x(&p, b.xloc), p.price))
        } else {
            (px, py)
        };
        check_x(env, b.xloc, x)?;
        if br {
            (b.right, b.bottom) = (x, y);
        } else {
            (b.left, b.top) = (x, y);
        }
        Ok(())
    })
}

// ---------- table ----------

fn table_new(s: &mut Store, _: &mut DrawEnv<'_>, a: &[Value]) -> R {
    let cols = x_of(arg(a, 1)).unwrap_or(0);
    let rows = x_of(arg(a, 2)).unwrap_or(0);
    if !(1..=1000).contains(&cols) || !(1..=1000).contains(&rows) {
        return Err(format!(
            "a table needs 1 to 1000 columns and rows, got {cols} x {rows}"
        ));
    }
    let id = s.alloc();
    let mut t = Table::new(
        id,
        Position::parse(str_of(arg(a, 0))).unwrap_or_default(),
        cols as u32,
        rows as u32,
    );
    t.obj.bgcolor = color_of(arg(a, 3));
    t.obj.frame_color = color_of(arg(a, 4));
    t.obj.frame_width = width_of(arg(a, 5), 0);
    t.obj.border_color = color_of(arg(a, 6));
    t.obj.border_width = width_of(arg(a, 7), 0);
    t.obj.force_overlay = bool_of(arg(a, 8));
    Ok(s.insert_table(t))
}

fn with_table(s: &mut Store, a: &[Value], f: impl FnOnce(&mut Table) -> Result<(), String>) -> R {
    if let Some(id) = id_of(arg(a, 0), ObjKind::Table)
        && let Some(t) = s.tables.get_mut(&id)
    {
        f(t)?;
        s.changed = true;
    }
    Ok(Value::Void)
}

/// Column and row arguments at `a[i]`, `a[i + 1]`, checked against the table size.
fn cell_pos(t: &Table, a: &[Value], i: usize) -> Result<(u32, u32), String> {
    let (c, r) = (x_of(arg(a, i)), x_of(arg(a, i + 1)));
    match (c, r) {
        (Some(c), Some(r))
            if (0..i64::from(t.obj.columns)).contains(&c)
                && (0..i64::from(t.obj.rows)).contains(&r) =>
        {
            Ok((c as u32, r as u32))
        }
        _ => Err(format!(
            "the cell (column {}, row {}) is outside the table ({} columns x {} rows)",
            c.map_or("na".to_owned(), |c| c.to_string()),
            r.map_or("na".to_owned(), |r| r.to_string()),
            t.obj.columns,
            t.obj.rows
        )),
    }
}

fn blank_cell(column: u32, row: u32) -> TableCell {
    TableCell {
        column,
        row,
        text: TextStyle {
            color: Some(0x000000FF),
            ..TextStyle::default()
        },
        width: 0.0,
        height: 0.0,
        bgcolor: None,
        tooltip: String::new(),
    }
}

fn table_cell(s: &mut Store, _: &mut DrawEnv<'_>, a: &[Value]) -> R {
    with_table(s, a, |t| {
        let (column, row) = cell_pos(t, a, 1)?;
        t.cells.insert(
            (column, row),
            TableCell {
                column,
                row,
                text: TextStyle {
                    text: str_of(arg(a, 3)).to_owned(),
                    color: color_of(arg(a, 6)),
                    halign: halign_of(arg(a, 7)),
                    valign: valign_of(arg(a, 8)),
                    size: size_of(arg(a, 9)),
                    font: font_of(arg(a, 12)),
                    format: format_of(arg(a, 13)),
                    wrap: TextWrap::None,
                },
                width: cell_num(arg(a, 4)),
                height: cell_num(arg(a, 5)),
                bgcolor: color_of(arg(a, 10)),
                tooltip: str_of(arg(a, 11)).to_owned(),
            },
        );
        Ok(())
    })
}

/// `table.cell_set_*(table_id, column, row, value)`.
fn with_cell(s: &mut Store, a: &[Value], f: impl FnOnce(&mut TableCell, &Value)) -> R {
    with_table(s, a, |t| {
        let (c, r) = cell_pos(t, a, 1)?;
        let cell = t.cells.entry((c, r)).or_insert_with(|| blank_cell(c, r));
        f(cell, arg(a, 3));
        Ok(())
    })
}

/// `(start_column, start_row, end_column, end_row)` at `a[1..5]`; a missing
/// end is the start.
fn cell_range(t: &Table, a: &[Value]) -> Result<CellMerge, String> {
    let (c0, r0) = cell_pos(t, a, 1)?;
    let end = [arg(a, 3).clone(), arg(a, 4).clone()];
    let end = [
        if end[0].is_na() {
            Value::Int(i64::from(c0))
        } else {
            end[0].clone()
        },
        if end[1].is_na() {
            Value::Int(i64::from(r0))
        } else {
            end[1].clone()
        },
    ];
    let (c1, r1) = cell_pos(t, &[Value::Na, end[0].clone(), end[1].clone()], 1)?;
    Ok(CellMerge {
        start_column: c0.min(c1),
        start_row: r0.min(r1),
        end_column: c0.max(c1),
        end_row: r0.max(r1),
    })
}

fn overlaps(a: &CellMerge, b: &CellMerge) -> bool {
    a.start_column <= b.end_column
        && b.start_column <= a.end_column
        && a.start_row <= b.end_row
        && b.start_row <= a.end_row
}

fn table_clear(s: &mut Store, _: &mut DrawEnv<'_>, a: &[Value]) -> R {
    with_table(s, a, |t| {
        let m = cell_range(t, a)?;
        t.cells.retain(|&(c, r), _| {
            !(m.start_column..=m.end_column).contains(&c) || !(m.start_row..=m.end_row).contains(&r)
        });
        t.obj.merges.retain(|x| !overlaps(x, &m));
        Ok(())
    })
}

fn table_merge(s: &mut Store, _: &mut DrawEnv<'_>, a: &[Value]) -> R {
    with_table(s, a, |t| {
        let m = cell_range(t, a)?;
        t.obj.merges.retain(|x| !overlaps(x, &m));
        if m.start_column != m.end_column || m.start_row != m.end_row {
            t.obj.merges.push(m);
        }
        Ok(())
    })
}

// ---------- linefill, polyline, chart.point ----------

fn linefill_new(s: &mut Store, _: &mut DrawEnv<'_>, a: &[Value]) -> R {
    let (Some(l1), Some(l2)) = (
        id_of(arg(a, 0), ObjKind::Line),
        id_of(arg(a, 1), ObjKind::Line),
    ) else {
        return Ok(Value::Na);
    };
    if l1 == l2 || !s.lines.contains_key(&l1) || !s.lines.contains_key(&l2) {
        return Ok(Value::Na);
    }
    Ok(s.insert_linefill(l1, l2, color_of(arg(a, 2))))
}

/// `polyline.new(points, curved, closed, xloc, line_color, fill_color,
/// line_style, line_width, force_overlay)`; `points` is an `array<chart.point>`
/// (`na` elements are skipped).
fn polyline_new(s: &mut Store, env: &mut DrawEnv<'_>, a: &[Value]) -> R {
    let points = env.heap.array(arg(a, 0))?.to_vec();
    let rest = a.get(1..).unwrap_or_default();
    let xloc = xloc_of(arg(rest, 2))?;
    let mut pts = Vec::with_capacity(points.len());
    for p in points.iter().filter_map(point_of) {
        let x = point_x(&p, xloc);
        check_x(env, xloc, x)?;
        pts.push(PolyPoint { x, y: p.price });
    }
    let id = s.alloc();
    Ok(s.insert_polyline(PolylineObj {
        id,
        points: pts,
        curved: bool_of(arg(rest, 0)),
        closed: bool_of(arg(rest, 1)),
        xloc,
        line_color: color_of(arg(rest, 3)),
        fill_color: color_of(arg(rest, 4)),
        line_style: line_style_of(arg(rest, 5)),
        line_width: width_of(arg(rest, 6), 1),
        force_overlay: bool_of(arg(rest, 7)),
    }))
}

/// `line.all`, `label.all`, ...: a new array with every object of `kind`
/// that exists now, oldest first.
fn all(kind: ObjKind, s: &Store, env: &mut DrawEnv<'_>) -> R {
    env.heap.new_array(s.all(kind).into())
}

/// The `*.all` variables: `(name, element kind, implementation)`.
pub(crate) fn all_vars() -> [(&'static str, ObjKind, DrawFn); 6] {
    [
        ("line.all", ObjKind::Line, |s, e, _| {
            all(ObjKind::Line, s, e)
        }),
        ("label.all", ObjKind::Label, |s, e, _| {
            all(ObjKind::Label, s, e)
        }),
        ("box.all", ObjKind::Box, |s, e, _| all(ObjKind::Box, s, e)),
        ("table.all", ObjKind::Table, |s, e, _| {
            all(ObjKind::Table, s, e)
        }),
        ("linefill.all", ObjKind::Linefill, |s, e, _| {
            all(ObjKind::Linefill, s, e)
        }),
        ("polyline.all", ObjKind::Polyline, |s, e, _| {
            all(ObjKind::Polyline, s, e)
        }),
    ]
}

fn delete(kind: ObjKind, s: &mut Store, a: &[Value]) -> R {
    if let Some(id) = id_of(arg(a, 0), kind) {
        s.delete(Handle { kind, id });
    }
    Ok(Value::Void)
}

/// `point` with field `field` (0 = index, 1 = time, 2 = price) replaced;
/// `None` if it is `na`.
pub(crate) fn with_point_field(point: &Value, field: u8, v: &Value) -> Option<Value> {
    let mut p = point_of(point)?;
    match field {
        0 => p.index = x_of(v),
        1 => p.time = x_of(v),
        _ => p.price = v.f64(),
    }
    Some(point_value(p))
}

/// The value of field `field` (as in [`with_point_field`]) of `point`.
pub(crate) fn read_point_field(point: &Value, field: u8) -> Value {
    point_of(point).map_or(Value::Na, |p| match field {
        0 => opt_int(p.index),
        1 => opt_int(p.time),
        _ => Value::float(p.price),
    })
}

/// `p.index`, `p.time`, `p.price` on a `chart.point` (pure: used by the
/// checker for field reads).
pub(crate) fn point_field(field: &str) -> Option<(crate::builtins::PureFn, crate::types::Ty)> {
    use crate::types::Ty;
    fn index(a: &[Value]) -> R {
        Ok(point_of(arg(a, 0)).map_or(Value::Na, |p| opt_int(p.index)))
    }
    fn time(a: &[Value]) -> R {
        Ok(point_of(arg(a, 0)).map_or(Value::Na, |p| opt_int(p.time)))
    }
    fn price(a: &[Value]) -> R {
        Ok(point_of(arg(a, 0)).map_or(Value::Na, |p| Value::float(p.price)))
    }
    Some(match field {
        "index" => (index as crate::builtins::PureFn, Ty::Int),
        "time" => (time, Ty::Int),
        "price" => (price, Ty::Float),
        _ => return None,
    })
}

// ---------- registry ----------

/// Shared tail of `line.new`.
const LINE_TAIL: &str = "series string xloc = xloc.bar_index, series string extend = extend.none, \
     series color color = color.blue, series string style = line.style_solid, \
     series int width = 1, const bool force_overlay = false";
const LABEL_TAIL: &str = "series string text = \"\", series string xloc = xloc.bar_index, \
     series string yloc = yloc.price, series color color = color.blue, \
     series string style = label.style_label_down, series color textcolor = color.black, \
     series string/int size = size.normal, series string textalign = text.align_center, \
     series string tooltip = na, series string text_font_family = font.family_default, \
     const bool force_overlay = false, series int text_formatting = text.format_none";
const BOX_TAIL: &str = "series color border_color = color.blue, series int border_width = 1, \
     series string border_style = line.style_solid, series string extend = extend.none, \
     series string xloc = xloc.bar_index, series color bgcolor = color.blue, \
     series string text = \"\", series string/int text_size = size.auto, \
     series color text_color = color.black, series string text_halign = text.align_center, \
     series string text_valign = text.align_center, series string text_wrap = text.wrap_none, \
     series string text_font_family = font.family_default, const bool force_overlay = false, \
     series int text_formatting = text.format_none";

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

/// Every drawing built-in as a registry row `(name, params, returns, impl)`.
pub(crate) fn rows() -> Vec<Row> {
    use Impl::Draw as D;
    let mut v: Vec<Row> = vec![
        // ---- type casts: line(na), label(x), ... ----
        ("line", "line x", "line", Impl::Pure(crate::stdlib::ident)),
        (
            "label",
            "label x",
            "label",
            Impl::Pure(crate::stdlib::ident),
        ),
        ("box", "box x", "box", Impl::Pure(crate::stdlib::ident)),
        (
            "table",
            "table x",
            "table",
            Impl::Pure(crate::stdlib::ident),
        ),
        (
            "linefill",
            "linefill x",
            "linefill",
            Impl::Pure(crate::stdlib::ident),
        ),
        (
            "polyline",
            "polyline x",
            "polyline",
            Impl::Pure(crate::stdlib::ident),
        ),
        // ---- line ----
        (
            "line.new",
            leak(format!(
                "chart.point first_point, chart.point second_point, {LINE_TAIL}"
            )),
            "series line",
            D(line_new_pt),
        ),
        (
            "line.new",
            leak(format!(
                "series int x1, series float y1, series int x2, series float y2, {LINE_TAIL}"
            )),
            "series line",
            D(line_new_xy),
        ),
        (
            "line.set_x1",
            "series line id, series int x",
            "void",
            D(|s, e, a| line_set_x(s, e, a, false)),
        ),
        (
            "line.set_x2",
            "series line id, series int x",
            "void",
            D(|s, e, a| line_set_x(s, e, a, true)),
        ),
        (
            "line.set_y1",
            "series line id, series float y",
            "void",
            D(|s, _, a| {
                let y = arg(a, 1).f64();
                with_line(s, a, |l| {
                    l.y1 = y;
                    Ok(())
                })
            }),
        ),
        (
            "line.set_y2",
            "series line id, series float y",
            "void",
            D(|s, _, a| {
                let y = arg(a, 1).f64();
                with_line(s, a, |l| {
                    l.y2 = y;
                    Ok(())
                })
            }),
        ),
        (
            "line.set_xy1",
            "series line id, series int x, series float y",
            "void",
            D(|s, e, a| line_set_xy(s, e, a, false)),
        ),
        (
            "line.set_xy2",
            "series line id, series int x, series float y",
            "void",
            D(|s, e, a| line_set_xy(s, e, a, true)),
        ),
        (
            "line.set_first_point",
            "series line id, chart.point point",
            "void",
            D(|s, e, a| line_set_point(s, e, a, false)),
        ),
        (
            "line.set_second_point",
            "series line id, chart.point point",
            "void",
            D(|s, e, a| line_set_point(s, e, a, true)),
        ),
        (
            "line.set_xloc",
            "series line id, series int x1, series int x2, series string xloc",
            "void",
            D(|s, e, a| {
                let xloc = xloc_of(arg(a, 3))?;
                let (x1, x2) = (x_of(arg(a, 1)), x_of(arg(a, 2)));
                check_x(e, xloc, x1)?;
                check_x(e, xloc, x2)?;
                with_line(s, a, |l| {
                    (l.x1, l.x2, l.xloc) = (x1, x2, xloc);
                    Ok(())
                })
            }),
        ),
        (
            "line.set_extend",
            "series line id, series string extend",
            "void",
            D(|s, _, a| {
                let x = extend_of(arg(a, 1));
                with_line(s, a, |l| {
                    l.extend = x;
                    Ok(())
                })
            }),
        ),
        (
            "line.set_color",
            "series line id, series color color",
            "void",
            D(|s, _, a| {
                let c = color_of(arg(a, 1));
                with_line(s, a, |l| {
                    l.color = c;
                    Ok(())
                })
            }),
        ),
        (
            "line.set_style",
            "series line id, series string style",
            "void",
            D(|s, _, a| {
                let st = line_style_of(arg(a, 1));
                with_line(s, a, |l| {
                    l.style = st;
                    Ok(())
                })
            }),
        ),
        (
            "line.set_width",
            "series line id, series int width",
            "void",
            D(|s, _, a| {
                let w = width_of(arg(a, 1), 1);
                with_line(s, a, |l| {
                    l.width = w;
                    Ok(())
                })
            }),
        ),
        (
            "line.get_x1",
            "series line id",
            "series int",
            D(|s, _, a| get_line(s, a, |l| opt_int(l.x1))),
        ),
        (
            "line.get_x2",
            "series line id",
            "series int",
            D(|s, _, a| get_line(s, a, |l| opt_int(l.x2))),
        ),
        (
            "line.get_y1",
            "series line id",
            "series float",
            D(|s, _, a| get_line(s, a, |l| Value::float(l.y1))),
        ),
        (
            "line.get_y2",
            "series line id",
            "series float",
            D(|s, _, a| get_line(s, a, |l| Value::float(l.y2))),
        ),
        (
            "line.get_price",
            "series line id, series int x",
            "series float",
            D(line_get_price),
        ),
        ("line.copy", "series line id", "series line", D(line_copy)),
        (
            "line.delete",
            "series line id",
            "void",
            D(|s, _, a| delete(ObjKind::Line, s, a)),
        ),
        // ---- label ----
        (
            "label.new",
            leak(format!("chart.point point, {LABEL_TAIL}")),
            "series label",
            D(label_new_pt),
        ),
        (
            "label.new",
            leak(format!("series int x, series float y, {LABEL_TAIL}")),
            "series label",
            D(label_new_xy),
        ),
        (
            "label.set_x",
            "series label id, series int x",
            "void",
            D(|s, e, a| {
                let x = x_of(arg(a, 1));
                with_label(s, a, |l| {
                    check_x(e, l.xloc, x)?;
                    l.x = x;
                    Ok(())
                })
            }),
        ),
        (
            "label.set_y",
            "series label id, series float y",
            "void",
            D(|s, _, a| {
                let y = arg(a, 1).f64();
                with_label(s, a, |l| {
                    l.y = y;
                    Ok(())
                })
            }),
        ),
        (
            "label.set_xy",
            "series label id, series int x, series float y",
            "void",
            D(|s, e, a| {
                let (x, y) = (x_of(arg(a, 1)), arg(a, 2).f64());
                with_label(s, a, |l| {
                    check_x(e, l.xloc, x)?;
                    (l.x, l.y) = (x, y);
                    Ok(())
                })
            }),
        ),
        (
            "label.set_point",
            "series label id, chart.point point",
            "void",
            D(|s, e, a| {
                let p = point_of(arg(a, 1));
                with_label(s, a, |l| {
                    let (x, y) = p.map_or((None, f64::NAN), |p| (point_x(&p, l.xloc), p.price));
                    check_x(e, l.xloc, x)?;
                    (l.x, l.y) = (x, y);
                    Ok(())
                })
            }),
        ),
        (
            "label.set_xloc",
            "series label id, series int x, series string xloc",
            "void",
            D(|s, e, a| {
                let xloc = xloc_of(arg(a, 2))?;
                let x = x_of(arg(a, 1));
                check_x(e, xloc, x)?;
                with_label(s, a, |l| {
                    (l.x, l.xloc) = (x, xloc);
                    Ok(())
                })
            }),
        ),
        (
            "label.set_yloc",
            "series label id, series string yloc",
            "void",
            D(|s, _, a| {
                let y = YLoc::parse(str_of(arg(a, 1))).unwrap_or_default();
                with_label(s, a, |l| {
                    l.yloc = y;
                    Ok(())
                })
            }),
        ),
        (
            "label.set_text",
            "series label id, series string text",
            "void",
            D(|s, _, a| {
                let t = str_of(arg(a, 1)).to_owned();
                with_label(s, a, |l| {
                    l.text.text = t;
                    Ok(())
                })
            }),
        ),
        (
            "label.set_textcolor",
            "series label id, series color textcolor",
            "void",
            D(|s, _, a| {
                let c = color_of(arg(a, 1));
                with_label(s, a, |l| {
                    l.text.color = c;
                    Ok(())
                })
            }),
        ),
        (
            "label.set_color",
            "series label id, series color color",
            "void",
            D(|s, _, a| {
                let c = color_of(arg(a, 1));
                with_label(s, a, |l| {
                    l.color = c;
                    Ok(())
                })
            }),
        ),
        (
            "label.set_style",
            "series label id, series string style",
            "void",
            D(|s, _, a| {
                let st = LabelStyle::parse(str_of(arg(a, 1))).unwrap_or_default();
                with_label(s, a, |l| {
                    l.style = st;
                    Ok(())
                })
            }),
        ),
        (
            "label.set_size",
            "series label id, series string/int size",
            "void",
            D(|s, _, a| {
                let z = size_of(arg(a, 1));
                with_label(s, a, |l| {
                    l.text.size = z;
                    Ok(())
                })
            }),
        ),
        (
            "label.set_textalign",
            "series label id, series string textalign",
            "void",
            D(|s, _, a| {
                let h = halign_of(arg(a, 1));
                with_label(s, a, |l| {
                    l.text.halign = h;
                    Ok(())
                })
            }),
        ),
        (
            "label.set_tooltip",
            "series label id, series string tooltip",
            "void",
            D(|s, _, a| {
                let t = str_of(arg(a, 1)).to_owned();
                with_label(s, a, |l| {
                    l.tooltip = t;
                    Ok(())
                })
            }),
        ),
        (
            "label.set_text_font_family",
            "series label id, series string text_font_family",
            "void",
            D(|s, _, a| {
                let f = font_of(arg(a, 1));
                with_label(s, a, |l| {
                    l.text.font = f;
                    Ok(())
                })
            }),
        ),
        (
            "label.set_text_formatting",
            "series label id, series int text_formatting",
            "void",
            D(|s, _, a| {
                let f = format_of(arg(a, 1));
                with_label(s, a, |l| {
                    l.text.format = f;
                    Ok(())
                })
            }),
        ),
        (
            "label.get_x",
            "series label id",
            "series int",
            D(|s, _, a| get_label(s, a, |l| opt_int(l.x))),
        ),
        (
            "label.get_y",
            "series label id",
            "series float",
            D(|s, _, a| get_label(s, a, |l| Value::float(l.y))),
        ),
        (
            "label.get_text",
            "series label id",
            "series string",
            D(|s, _, a| get_label(s, a, |l| Value::str(&l.text.text))),
        ),
        (
            "label.copy",
            "series label id",
            "series label",
            D(label_copy),
        ),
        (
            "label.delete",
            "series label id",
            "void",
            D(|s, _, a| delete(ObjKind::Label, s, a)),
        ),
        // ---- box ----
        (
            "box.new",
            leak(format!(
                "chart.point top_left, chart.point bottom_right, {BOX_TAIL}"
            )),
            "series box",
            D(box_new_pt),
        ),
        (
            "box.new",
            leak(format!(
                "series int left, series float top, series int right, series float bottom, {BOX_TAIL}"
            )),
            "series box",
            D(box_new_xy),
        ),
        (
            "box.set_left",
            "series box id, series int left",
            "void",
            D(|s, e, a| box_set_x(s, e, a, false)),
        ),
        (
            "box.set_right",
            "series box id, series int right",
            "void",
            D(|s, e, a| box_set_x(s, e, a, true)),
        ),
        (
            "box.set_top",
            "series box id, series float top",
            "void",
            D(|s, _, a| {
                let y = arg(a, 1).f64();
                with_box(s, a, |b| {
                    b.top = y;
                    Ok(())
                })
            }),
        ),
        (
            "box.set_bottom",
            "series box id, series float bottom",
            "void",
            D(|s, _, a| {
                let y = arg(a, 1).f64();
                with_box(s, a, |b| {
                    b.bottom = y;
                    Ok(())
                })
            }),
        ),
        (
            "box.set_lefttop",
            "series box id, series int left, series float top",
            "void",
            D(|s, e, a| box_set_corner(s, e, a, false, false)),
        ),
        (
            "box.set_rightbottom",
            "series box id, series int right, series float bottom",
            "void",
            D(|s, e, a| box_set_corner(s, e, a, true, false)),
        ),
        (
            "box.set_top_left_point",
            "series box id, chart.point point",
            "void",
            D(|s, e, a| box_set_corner(s, e, a, false, true)),
        ),
        (
            "box.set_bottom_right_point",
            "series box id, chart.point point",
            "void",
            D(|s, e, a| box_set_corner(s, e, a, true, true)),
        ),
        (
            "box.set_xloc",
            "series box id, series int left, series int right, series string xloc",
            "void",
            D(|s, e, a| {
                let xloc = xloc_of(arg(a, 3))?;
                let (l, r) = (x_of(arg(a, 1)), x_of(arg(a, 2)));
                check_x(e, xloc, l)?;
                check_x(e, xloc, r)?;
                with_box(s, a, |b| {
                    (b.left, b.right, b.xloc) = (l, r, xloc);
                    Ok(())
                })
            }),
        ),
        (
            "box.set_border_color",
            "series box id, series color color",
            "void",
            D(|s, _, a| {
                let c = color_of(arg(a, 1));
                with_box(s, a, |b| {
                    b.border_color = c;
                    Ok(())
                })
            }),
        ),
        (
            "box.set_border_width",
            "series box id, series int width",
            "void",
            D(|s, _, a| {
                let w = width_of(arg(a, 1), 0);
                with_box(s, a, |b| {
                    b.border_width = w;
                    Ok(())
                })
            }),
        ),
        (
            "box.set_border_style",
            "series box id, series string style",
            "void",
            D(|s, _, a| {
                let st = line_style_of(arg(a, 1));
                with_box(s, a, |b| {
                    b.border_style = st;
                    Ok(())
                })
            }),
        ),
        (
            "box.set_extend",
            "series box id, series string extend",
            "void",
            D(|s, _, a| {
                let x = extend_of(arg(a, 1));
                with_box(s, a, |b| {
                    b.extend = x;
                    Ok(())
                })
            }),
        ),
        (
            "box.set_bgcolor",
            "series box id, series color color",
            "void",
            D(|s, _, a| {
                let c = color_of(arg(a, 1));
                with_box(s, a, |b| {
                    b.bgcolor = c;
                    Ok(())
                })
            }),
        ),
        (
            "box.set_text",
            "series box id, series string text",
            "void",
            D(|s, _, a| {
                let t = str_of(arg(a, 1)).to_owned();
                with_box(s, a, |b| {
                    b.text.text = t;
                    Ok(())
                })
            }),
        ),
        (
            "box.set_text_size",
            "series box id, series string/int size",
            "void",
            D(|s, _, a| {
                let z = size_of(arg(a, 1));
                with_box(s, a, |b| {
                    b.text.size = z;
                    Ok(())
                })
            }),
        ),
        (
            "box.set_text_color",
            "series box id, series color text_color",
            "void",
            D(|s, _, a| {
                let c = color_of(arg(a, 1));
                with_box(s, a, |b| {
                    b.text.color = c;
                    Ok(())
                })
            }),
        ),
        (
            "box.set_text_halign",
            "series box id, series string text_halign",
            "void",
            D(|s, _, a| {
                let h = halign_of(arg(a, 1));
                with_box(s, a, |b| {
                    b.text.halign = h;
                    Ok(())
                })
            }),
        ),
        (
            "box.set_text_valign",
            "series box id, series string text_valign",
            "void",
            D(|s, _, a| {
                let v = valign_of(arg(a, 1));
                with_box(s, a, |b| {
                    b.text.valign = v;
                    Ok(())
                })
            }),
        ),
        (
            "box.set_text_wrap",
            "series box id, series string wrap",
            "void",
            D(|s, _, a| {
                let w = TextWrap::parse(str_of(arg(a, 1))).unwrap_or_default();
                with_box(s, a, |b| {
                    b.text.wrap = w;
                    Ok(())
                })
            }),
        ),
        (
            "box.set_text_font_family",
            "series box id, series string text_font_family",
            "void",
            D(|s, _, a| {
                let f = font_of(arg(a, 1));
                with_box(s, a, |b| {
                    b.text.font = f;
                    Ok(())
                })
            }),
        ),
        (
            "box.set_text_formatting",
            "series box id, series int text_formatting",
            "void",
            D(|s, _, a| {
                let f = format_of(arg(a, 1));
                with_box(s, a, |b| {
                    b.text.format = f;
                    Ok(())
                })
            }),
        ),
        (
            "box.get_left",
            "series box id",
            "series int",
            D(|s, _, a| get_box(s, a, |b| opt_int(b.left))),
        ),
        (
            "box.get_right",
            "series box id",
            "series int",
            D(|s, _, a| get_box(s, a, |b| opt_int(b.right))),
        ),
        (
            "box.get_top",
            "series box id",
            "series float",
            D(|s, _, a| get_box(s, a, |b| Value::float(b.top))),
        ),
        (
            "box.get_bottom",
            "series box id",
            "series float",
            D(|s, _, a| get_box(s, a, |b| Value::float(b.bottom))),
        ),
        ("box.copy", "series box id", "series box", D(box_copy)),
        (
            "box.delete",
            "series box id",
            "void",
            D(|s, _, a| delete(ObjKind::Box, s, a)),
        ),
        // ---- table ----
        (
            "table.new",
            "series string position, series int columns, series int rows, series color bgcolor = na, \
             series color frame_color = na, series int frame_width = 0, series color border_color = na, \
             series int border_width = 0, const bool force_overlay = false",
            "series table",
            D(table_new),
        ),
        (
            "table.cell",
            "series table table_id, series int column, series int row, series string text = \"\", \
             series float width = 0, series float height = 0, series color text_color = color.black, \
             series string text_halign = text.align_center, series string text_valign = text.align_center, \
             series string/int text_size = size.normal, series color bgcolor = na, series string tooltip = na, \
             series string text_font_family = font.family_default, series int text_formatting = text.format_none",
            "void",
            D(table_cell),
        ),
        (
            "table.clear",
            "series table table_id, series int start_column, series int start_row, \
             series int end_column = na, series int end_row = na",
            "void",
            D(table_clear),
        ),
        (
            "table.merge_cells",
            "series table table_id, series int start_column, series int start_row, \
             series int end_column, series int end_row",
            "void",
            D(table_merge),
        ),
        (
            "table.set_position",
            "series table table_id, series string position",
            "void",
            D(|s, _, a| {
                let p = Position::parse(str_of(arg(a, 1))).unwrap_or_default();
                with_table(s, a, |t| {
                    t.obj.position = p;
                    Ok(())
                })
            }),
        ),
        (
            "table.set_bgcolor",
            "series table table_id, series color bgcolor",
            "void",
            D(|s, _, a| {
                let c = color_of(arg(a, 1));
                with_table(s, a, |t| {
                    t.obj.bgcolor = c;
                    Ok(())
                })
            }),
        ),
        (
            "table.set_frame_color",
            "series table table_id, series color frame_color",
            "void",
            D(|s, _, a| {
                let c = color_of(arg(a, 1));
                with_table(s, a, |t| {
                    t.obj.frame_color = c;
                    Ok(())
                })
            }),
        ),
        (
            "table.set_frame_width",
            "series table table_id, series int frame_width",
            "void",
            D(|s, _, a| {
                let w = width_of(arg(a, 1), 0);
                with_table(s, a, |t| {
                    t.obj.frame_width = w;
                    Ok(())
                })
            }),
        ),
        (
            "table.set_border_color",
            "series table table_id, series color border_color",
            "void",
            D(|s, _, a| {
                let c = color_of(arg(a, 1));
                with_table(s, a, |t| {
                    t.obj.border_color = c;
                    Ok(())
                })
            }),
        ),
        (
            "table.set_border_width",
            "series table table_id, series int border_width",
            "void",
            D(|s, _, a| {
                let w = width_of(arg(a, 1), 0);
                with_table(s, a, |t| {
                    t.obj.border_width = w;
                    Ok(())
                })
            }),
        ),
        (
            "table.delete",
            "series table table_id",
            "void",
            D(|s, _, a| delete(ObjKind::Table, s, a)),
        ),
        // ---- linefill ----
        (
            "linefill.new",
            "series line line1, series line line2, series color color",
            "series linefill",
            D(linefill_new),
        ),
        (
            "linefill.set_color",
            "series linefill id, series color color",
            "void",
            D(|s, _, a| {
                if let Some(id) = id_of(arg(a, 0), ObjKind::Linefill)
                    && let Some(f) = s.linefills.get_mut(&id)
                {
                    f.color = color_of(arg(a, 1));
                    s.changed = true;
                }
                Ok(Value::Void)
            }),
        ),
        (
            "linefill.get_line1",
            "series linefill id",
            "series line",
            D(|s, _, a| {
                Ok(id_of(arg(a, 0), ObjKind::Linefill)
                    .and_then(|id| s.linefills.get(&id))
                    .map_or(Value::Na, |f| super::store::handle(ObjKind::Line, f.line1)))
            }),
        ),
        (
            "linefill.get_line2",
            "series linefill id",
            "series line",
            D(|s, _, a| {
                Ok(id_of(arg(a, 0), ObjKind::Linefill)
                    .and_then(|id| s.linefills.get(&id))
                    .map_or(Value::Na, |f| super::store::handle(ObjKind::Line, f.line2)))
            }),
        ),
        (
            "linefill.delete",
            "series linefill id",
            "void",
            D(|s, _, a| delete(ObjKind::Linefill, s, a)),
        ),
        // ---- polyline ----
        (
            "polyline.new",
            "series array<chart.point> points, series bool curved = false, \
             series bool closed = false, series string xloc = xloc.bar_index, \
             series color line_color = color.blue, series color fill_color = na, \
             series string line_style = line.style_solid, series int line_width = 1, \
             const bool force_overlay = false",
            "series polyline",
            D(polyline_new),
        ),
        (
            "polyline.delete",
            "series polyline id",
            "void",
            D(|s, _, a| delete(ObjKind::Polyline, s, a)),
        ),
        // ---- chart.point ----
        (
            "chart.point.new",
            "series int time, series int index, series float price",
            "series chart.point",
            D(|_, _, a| {
                Ok(point_value(ChartPoint {
                    time: x_of(arg(a, 0)),
                    index: x_of(arg(a, 1)),
                    price: arg(a, 2).f64(),
                }))
            }),
        ),
        (
            "chart.point.from_index",
            "series int index, series float price",
            "series chart.point",
            D(|_, _, a| {
                Ok(point_value(ChartPoint {
                    time: None,
                    index: x_of(arg(a, 0)),
                    price: arg(a, 1).f64(),
                }))
            }),
        ),
        (
            "chart.point.from_time",
            "series int time, series float price",
            "series chart.point",
            D(|_, _, a| {
                Ok(point_value(ChartPoint {
                    time: x_of(arg(a, 0)),
                    index: None,
                    price: arg(a, 1).f64(),
                }))
            }),
        ),
        (
            "chart.point.now",
            "series float price = close",
            "series chart.point",
            D(|_, e, a| {
                Ok(point_value(ChartPoint {
                    time: Some(e.time),
                    index: Some(e.bar_index),
                    price: arg(a, 0).f64(),
                }))
            }),
        ),
        (
            "chart.point.copy",
            "chart.point id",
            "series chart.point",
            D(|_, _, a| Ok(point_of(arg(a, 0)).map_or(Value::Na, point_value))),
        ),
    ];
    v.extend(cell_setters());
    v.shrink_to_fit();
    v
}

/// `table.cell_set_*(table_id, column, row, value)`.
fn cell_setters() -> Vec<Row> {
    use Impl::Draw as D;
    let row = |name: &'static str, param: &'static str, f: DrawFn| -> Row {
        (
            name,
            leak(format!(
                "series table table_id, series int column, series int row, {param}"
            )),
            "void",
            D(f),
        )
    };
    vec![
        row("table.cell_set_text", "series string text", |s, _, a| {
            with_cell(s, a, |c, v| c.text.text = str_of(v).to_owned())
        }),
        row(
            "table.cell_set_bgcolor",
            "series color bgcolor",
            |s, _, a| with_cell(s, a, |c, v| c.bgcolor = color_of(v)),
        ),
        row(
            "table.cell_set_text_color",
            "series color text_color",
            |s, _, a| with_cell(s, a, |c, v| c.text.color = color_of(v)),
        ),
        row(
            "table.cell_set_text_size",
            "series string/int text_size",
            |s, _, a| with_cell(s, a, |c, v| c.text.size = size_of(v)),
        ),
        row(
            "table.cell_set_text_halign",
            "series string text_halign",
            |s, _, a| with_cell(s, a, |c, v| c.text.halign = halign_of(v)),
        ),
        row(
            "table.cell_set_text_valign",
            "series string text_valign",
            |s, _, a| with_cell(s, a, |c, v| c.text.valign = valign_of(v)),
        ),
        row("table.cell_set_width", "series float width", |s, _, a| {
            with_cell(s, a, |c, v| c.width = cell_num(v))
        }),
        row("table.cell_set_height", "series float height", |s, _, a| {
            with_cell(s, a, |c, v| c.height = cell_num(v))
        }),
        row(
            "table.cell_set_tooltip",
            "series string tooltip",
            |s, _, a| with_cell(s, a, |c, v| c.tooltip = str_of(v).to_owned()),
        ),
        row(
            "table.cell_set_text_font_family",
            "series string text_font_family",
            |s, _, a| with_cell(s, a, |c, v| c.text.font = font_of(v)),
        ),
        row(
            "table.cell_set_text_formatting",
            "series int text_formatting",
            |s, _, a| with_cell(s, a, |c, v| c.text.format = format_of(v)),
        ),
    ]
}

/// Cell width/height: percent of the pane, `na` = 0 (fit).
fn cell_num(v: &Value) -> f64 {
    let x = v.f64();
    if x.is_nan() { 0.0 } else { x.clamp(0.0, 100.0) }
}

/// The constants of the drawing namespaces: `(name, value)`.
pub(crate) fn constants() -> Vec<(&'static str, Value)> {
    let mut out = Vec::new();
    let mut strs = |prefix: &str, names: &mut dyn Iterator<Item = &'static str>| {
        for n in names {
            out.push((leak(format!("{prefix}{n}")), Value::str(n)));
        }
    };
    strs("xloc.", &mut XLoc::ALL.iter().map(|x| x.name()));
    strs("yloc.", &mut YLoc::ALL.iter().map(|x| x.name()));
    strs("extend.", &mut Extend::ALL.iter().map(|x| x.name()));
    strs("line.style_", &mut LineStyle::ALL.iter().map(|x| x.name()));
    strs(
        "label.style_",
        &mut LabelStyle::ALL.iter().map(|x| x.name()),
    );
    strs("position.", &mut Position::ALL.iter().map(|x| x.name()));
    strs(
        "font.family_",
        &mut FontFamily::ALL.iter().map(|x| x.name()),
    );
    strs("text.wrap_", &mut TextWrap::ALL.iter().map(|x| x.name()));
    strs(
        "text.align_",
        &mut ["left", "center", "right", "top", "bottom"].into_iter(),
    );
    out.push(("text.format_none", Value::Int(0)));
    out.push(("text.format_bold", Value::Int(1)));
    out.push(("text.format_italic", Value::Int(2)));
    out
}

/// Namespaces added by this module.
pub(crate) const NAMESPACES: &[&str] = &[
    "line", "label", "box", "table", "linefill", "polyline", "chart", "xloc", "yloc", "extend",
    "position", "font", "text",
];
