//! Pine drawing objects of the visible indicators (`line`, `label`, `box`, `table`,
//! `polyline`, `linefill`): geometry, painting and tooltip hit-testing.
//!
//! - **Where:** objects created with `force_overlay = true` go to the price pane, the others
//!   to their indicator's pane; everything is clipped to that pane on the CPU.
//! - **x:** `xloc.bar_index` values are chart bar indices (scripts run from the first loaded
//!   bar, so Pine's `bar_index` is the chart index), `xloc.bar_time` values go through
//!   [`time_to_index`] (extrapolated past both ends of the data).
//! - **Order:** at the end of the indicator layer (above plots), per indicator back to
//!   front: linefills, boxes, lines, polylines, labels. Tables of every indicator come last,
//!   so they stay readable over everything the scripts draw. All text of a layer is drawn
//!   after its triangles (see [`crate::scene`]).
//! - **Tooltips:** `label.new(tooltip = ...)` and `table.cell(tooltip = ...)` show under the
//!   mouse pointer (hover) or after a tap on touch screens, in the crosshair layer.

#[cfg(test)]
mod tests;
mod text;

use std::collections::HashMap;

use candela_model::Bar;
use candela_pine::drawing::{
    BoxObj, HAlign, LabelObj, LabelStyle, LineObj, LineStyle, PolylineObj, TableCell, TableObj,
    TextSize, TextWrap, VAlign, XLoc, YLoc,
};

use crate::chart::Chart;
use crate::drawings::geom::{Seg, extend_segment};
use crate::drawings::model::LineDash;
use crate::drawings::paint::line as stroke_seg;
use crate::indicator::Indicator;
use crate::layout::Rect;
use crate::legend::pine_color;
use crate::plots::Mesh;
use crate::price_scale::PriceScale;
use crate::scene::{Layer, Painter, TextPrim};
use crate::theme::Color;
use crate::time_scale::time_to_index;

pub(crate) use text::{TextBlock, font_size};

/// Distance of a table from the pane edges (logical px).
const TABLE_MARGIN: f64 = 8.0;
/// Gap between a label and the bar it sits on with `yloc.abovebar/belowbar`.
const BAR_GAP: f64 = 3.0;
/// Font size of tooltips.
const TOOLTIP_FONT: f64 = 12.0;
/// Polygons with more points than this are filled as a fan instead of ear clipping.
const EAR_CLIP_MAX: usize = 1024;
/// Segments per span of a curved polyline.
const CURVE_STEPS: usize = 12;

/// Maps object coordinates into one pane (logical px).
#[derive(Clone, Copy)]
struct Frame<'a> {
    bars: &'a [Bar],
    chart: &'a Chart,
    rect: Rect,
    scale: &'a PriceScale,
}

impl Frame<'_> {
    /// Fractional chart index of `x`.
    fn index(&self, x: Option<i64>, xloc: XLoc) -> Option<f64> {
        let x = x?;
        match xloc {
            XLoc::BarIndex => Some(x as f64),
            XLoc::BarTime => time_to_index(self.bars, x),
        }
    }

    fn x(&self, x: Option<i64>, xloc: XLoc) -> Option<f64> {
        let v = self.rect.x + self.chart.time.index_to_x(self.index(x, xloc)?);
        v.is_finite().then_some(v)
    }

    fn y(&self, price: f64) -> Option<f64> {
        if !price.is_finite() {
            return None;
        }
        let v = self.rect.y + self.scale.price_to_y(price);
        v.is_finite().then_some(v)
    }

    fn bar(&self, x: Option<i64>, xloc: XLoc) -> Option<&Bar> {
        let i = self.index(x, xloc)?.round();
        (i >= 0.0).then(|| self.bars.get(i as usize)).flatten()
    }

    /// End points of a line with `extend` applied (to the pane edges).
    fn line_points(&self, l: &LineObj) -> Option<((f64, f64), (f64, f64))> {
        let a = (self.x(l.x1, l.xloc)?, self.y(l.y1)?);
        let b = (self.x(l.x2, l.xloc)?, self.y(l.y2)?);
        Some(extend_segment(
            a,
            b,
            l.extend.left(),
            l.extend.right(),
            &self.rect,
        ))
    }
}

/// `Option<u32>` Pine colour to a chart colour; `None` for `na` and fully transparent.
fn color(c: Option<u32>) -> Option<Color> {
    c.map(pine_color).filter(|c| c.a > 0.0)
}

fn dash(style: LineStyle) -> LineDash {
    match style {
        LineStyle::Dotted => LineDash::Dotted,
        LineStyle::Dashed => LineDash::Dashed,
        _ => LineDash::Solid,
    }
}

fn scale_pts(pts: &[(f64, f64)], s: f64) -> Vec<(f64, f64)> {
    pts.iter().map(|&(x, y)| (x * s, y * s)).collect()
}

fn intersect(a: Rect, b: Rect) -> Rect {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let (x1, y1) = (a.right().min(b.right()), a.bottom().min(b.bottom()));
    Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

fn union(a: Rect, b: Rect) -> Rect {
    let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
    let (x1, y1) = (a.right().max(b.right()), a.bottom().max(b.bottom()));
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

/// Where the parts of a label go (logical px).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LabelGeom {
    /// Background bubble.
    pub bubble: Option<Rect>,
    /// Bubble pointer triangle.
    pub pointer: Option<[(f64, f64); 3]>,
    /// Shape style with its centre and size.
    pub shape: Option<(LabelStyle, f64, f64, f64)>,
    /// Text lines.
    pub block: TextBlock,
    /// Area the text block is placed in.
    pub text_area: Rect,
    /// Area that shows the tooltip.
    pub hit: Rect,
}

fn label_geom(f: &Frame, l: &LabelObj) -> Option<LabelGeom> {
    let ax = f.x(l.x, l.xloc)?;
    let ay = match l.yloc {
        YLoc::Price => f.y(l.y)?,
        YLoc::AboveBar => f.y(f.bar(l.x, l.xloc)?.high)? - BAR_GAP,
        YLoc::BelowBar => f.y(f.bar(l.x, l.xloc)?.low)? + BAR_GAP,
    };
    let fs = font_size(l.text.size);
    let block = TextBlock::new(&l.text.text, fs, None);
    let (bw, bh) = (block.width, block.height);
    let text_box = |cx: f64, cy: f64| Rect::new(cx - bw / 2.0, cy - bh / 2.0, bw, bh);
    use LabelStyle as S;
    match l.style {
        S::None | S::TextOutline => {
            let r = text_box(ax, ay);
            Some(LabelGeom {
                bubble: None,
                pointer: None,
                shape: None,
                block,
                text_area: r,
                hit: r,
            })
        }
        S::Xcross
        | S::Cross
        | S::TriangleUp
        | S::TriangleDown
        | S::Flag
        | S::Circle
        | S::ArrowUp
        | S::ArrowDown
        | S::Square
        | S::Diamond => {
            let sz = (fs * 1.2).round();
            let cy = match l.yloc {
                YLoc::AboveBar => ay - sz / 2.0,
                YLoc::BelowBar => ay + sz / 2.0,
                YLoc::Price => ay,
            };
            let below = l.yloc == YLoc::BelowBar
                || (l.yloc == YLoc::Price && matches!(l.style, S::TriangleUp | S::ArrowUp));
            let ty = if below {
                cy + sz / 2.0 + 2.0 + bh / 2.0
            } else {
                cy - sz / 2.0 - 2.0 - bh / 2.0
            };
            let text_area = text_box(ax, ty);
            let shape_r = Rect::new(ax - sz / 2.0, cy - sz / 2.0, sz, sz);
            Some(LabelGeom {
                bubble: None,
                pointer: None,
                shape: Some((l.style, ax, cy, sz)),
                hit: if block.lines.is_empty() {
                    shape_r
                } else {
                    union(shape_r, text_area)
                },
                block,
                text_area,
            })
        }
        _ => {
            let (px, py) = ((fs * 0.5).round(), (fs * 0.25).round());
            let w = (bw + 2.0 * px).max(fs);
            let h = (bh + 2.0 * py).max(fs);
            let ptr = (fs * 0.5).max(4.0);
            let (bubble, pointer) = match l.style {
                S::LabelUp => {
                    let r = Rect::new(ax - w / 2.0, ay + ptr, w, h);
                    (
                        r,
                        Some([(ax, ay), (ax + ptr, ay + ptr), (ax - ptr, ay + ptr)]),
                    )
                }
                S::LabelLeft => {
                    let r = Rect::new(ax + ptr, ay - h / 2.0, w, h);
                    (
                        r,
                        Some([(ax, ay), (ax + ptr, ay - ptr), (ax + ptr, ay + ptr)]),
                    )
                }
                S::LabelRight => {
                    let r = Rect::new(ax - ptr - w, ay - h / 2.0, w, h);
                    (
                        r,
                        Some([(ax, ay), (ax - ptr, ay + ptr), (ax - ptr, ay - ptr)]),
                    )
                }
                S::LabelLowerLeft => {
                    let r = Rect::new(ax + ptr / 2.0, ay - ptr / 2.0 - h, w, h);
                    let (cx, cy) = (r.x, r.bottom());
                    (r, Some([(ax, ay), (cx, cy - ptr), (cx + ptr, cy)]))
                }
                S::LabelLowerRight => {
                    let r = Rect::new(ax - ptr / 2.0 - w, ay - ptr / 2.0 - h, w, h);
                    let (cx, cy) = (r.right(), r.bottom());
                    (r, Some([(ax, ay), (cx - ptr, cy), (cx, cy - ptr)]))
                }
                S::LabelUpperLeft => {
                    let r = Rect::new(ax + ptr / 2.0, ay + ptr / 2.0, w, h);
                    let (cx, cy) = (r.x, r.y);
                    (r, Some([(ax, ay), (cx + ptr, cy), (cx, cy + ptr)]))
                }
                S::LabelUpperRight => {
                    let r = Rect::new(ax - ptr / 2.0 - w, ay + ptr / 2.0, w, h);
                    let (cx, cy) = (r.right(), r.y);
                    (r, Some([(ax, ay), (cx, cy + ptr), (cx - ptr, cy)]))
                }
                S::LabelCenter => (Rect::new(ax - w / 2.0, ay - h / 2.0, w, h), None),
                // label_down (default)
                _ => {
                    let r = Rect::new(ax - w / 2.0, ay - ptr - h, w, h);
                    (
                        r,
                        Some([(ax, ay), (ax - ptr, ay - ptr), (ax + ptr, ay - ptr)]),
                    )
                }
            };
            let text_area = Rect::new(bubble.x + px, bubble.y + py, w - 2.0 * px, h - 2.0 * py);
            Some(LabelGeom {
                bubble: Some(bubble),
                pointer,
                shape: None,
                block,
                text_area,
                hit: bubble,
            })
        }
    }
}

/// A laid-out table (logical px).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TableGeom<'a> {
    /// Outside of the frame.
    pub outer: Rect,
    /// Inside of the frame.
    pub inner: Rect,
    /// Left edge and width of each column.
    pub cols: Vec<(f64, f64)>,
    /// Top edge and height of each row.
    pub rows: Vec<(f64, f64)>,
    /// Visible cells (merged ones span several columns/rows) with their text.
    pub cells: Vec<(Rect, &'a TableCell, TextBlock)>,
}

fn cell_padding(size: f64) -> (f64, f64) {
    ((size * 0.4).round().max(2.0), (size * 0.2).round().max(1.0))
}

fn table_geom<'a>(pane: Rect, t: &'a TableObj) -> Option<TableGeom<'a>> {
    let (nc, nr) = (t.columns as usize, t.rows as usize);
    if nc == 0 || nr == 0 || pane.w <= 0.0 || pane.h <= 0.0 {
        return None;
    }
    // Merges: start cell -> end cell; covered cells are hidden.
    let mut span: HashMap<(u32, u32), (u32, u32)> = HashMap::new();
    let mut hidden: HashMap<(u32, u32), ()> = HashMap::new();
    for m in &t.merges {
        span.insert((m.start_column, m.start_row), (m.end_column, m.end_row));
        for c in m.start_column..=m.end_column {
            for r in m.start_row..=m.end_row {
                if (c, r) != (m.start_column, m.start_row) {
                    hidden.insert((c, r), ());
                }
            }
        }
    }
    let blocks: Vec<(&TableCell, TextBlock, f64, f64)> = t
        .cells
        .iter()
        .filter(|c| (c.column as usize) < nc && (c.row as usize) < nr)
        .filter(|c| !hidden.contains_key(&(c.column, c.row)))
        .map(|c| {
            let fs = font_size(c.text.size);
            let (px, py) = cell_padding(fs);
            let fixed_w = (c.width > 0.0).then(|| c.width / 100.0 * pane.w);
            let fixed_h = (c.height > 0.0).then(|| c.height / 100.0 * pane.h);
            let wrap = match (c.text.wrap, fixed_w) {
                (TextWrap::Auto, Some(w)) => Some((w - 2.0 * px).max(1.0)),
                _ => None,
            };
            let b = TextBlock::new(&c.text.text, fs, wrap);
            let w = fixed_w.unwrap_or(if b.lines.is_empty() {
                0.0
            } else {
                b.width + 2.0 * px
            });
            let h = fixed_h.unwrap_or(if b.lines.is_empty() {
                0.0
            } else {
                b.height + 2.0 * py
            });
            (c, b, w, h)
        })
        .collect();
    let mut col_w = vec![0.0f64; nc];
    let mut row_h = vec![0.0f64; nr];
    for (c, _, w, h) in &blocks {
        let end = span.get(&(c.column, c.row));
        if end.is_none_or(|e| e.0 == c.column) {
            col_w[c.column as usize] = col_w[c.column as usize].max(*w);
        }
        if end.is_none_or(|e| e.1 == c.row) {
            row_h[c.row as usize] = row_h[c.row as usize].max(*h);
        }
    }
    let bw = f64::from(t.border_width);
    // Merged cells wider/taller than their span grow its last column/row.
    for (c, _, w, h) in &blocks {
        if let Some(&(ec, er)) = span.get(&(c.column, c.row)) {
            let (c0, c1) = (c.column as usize, (ec as usize).min(nc - 1));
            let (r0, r1) = (c.row as usize, (er as usize).min(nr - 1));
            let have_w: f64 = col_w[c0..=c1].iter().sum::<f64>() + bw * (c1 - c0) as f64;
            if *w > have_w {
                col_w[c1] += w - have_w;
            }
            let have_h: f64 = row_h[r0..=r1].iter().sum::<f64>() + bw * (r1 - r0) as f64;
            if *h > have_h {
                row_h[r1] += h - have_h;
            }
        }
    }
    if col_w.iter().sum::<f64>() <= 0.0 || row_h.iter().sum::<f64>() <= 0.0 {
        return None;
    }
    let fw = f64::from(t.frame_width);
    let inner_w = col_w.iter().sum::<f64>() + bw * (nc - 1) as f64;
    let inner_h = row_h.iter().sum::<f64>() + bw * (nr - 1) as f64;
    if inner_w <= 0.0 || inner_h <= 0.0 {
        return None;
    }
    let (w, h) = (inner_w + 2.0 * fw, inner_h + 2.0 * fw);
    let x = match t.position.h() {
        -1 => pane.x + TABLE_MARGIN,
        0 => pane.x + (pane.w - w) / 2.0,
        _ => pane.right() - TABLE_MARGIN - w,
    };
    let y = match t.position.v() {
        -1 => pane.y + TABLE_MARGIN,
        0 => pane.y + (pane.h - h) / 2.0,
        _ => pane.bottom() - TABLE_MARGIN - h,
    };
    let outer = Rect::new(x, y, w, h);
    let inner = Rect::new(x + fw, y + fw, inner_w, inner_h);
    let mut cols = Vec::with_capacity(nc);
    let mut cx = inner.x;
    for &cw in &col_w {
        cols.push((cx, cw));
        cx += cw + bw;
    }
    let mut rows = Vec::with_capacity(nr);
    let mut ry = inner.y;
    for &rh in &row_h {
        rows.push((ry, rh));
        ry += rh + bw;
    }
    let cells = blocks
        .into_iter()
        .map(|(c, b, _, _)| {
            let (ec, er) = span
                .get(&(c.column, c.row))
                .map_or((c.column, c.row), |&(ec, er)| (ec, er));
            let (ec, er) = ((ec as usize).min(nc - 1), (er as usize).min(nr - 1));
            let (x0, _) = cols[c.column as usize];
            let (y0, _) = rows[c.row as usize];
            let x1 = cols[ec].0 + cols[ec].1;
            let y1 = rows[er].0 + rows[er].1;
            (Rect::new(x0, y0, x1 - x0, y1 - y0), c, b)
        })
        .collect();
    Some(TableGeom {
        outer,
        inner,
        cols,
        rows,
        cells,
    })
}

/// Triangulates a simple polygon by ear clipping (indices into `pts`). Polygons that are
/// not simple (or too large) fall back to a fan from the first point.
pub(crate) fn triangulate(pts: &[(f64, f64)]) -> Vec<[usize; 3]> {
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }
    let fan = |idx: &[usize], out: &mut Vec<[usize; 3]>| {
        for k in 1..idx.len().saturating_sub(1) {
            out.push([idx[0], idx[k], idx[k + 1]]);
        }
    };
    let mut out = Vec::with_capacity(n - 2);
    let mut idx: Vec<usize> = (0..n).collect();
    if n > EAR_CLIP_MAX {
        fan(&idx, &mut out);
        return out;
    }
    let area: f64 = (0..n)
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum();
    let sign = if area >= 0.0 { 1.0 } else { -1.0 };
    let cross = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| {
        (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
    };
    while idx.len() > 3 {
        let m = idx.len();
        let mut ear = None;
        for i in 0..m {
            let (ia, ib, ic) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
            let (a, b, c) = (pts[ia], pts[ib], pts[ic]);
            if cross(a, b, c) * sign <= 1e-12 {
                continue;
            }
            let inside = idx.iter().any(|&j| {
                if j == ia || j == ib || j == ic {
                    return false;
                }
                let p = pts[j];
                cross(a, b, p) * sign >= 0.0
                    && cross(b, c, p) * sign >= 0.0
                    && cross(c, a, p) * sign >= 0.0
            });
            if !inside {
                ear = Some(i);
                break;
            }
        }
        let Some(i) = ear else {
            break;
        };
        out.push([idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]]);
        idx.remove(i);
    }
    fan(&idx, &mut out);
    out
}

/// Fills a polygon given in physical px.
fn fill_polygon(mesh: &mut Mesh, c: Color, pts: &[(f64, f64)]) {
    for [a, b, d] in triangulate(pts) {
        mesh.polygon(c, &[pts[a], pts[b], pts[d]]);
    }
}

/// Catmull–Rom spline through `pts`.
fn curve(pts: &[(f64, f64)], closed: bool) -> Vec<(f64, f64)> {
    let n = pts.len();
    if n < 3 {
        return pts.to_vec();
    }
    let get = |i: isize| -> (f64, f64) {
        if closed {
            pts[i.rem_euclid(n as isize) as usize]
        } else {
            pts[i.clamp(0, n as isize - 1) as usize]
        }
    };
    let spans = if closed { n } else { n - 1 };
    let mut out = Vec::with_capacity(spans * CURVE_STEPS + 1);
    for i in 0..spans as isize {
        let (p0, p1, p2, p3) = (get(i - 1), get(i), get(i + 1), get(i + 2));
        for k in 0..CURVE_STEPS {
            let t = k as f64 / CURVE_STEPS as f64;
            let (t2, t3) = (t * t, t * t * t);
            let f = |a: f64, b: f64, c: f64, d: f64| {
                0.5 * (2.0 * b
                    + (c - a) * t
                    + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
                    + (3.0 * b - a - 3.0 * c + d) * t3)
            };
            out.push((f(p0.0, p1.0, p2.0, p3.0), f(p0.1, p1.1, p2.1, p3.1)));
        }
    }
    out.push(if closed { pts[0] } else { pts[n - 1] });
    out
}

/// Draws objects into one pane: holds the clip and the scale factor.
struct Pen<'m> {
    tris: &'m mut Vec<crate::scene::Vertex>,
    texts: &'m mut Vec<TextPrim>,
    /// Clip in physical px.
    clip: Rect,
    /// Clip in logical px (the pane).
    pane: Rect,
    s: f64,
}

impl Pen<'_> {
    fn mesh(&mut self) -> Mesh<'_> {
        Mesh::new(self.tris, self.clip)
    }

    /// A styled segment (logical px), with arrow heads for the arrow styles.
    fn segment(&mut self, a: (f64, f64), b: (f64, f64), c: Color, width: f64, style: LineStyle) {
        let seg = Seg {
            a,
            b,
            color: c,
            width,
            dash: dash(style),
        };
        let (clip, s) = (self.clip, self.s);
        stroke_seg(&mut self.mesh(), &clip, &seg, s);
        let head_a = matches!(style, LineStyle::ArrowLeft | LineStyle::ArrowBoth);
        let head_b = matches!(style, LineStyle::ArrowRight | LineStyle::ArrowBoth);
        if head_a {
            self.arrow_head(b, a, c, width);
        }
        if head_b {
            self.arrow_head(a, b, c, width);
        }
    }

    /// A filled arrow head at `tip`, pointing away from `from`.
    fn arrow_head(&mut self, from: (f64, f64), tip: (f64, f64), c: Color, width: f64) {
        let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
        let len = dx.hypot(dy);
        if len < 1e-9 {
            return;
        }
        let (ux, uy) = (dx / len, dy / len);
        let l = 6.0 + 2.0 * width;
        let hw = l * 0.5;
        let base = (tip.0 - ux * l, tip.1 - uy * l);
        let pts = [
            tip,
            (base.0 - uy * hw, base.1 + ux * hw),
            (base.0 + uy * hw, base.1 - ux * hw),
        ];
        let s = self.s;
        self.mesh().polygon(c, &scale_pts(&pts, s));
    }

    fn rect(&mut self, r: Rect, c: Color) {
        let s = self.s;
        self.mesh().rect(
            c,
            (r.x * s).round(),
            (r.y * s).round(),
            (r.right() * s).round(),
            (r.bottom() * s).round(),
        );
    }

    fn line(&mut self, f: &Frame, l: &LineObj) {
        let Some(c) = color(l.color) else {
            return;
        };
        let Some((a, b)) = f.line_points(l) else {
            return;
        };
        self.segment(a, b, c, f64::from(l.width.max(1)), l.style);
    }

    fn linefill(&mut self, f: &Frame, l1: &LineObj, l2: &LineObj, c: Color) {
        let (Some(p), Some(q)) = (f.line_points(l1), f.line_points(l2)) else {
            return;
        };
        let order = |(a, b): ((f64, f64), (f64, f64))| if a.0 <= b.0 { (a, b) } else { (b, a) };
        let ((a1, b1), (a2, b2)) = (order(p), order(q));
        let s = self.s;
        fill_polygon(&mut self.mesh(), c, &scale_pts(&[a1, b1, b2, a2], s));
    }

    fn boxed(&mut self, f: &Frame, b: &BoxObj) {
        let (Some(x0), Some(x1), Some(y0), Some(y1)) = (
            f.x(b.left, b.xloc),
            f.x(b.right, b.xloc),
            f.y(b.top),
            f.y(b.bottom),
        ) else {
            return;
        };
        let (mut x0, mut x1) = (x0.min(x1), x0.max(x1));
        let (y0, y1) = (y0.min(y1), y0.max(y1));
        if b.extend.left() {
            x0 = x0.min(self.pane.x - 1.0);
        }
        if b.extend.right() {
            x1 = x1.max(self.pane.right() + 1.0);
        }
        let r = Rect::new(x0, y0, x1 - x0, y1 - y0);
        if r.right() < self.pane.x - 50.0 || r.x > self.pane.right() + 50.0 {
            return;
        }
        if let Some(c) = color(b.bgcolor) {
            self.rect(r, c);
        }
        let bw = f64::from(b.border_width);
        if bw > 0.0
            && let Some(c) = color(b.border_color)
        {
            let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
            for k in 0..4 {
                self.segment(corners[k], corners[(k + 1) % 4], c, bw, b.border_style);
            }
        }
        let Some(tc) = color(b.text.color) else {
            return;
        };
        if b.text.text.is_empty() {
            return;
        }
        let pad = bw / 2.0 + 2.0;
        let area = Rect::new(r.x + pad, r.y + pad, r.w - 2.0 * pad, r.h - 2.0 * pad);
        let wrap = b.text.wrap == TextWrap::Auto;
        let block = if b.text.size == TextSize::Auto {
            TextBlock::fit(&b.text.text, area.w, area.h, wrap)
        } else {
            let fs = font_size(b.text.size);
            Some(TextBlock::new(&b.text.text, fs, wrap.then_some(area.w)))
        };
        if let Some(block) = block {
            let clip = intersect(r, self.pane);
            block.emit(
                self.texts,
                self.s,
                area,
                b.text.halign,
                b.text.valign,
                tc,
                clip,
            );
        }
    }

    fn polyline(&mut self, f: &Frame, pl: &PolylineObj) {
        let mut pts: Vec<(f64, f64)> = pl
            .points
            .iter()
            .filter_map(|p| Some((f.x(p.x, pl.xloc)?, f.y(p.y)?)))
            .collect();
        if pts.len() < 2 {
            return;
        }
        if pl.curved {
            pts = curve(&pts, pl.closed);
        } else if pl.closed {
            pts.push(pts[0]);
        }
        let s = self.s;
        if let Some(c) = color(pl.fill_color) {
            let mut poly = scale_pts(&pts, s);
            if poly.len() > 1 && poly.first() == poly.last() {
                poly.pop();
            }
            fill_polygon(&mut self.mesh(), c, &poly);
        }
        let Some(c) = color(pl.line_color) else {
            return;
        };
        let width = f64::from(pl.line_width.max(1));
        if dash(pl.line_style) == LineDash::Solid {
            let phys = scale_pts(&pts, s);
            let w = (width * s).round().max(1.0);
            self.mesh().polyline(&phys, &vec![c; phys.len()], w);
        } else {
            for w in pts.windows(2) {
                // dotted or dashed here, so no arrow heads per segment
                self.segment(w[0], w[1], c, width, pl.line_style);
            }
        }
        let n = pts.len();
        if matches!(pl.line_style, LineStyle::ArrowLeft | LineStyle::ArrowBoth) {
            self.arrow_head(pts[1], pts[0], c, width);
        }
        if matches!(pl.line_style, LineStyle::ArrowRight | LineStyle::ArrowBoth) {
            self.arrow_head(pts[n - 2], pts[n - 1], c, width);
        }
    }

    fn label(&mut self, f: &Frame, l: &LabelObj) {
        let Some(g) = label_geom(f, l) else {
            return;
        };
        if g.hit.right() < self.pane.x
            || g.hit.x > self.pane.right()
            || g.hit.bottom() < self.pane.y
            || g.hit.y > self.pane.bottom()
        {
            return;
        }
        let s = self.s;
        if let Some(c) = color(l.color) {
            if let Some(r) = g.bubble {
                self.rect(r, c);
            }
            if let Some(tri) = g.pointer {
                self.mesh().polygon(c, &scale_pts(&tri, s));
            }
            if let Some((style, cx, cy, sz)) = g.shape {
                self.shape(style, cx, cy, sz, c);
            }
        }
        if let Some(tc) = color(l.text.color) {
            g.block.emit(
                self.texts,
                s,
                g.text_area,
                l.text.halign,
                VAlign::Center,
                tc,
                self.pane,
            );
        }
    }

    /// A label shape centred on (cx, cy), `sz` px tall (logical).
    fn shape(&mut self, style: LabelStyle, cx: f64, cy: f64, sz: f64, c: Color) {
        let s = self.s;
        let h = sz / 2.0;
        let t = (sz / 6.0).max(1.0);
        let poly = |pen: &mut Self, pts: &[(f64, f64)]| {
            pen.mesh().polygon(c, &scale_pts(pts, s));
        };
        match style {
            LabelStyle::Xcross => {
                self.segment((cx - h, cy - h), (cx + h, cy + h), c, t, LineStyle::Solid);
                self.segment((cx - h, cy + h), (cx + h, cy - h), c, t, LineStyle::Solid);
            }
            LabelStyle::Cross => {
                self.segment((cx - h, cy), (cx + h, cy), c, t, LineStyle::Solid);
                self.segment((cx, cy - h), (cx, cy + h), c, t, LineStyle::Solid);
            }
            LabelStyle::TriangleUp => {
                poly(self, &[(cx, cy - h), (cx + h, cy + h), (cx - h, cy + h)]);
            }
            LabelStyle::TriangleDown => {
                poly(self, &[(cx - h, cy - h), (cx + h, cy - h), (cx, cy + h)]);
            }
            LabelStyle::Flag => {
                let x0 = cx - h * 0.6;
                self.rect(Rect::new(x0, cy - h, t.max(1.5), sz), c);
                self.rect(Rect::new(x0, cy - h, h * 1.4, h), c);
            }
            LabelStyle::Circle => {
                self.mesh().circle(c, cx * s, cy * s, h * s);
            }
            LabelStyle::ArrowUp => {
                poly(self, &[(cx, cy - h), (cx + h, cy), (cx - h, cy)]);
                self.rect(Rect::new(cx - h * 0.35, cy, h * 0.7, h), c);
            }
            LabelStyle::ArrowDown => {
                poly(self, &[(cx - h, cy), (cx + h, cy), (cx, cy + h)]);
                self.rect(Rect::new(cx - h * 0.35, cy - h, h * 0.7, h), c);
            }
            LabelStyle::Square => self.rect(Rect::new(cx - h, cy - h, sz, sz), c),
            LabelStyle::Diamond => {
                poly(
                    self,
                    &[(cx, cy - h), (cx + h, cy), (cx, cy + h), (cx - h, cy)],
                );
            }
            _ => {}
        }
    }

    fn table(&mut self, t: &TableObj) {
        let Some(g) = table_geom(self.pane, t) else {
            return;
        };
        if let Some(c) = color(t.bgcolor) {
            self.rect(g.inner, c);
        }
        let fw = f64::from(t.frame_width);
        if fw > 0.0
            && let Some(c) = color(t.frame_color)
        {
            let o = g.outer;
            self.rect(Rect::new(o.x, o.y, o.w, fw), c);
            self.rect(Rect::new(o.x, o.bottom() - fw, o.w, fw), c);
            self.rect(Rect::new(o.x, o.y + fw, fw, o.h - 2.0 * fw), c);
            self.rect(Rect::new(o.right() - fw, o.y + fw, fw, o.h - 2.0 * fw), c);
        }
        let bw = f64::from(t.border_width);
        if bw > 0.0
            && let Some(c) = color(t.border_color)
        {
            for &(x, w) in g.cols.iter().take(g.cols.len().saturating_sub(1)) {
                self.rect(Rect::new(x + w, g.inner.y, bw, g.inner.h), c);
            }
            for &(y, h) in g.rows.iter().take(g.rows.len().saturating_sub(1)) {
                self.rect(Rect::new(g.inner.x, y + h, g.inner.w, bw), c);
            }
        }
        for (r, cell, block) in &g.cells {
            if let Some(c) = color(cell.bgcolor) {
                self.rect(*r, c);
            }
            let Some(tc) = color(cell.text.color) else {
                continue;
            };
            let (px, py) = cell_padding(block.size);
            let area = Rect::new(r.x + px, r.y + py, r.w - 2.0 * px, r.h - 2.0 * py);
            let clip = intersect(*r, self.pane);
            block.emit(
                self.texts,
                self.s,
                area,
                cell.text.halign,
                cell.text.valign,
                tc,
                clip,
            );
        }
    }
}

fn pen<'m>(layer: &'m mut Layer, p: &Painter, pane: Rect) -> Pen<'m> {
    Pen {
        tris: &mut layer.tris,
        texts: &mut layer.texts,
        clip: p.clip(&pane),
        pane,
        s: p.s,
    }
}

impl Chart {
    /// The pane frame for an object of `ind`.
    fn pine_frame(&self, ind: &Indicator, overlay: bool) -> Option<Frame<'_>> {
        let pane = if overlay {
            0
        } else {
            self.indicator_pane(ind.id())?
        };
        Some(Frame {
            bars: &self.bars,
            chart: self,
            rect: self.layout.panes.get(pane)?.rect,
            scale: self.pane_price_scale(pane)?,
        })
    }

    /// The frame of pane `pane` (tests).
    #[cfg(test)]
    fn pine_frame_for_pane(&self, pane: usize) -> Option<Frame<'_>> {
        Some(Frame {
            bars: &self.bars,
            chart: self,
            rect: self.layout.panes.get(pane)?.rect,
            scale: self.pane_price_scale(pane)?,
        })
    }

    /// Pine drawing objects of every visible indicator, at the end of `layer`.
    pub(crate) fn draw_pine_objects(&self, p: &Painter, layer: &mut Layer) {
        if self.layout.pane.w <= 0.0 {
            return;
        }
        let visible = || {
            self.indicators
                .iter()
                .filter(|i| i.visible() && !i.drawings().is_empty())
        };
        for ind in visible() {
            let d = ind.drawings();
            let Some(own) = self.pine_frame(ind, false) else {
                continue;
            };
            let main = self.pine_frame(ind, true).unwrap_or(own);
            let frame = |overlay: bool| if overlay { main } else { own };
            if !d.linefills.is_empty() {
                let by_id: HashMap<u32, &LineObj> = d.lines.iter().map(|l| (l.id, l)).collect();
                for lf in &d.linefills {
                    let (Some(c), Some(l1), Some(l2)) =
                        (color(lf.color), by_id.get(&lf.line1), by_id.get(&lf.line2))
                    else {
                        continue;
                    };
                    let f = frame(l1.force_overlay);
                    if l2.force_overlay != l1.force_overlay {
                        continue;
                    }
                    pen(layer, p, f.rect).linefill(&f, l1, l2, c);
                }
            }
            for b in &d.boxes {
                let f = frame(b.force_overlay);
                pen(layer, p, f.rect).boxed(&f, b);
            }
            for l in &d.lines {
                let f = frame(l.force_overlay);
                pen(layer, p, f.rect).line(&f, l);
            }
            for pl in &d.polylines {
                let f = frame(pl.force_overlay);
                pen(layer, p, f.rect).polyline(&f, pl);
            }
            for l in &d.labels {
                let f = frame(l.force_overlay);
                pen(layer, p, f.rect).label(&f, l);
            }
        }
        for ind in visible() {
            for t in &ind.drawings().tables {
                if let Some(f) = self.pine_frame(ind, t.force_overlay) {
                    pen(layer, p, f.rect).table(t);
                }
            }
        }
    }

    /// Tooltip of the Pine label or table cell at (x, y) (logical px), top-most first.
    pub fn pine_tooltip_at(&self, x: f64, y: f64) -> Option<String> {
        for ind in self.indicators.iter().rev().filter(|i| i.visible()) {
            for t in ind.drawings().tables.iter().rev() {
                let Some(f) = self.pine_frame(ind, t.force_overlay) else {
                    continue;
                };
                if !f.rect.contains(x, y) {
                    continue;
                }
                let Some(g) = table_geom(f.rect, t) else {
                    continue;
                };
                if let Some((_, cell, _)) = g
                    .cells
                    .iter()
                    .rev()
                    .find(|(r, c, _)| !c.tooltip.is_empty() && r.contains(x, y))
                {
                    return Some(cell.tooltip.clone());
                }
            }
        }
        for ind in self.indicators.iter().rev().filter(|i| i.visible()) {
            for l in ind.drawings().labels.iter().rev() {
                if l.tooltip.is_empty() {
                    continue;
                }
                let Some(f) = self.pine_frame(ind, l.force_overlay) else {
                    continue;
                };
                if !f.rect.contains(x, y) {
                    continue;
                }
                if label_geom(&f, l).is_some_and(|g| g.hit.contains(x, y)) {
                    return Some(l.tooltip.clone());
                }
            }
        }
        None
    }

    /// Where a tooltip is shown: the mouse pointer (or long-press crosshair), else the
    /// last tap on an object with a tooltip.
    fn pine_tooltip_anchor(&self) -> Option<((f64, f64), String)> {
        [self.pointer, self.pine_tap]
            .into_iter()
            .flatten()
            .find_map(|(x, y)| self.pine_tooltip_at(x, y).map(|t| ((x, y), t)))
    }

    /// Tooltip box of the hovered/tapped label or table cell.
    pub(crate) fn draw_pine_tooltip(&self, p: &Painter, layer: &mut Layer) {
        let Some(((x, y), tip)) = self.pine_tooltip_anchor() else {
            return;
        };
        let block = TextBlock::new(&tip, TOOLTIP_FONT, Some(320.0));
        if block.lines.is_empty() {
            return;
        }
        let (px, py) = (8.0, 5.0);
        let (w, h) = (block.width + 2.0 * px, block.height + 2.0 * py);
        let full = self.layout.size;
        let mut bx = x + 12.0;
        let mut by = y + 16.0;
        if bx + w > full.right() {
            bx = (x - 12.0 - w).max(full.x);
        }
        if by + h > full.bottom() {
            by = (y - 8.0 - h).max(full.y);
        }
        let r = Rect::new(bx, by, w, h);
        let clip = p.clip(&full);
        p.rect(layer, &clip, r, self.theme.text_primary);
        let area = Rect::new(bx + px, by + py, block.width, block.height);
        block.emit(
            &mut layer.texts,
            p.s,
            area,
            HAlign::Left,
            VAlign::Top,
            self.theme.bg_chart,
            full,
        );
    }

    /// A tap at (x, y) (touch): remembers it if it hit an object with a tooltip, else
    /// clears the shown tooltip.
    pub(crate) fn pine_tap(&mut self, x: f64, y: f64) {
        let hit = self.pine_tooltip_at(x, y).map(|_| (x, y));
        if hit != self.pine_tap {
            self.pine_tap = hit;
            self.dirty = true;
        }
    }
}
