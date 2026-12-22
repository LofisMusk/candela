//! Indicator geometry: turns Pine outputs into scene triangles, rectangles and text.
//!
//! Everything is computed in physical pixels and clipped to the indicator's pane on the CPU
//! (triangles crossing the pane edge are clipped with Sutherland–Hodgman), so the renderer
//! needs no scissor state. Only bars in (or next to) the visible range are visited; the
//! work per frame is proportional to the visible bars, not to the series length.

use crate::chart::Chart;
use crate::indicator::{Indicator, LineStyle, Location, OutputDesc, OutputSpec, PlotStyle, Shape};
use crate::layout::{Rect, text_width};
use crate::legend::pine_color;
use crate::price_scale::{PriceScale, PriceScaleMode};
use crate::scene::{Layer, Painter, TextAlign, Vertex};
use crate::theme::Color;

/// How far (bars) lines that bridge `na` look left of the view for their previous point.
const BRIDGE_LOOKBACK: usize = 2000;
/// Gap between a bar and a shape placed above/below it (logical px).
const SHAPE_GAP: f64 = 4.0;
/// Font size of shape texts (logical px).
const SHAPE_FONT: f64 = 11.0;
/// Segments of a full circle.
const CIRCLE_SEGMENTS: usize = 16;

/// A point with its distance from the line centre (for anti-aliasing).
#[derive(Debug, Clone, Copy, PartialEq)]
struct P {
    x: f64,
    y: f64,
    d: f64,
}

/// Triangle sink clipped to a rectangle (physical px).
pub(crate) struct Mesh<'a> {
    out: &'a mut Vec<Vertex>,
    clip: Rect,
}

impl<'a> Mesh<'a> {
    pub(crate) fn new(out: &'a mut Vec<Vertex>, clip: Rect) -> Self {
        Self { out, clip }
    }

    fn emit(&mut self, color: Color, hw: f64, a: P, b: P, c: P) {
        for p in [a, b, c] {
            self.out.push(Vertex {
                x: p.x as f32,
                y: p.y as f32,
                color,
                dist: p.d as f32,
                half_width: hw as f32,
            });
        }
    }

    /// One triangle; `hw > 0` enables edge anti-aliasing (see [`Vertex`]).
    fn tri(&mut self, color: Color, hw: f64, a: P, b: P, c: P) {
        if color.a <= 0.0 {
            return;
        }
        let r = self.clip;
        let (x0, x1) = (a.x.min(b.x).min(c.x), a.x.max(b.x).max(c.x));
        let (y0, y1) = (a.y.min(b.y).min(c.y), a.y.max(b.y).max(c.y));
        if !(x0.is_finite() && x1.is_finite() && y0.is_finite() && y1.is_finite()) {
            return;
        }
        if x1 <= r.x || x0 >= r.right() || y1 <= r.y || y0 >= r.bottom() {
            return;
        }
        if x0 >= r.x && x1 <= r.right() && y0 >= r.y && y1 <= r.bottom() {
            self.emit(color, hw, a, b, c);
            return;
        }
        let poly = clip_polygon(&[a, b, c], &r);
        for i in 1..poly.len().saturating_sub(1) {
            self.emit(color, hw, poly[0], poly[i], poly[i + 1]);
        }
    }

    /// A triangle with a colour per corner, mixed linearly in between.
    fn tri_shaded(&mut self, pts: [(f64, f64); 3], colors: [Color; 3]) {
        let [a, b, c] = pts;
        let det = (b.1 - c.1) * (a.0 - c.0) + (c.0 - b.0) * (a.1 - c.1);
        if !det.is_finite() || det.abs() < 1e-9 || colors.iter().all(|c| c.a <= 0.0) {
            return;
        }
        // Corners made by clipping get the colour of their place in the triangle.
        let color_at = |p: &P| {
            let u = ((b.1 - c.1) * (p.x - c.0) + (c.0 - b.0) * (p.y - c.1)) / det;
            let v = ((c.1 - a.1) * (p.x - c.0) + (a.0 - c.0) * (p.y - c.1)) / det;
            mix(
                &colors,
                [u, v, 1.0 - u - v].map(|w| w.clamp(0.0, 1.0) as f32),
            )
        };
        let poly = clip_polygon(&pts.map(|(x, y)| P { x, y, d: 0.0 }), &self.clip);
        for i in 1..poly.len().saturating_sub(1) {
            for p in [poly[0], poly[i], poly[i + 1]] {
                self.out.push(Vertex {
                    x: p.x as f32,
                    y: p.y as f32,
                    color: color_at(&p),
                    dist: 0.0,
                    half_width: 0.0,
                });
            }
        }
    }

    /// Axis-aligned filled rectangle (no anti-aliasing).
    pub(crate) fn rect(&mut self, color: Color, x0: f64, y0: f64, x1: f64, y1: f64) {
        let (x0, x1) = (x0.min(x1), x0.max(x1));
        let (y0, y1) = (y0.min(y1), y0.max(y1));
        let p = |x, y| P { x, y, d: 0.0 };
        self.tri(color, 0.0, p(x0, y0), p(x1, y0), p(x1, y1));
        self.tri(color, 0.0, p(x0, y0), p(x1, y1), p(x0, y1));
    }

    /// Filled convex polygon (fan from the first point).
    pub(crate) fn polygon(&mut self, color: Color, pts: &[(f64, f64)]) {
        let p = |(x, y): (f64, f64)| P { x, y, d: 0.0 };
        for i in 1..pts.len().saturating_sub(1) {
            self.tri(color, 0.0, p(pts[0]), p(pts[i]), p(pts[i + 1]));
        }
    }

    /// Anti-aliased filled circle.
    pub(crate) fn circle(&mut self, color: Color, cx: f64, cy: f64, r: f64) {
        let outer = r + 1.0;
        let c = P {
            x: cx,
            y: cy,
            d: 0.0,
        };
        let rim = |k: usize| {
            let a = k as f64 / CIRCLE_SEGMENTS as f64 * std::f64::consts::TAU;
            P {
                x: cx + outer * a.cos(),
                y: cy + outer * a.sin(),
                d: outer,
            }
        };
        for k in 0..CIRCLE_SEGMENTS {
            self.tri(color, r, c, rim(k), rim(k + 1));
        }
    }

    /// Anti-aliased polyline `width` px wide with bevel joins. `colors[i]` is the colour of
    /// the segment from `pts[i]` to `pts[i + 1]`.
    pub(crate) fn polyline(&mut self, pts: &[(f64, f64)], colors: &[Color], width: f64) {
        let hw = (width / 2.0).max(0.5);
        let h = hw + 1.0;
        let mut prev_n: Option<(f64, f64)> = None;
        for (i, seg) in pts.windows(2).enumerate() {
            let ((x0, y0), (x1, y1)) = (seg[0], seg[1]);
            let (dx, dy) = (x1 - x0, y1 - y0);
            let len = dx.hypot(dy);
            let color = colors.get(i).copied().unwrap_or(Color::hex(0));
            if len < 1e-9 {
                continue;
            }
            let n = (-dy / len * h, dx / len * h);
            let q = |x: f64, y: f64, s: f64| P {
                x: x + n.0 * s,
                y: y + n.1 * s,
                d: h * s,
            };
            if let Some(pn) = prev_n {
                // Bevel join on both sides.
                let c = P {
                    x: x0,
                    y: y0,
                    d: 0.0,
                };
                for s in [1.0, -1.0] {
                    let a = P {
                        x: x0 + pn.0 * s,
                        y: y0 + pn.1 * s,
                        d: h,
                    };
                    let b = P {
                        x: x0 + n.0 * s,
                        y: y0 + n.1 * s,
                        d: h,
                    };
                    self.tri(color, hw, c, a, b);
                }
            }
            self.tri(color, hw, q(x0, y0, 1.0), q(x1, y1, 1.0), q(x1, y1, -1.0));
            self.tri(color, hw, q(x0, y0, 1.0), q(x1, y1, -1.0), q(x0, y0, -1.0));
            prev_n = Some(n);
        }
    }
}

/// Sutherland–Hodgman clipping of a convex polygon against `r`, interpolating `d`.
fn clip_polygon(poly: &[P], r: &Rect) -> Vec<P> {
    let mut cur: Vec<P> = poly.to_vec();
    #[allow(clippy::type_complexity)]
    let edges: [(&dyn Fn(&P) -> f64, ()); 4] = [
        (&|p: &P| p.x - r.x, ()),
        (&|p: &P| r.right() - p.x, ()),
        (&|p: &P| p.y - r.y, ()),
        (&|p: &P| r.bottom() - p.y, ()),
    ];
    for (inside, ()) in edges {
        if cur.is_empty() {
            break;
        }
        let mut next = Vec::with_capacity(cur.len() + 2);
        for i in 0..cur.len() {
            let a = cur[i];
            let b = cur[(i + 1) % cur.len()];
            let (da, db) = (inside(&a), inside(&b));
            if da >= 0.0 {
                next.push(a);
            }
            if (da >= 0.0) != (db >= 0.0) {
                let t = da / (da - db);
                next.push(P {
                    x: a.x + (b.x - a.x) * t,
                    y: a.y + (b.y - a.y) * t,
                    d: a.d + (b.d - a.d) * t,
                });
            }
        }
        cur = next;
    }
    cur
}

/// Weighted sum of three colours (straight alpha).
fn mix(c: &[Color; 3], w: [f32; 3]) -> Color {
    let sum = |f: fn(&Color) -> f32| f(&c[0]) * w[0] + f(&c[1]) * w[1] + f(&c[2]) * w[2];
    Color {
        r: sum(|c| c.r),
        g: sum(|c| c.g),
        b: sum(|c| c.b),
        a: sum(|c| c.a),
    }
}

/// The gradient of a `fill()` at one bar: `top` at the price `top_value`, `bottom` at
/// `bottom_value`, a linear mix between them, and the nearer colour beyond.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Gradient {
    top_value: f64,
    bottom_value: f64,
    top: Color,
    bottom: Color,
}

impl Gradient {
    fn at(&self, price: f64) -> Color {
        let span = self.top_value - self.bottom_value;
        let t = if span == 0.0 {
            f64::from(u8::from(price >= self.top_value))
        } else {
            ((price - self.bottom_value) / span).clamp(0.0, 1.0)
        };
        let none = self.bottom.with_alpha(0.0);
        mix(
            &[self.top, self.bottom, none],
            [t as f32, 1.0 - t as f32, 0.0],
        )
    }

    /// Part way (`t`) to another bar's gradient.
    fn lerp(&self, to: &Self, t: f64) -> Self {
        let v = |a: f64, b: f64| a + (b - a) * t;
        let c = |a: Color, b: Color| mix(&[a, b, b], [1.0 - t as f32, t as f32, 0.0]);
        Self {
            top_value: v(self.top_value, to.top_value),
            bottom_value: v(self.bottom_value, to.bottom_value),
            top: c(self.top, to.top),
            bottom: c(self.bottom, to.bottom),
        }
    }
}

/// One side of a strip of a gradient fill: x and the prices of the two plots.
#[derive(Debug, Clone, Copy)]
struct Side {
    x: f64,
    a: f64,
    b: f64,
    gradient: Gradient,
}

/// Steps of a gradient on a logarithmic scale, where equal price steps are not equal
/// pixel steps.
const LOG_GRADIENT_STEPS: usize = 12;

/// Snaps a coordinate to a pixel centre so thin lines stay crisp.
pub(crate) fn snap(v: f64) -> f64 {
    (v - 0.5).round() + 0.5
}

/// Pane geometry shared by all outputs of one indicator.
struct Ctx<'c> {
    chart: &'c Chart,
    p: &'c Painter,
    ind: &'c Indicator,
    pane: usize,
    rect: Rect,
    scale: &'c PriceScale,
    /// Data indices `lo..=hi` (before offsets) that can be visible, widened by one bar.
    vis: (i64, i64),
}

impl Ctx<'_> {
    fn x(&self, i: i64) -> f64 {
        self.chart.time.index_to_x(i as f64) * self.p.s
    }

    fn y(&self, v: f64) -> f64 {
        (self.rect.y + self.scale.price_to_y(v)) * self.p.s
    }

    /// Data indices to visit for `desc` (its offset and `show_last` applied).
    fn range(&self, desc: &OutputDesc) -> std::ops::RangeInclusive<usize> {
        let len = self.ind.len() as i64;
        let mut lo = (self.vis.0 - desc.offset).max(0);
        let hi = (self.vis.1 - desc.offset).min(len - 1);
        if let Some(n) = desc.show_last {
            lo = lo.max(len - n as i64);
        }
        if hi < lo {
            return std::ops::RangeInclusive::new(1, 0);
        }
        (lo as usize)..=(hi as usize)
    }
}

impl Chart {
    /// Indicator colour override of bar `i` (`barcolor()`), if any.
    pub(crate) fn bar_color(&self, i: usize) -> Option<Color> {
        let mut out = None;
        for ind in self.indicators.iter().filter(|x| x.visible()) {
            for (desc, data) in ind.outputs().iter().zip(ind.data()) {
                if desc.spec != OutputSpec::Barcolor || !desc.display.pane {
                    continue;
                }
                if let Some(j) = ind.data_index(desc, i) {
                    let c = data.color(0, j);
                    if c & 0xFF != 0 {
                        out = Some(pine_color(c));
                    }
                }
            }
        }
        out
    }

    /// `bgcolor()` of every visible indicator, behind the series of its pane.
    pub(crate) fn draw_bgcolors(&self, p: &Painter, layer: &mut Layer) {
        let Some((from, to)) = self.time.visible_range() else {
            return;
        };
        for ind in self.indicators.iter().filter(|x| x.visible()) {
            let Some(pane) = self.indicator_pane(ind.id()) else {
                continue;
            };
            let Some(pl) = self.layout.panes.get(pane) else {
                continue;
            };
            let clip = p.clip(&pl.rect);
            for (desc, data) in ind.outputs().iter().zip(ind.data()) {
                if desc.spec != OutputSpec::Bgcolor || !desc.display.pane {
                    continue;
                }
                // Runs of equal colour become one rectangle.
                let mut run: Option<(usize, usize, u32)> = None;
                let flush = |run: Option<(usize, usize, u32)>, layer: &mut Layer| {
                    if let Some((a, b, c)) = run {
                        let x0 = p.px(self.time.index_to_x(a as f64 - 0.5));
                        let x1 = p.px(self.time.index_to_x(b as f64 + 0.5));
                        Painter::push(layer, &clip, x0, clip.y, x1, clip.bottom(), pine_color(c));
                    }
                };
                for i in from..=to {
                    let c = ind.data_index(desc, i).map_or(0, |j| data.color(0, j));
                    run = match run {
                        Some((a, _, rc)) if rc == c && c & 0xFF != 0 => Some((a, i, c)),
                        r => {
                            flush(r, layer);
                            (c & 0xFF != 0).then_some((i, i, c))
                        }
                    };
                }
                flush(run, layer);
            }
        }
    }

    /// Plots, fills, hlines and shapes of every visible indicator.
    pub(crate) fn draw_indicators(&self, p: &Painter, layer: &mut Layer) {
        if self.bars.is_empty() || self.layout.pane.w <= 0.0 {
            return;
        }
        let w = self.layout.pane.w;
        let vis = (
            self.time.x_to_index(0.0).floor() as i64 - 1,
            self.time.x_to_index(w).ceil() as i64 + 1,
        );
        for ind in self.indicators.iter().filter(|x| x.visible()) {
            let Some(pane) = self.indicator_pane(ind.id()) else {
                continue;
            };
            let (Some(pl), Some(scale)) =
                (self.layout.panes.get(pane), self.pane_price_scale(pane))
            else {
                continue;
            };
            let ctx = Ctx {
                chart: self,
                p,
                ind,
                pane,
                rect: pl.rect,
                scale,
                vis,
            };
            let clip = p.clip(&pl.rect);
            // Fills first, so lines are drawn on top of them.
            for desc in ind.outputs() {
                if let OutputSpec::Fill {
                    a,
                    b,
                    hlines,
                    gradient,
                } = desc.spec
                {
                    let mut mesh = Mesh::new(&mut layer.tris, clip);
                    if gradient {
                        ctx.fill_gradient(&mut mesh, desc, a, b, hlines);
                    } else if hlines {
                        ctx.fill_hlines(&mut mesh, desc, a, b);
                    } else {
                        ctx.fill_plots(&mut mesh, desc, a, b);
                    }
                }
            }
            for desc in ind.outputs() {
                if !desc.display.pane {
                    continue;
                }
                match &desc.spec {
                    OutputSpec::Plot {
                        style,
                        linewidth,
                        histbase,
                    } => {
                        let mut mesh = Mesh::new(&mut layer.tris, clip);
                        ctx.plot(&mut mesh, desc, *style, *linewidth, *histbase);
                    }
                    OutputSpec::Hline {
                        linestyle,
                        linewidth,
                    } => {
                        let mut mesh = Mesh::new(&mut layer.tris, clip);
                        ctx.hline(&mut mesh, desc, *linestyle, *linewidth);
                    }
                    OutputSpec::Shape { .. } | OutputSpec::Char { .. } => {
                        ctx.shapes(layer, clip, desc);
                    }
                    OutputSpec::Arrow {
                        minheight,
                        maxheight,
                    } => {
                        let mut mesh = Mesh::new(&mut layer.tris, clip);
                        ctx.arrows(&mut mesh, desc, *minheight, *maxheight);
                    }
                    OutputSpec::Candle | OutputSpec::Bar => {
                        let mut mesh = Mesh::new(&mut layer.tris, clip);
                        ctx.candles(&mut mesh, desc);
                    }
                    OutputSpec::Fill { .. } | OutputSpec::Bgcolor | OutputSpec::Barcolor => {}
                }
            }
        }
    }
}

impl Ctx<'_> {
    fn data(&self, desc: &OutputDesc) -> &crate::indicator::OutputData {
        &self.ind.data()[desc.id as usize]
    }

    /// Physical point and colour of a plot at data index `j`, if drawable.
    fn point(&self, desc: &OutputDesc, j: usize) -> Option<(f64, f64, u32)> {
        let data = self.data(desc);
        let (v, c) = (data.value(0, j), data.color(0, j));
        v.is_finite()
            .then(|| (self.x(j as i64 + desc.offset), self.y(v), c))
    }

    fn plot(&self, mesh: &mut Mesh, desc: &OutputDesc, style: PlotStyle, lw: f64, base: f64) {
        let s = self.p.s;
        let width = (lw * s).round().max(1.0);
        let range = self.range(desc);
        match style {
            PlotStyle::Histogram | PlotStyle::Columns => {
                let yb = self.y(base);
                let w = if style == PlotStyle::Columns {
                    self.chart.body_width(self.p)
                } else {
                    width
                };
                for j in range {
                    if let Some((x, y, c)) = self.point(desc, j) {
                        let x0 = (x - (w / 2.0).floor()).round();
                        let (y0, y1) = (y.round(), yb.round());
                        let y1 = if (y1 - y0).abs() < 1.0 { y0 + 1.0 } else { y1 };
                        mesh.rect(pine_color(c), x0, y0, x0 + w, y1);
                    }
                }
            }
            PlotStyle::Circles | PlotStyle::Cross => {
                let r = (lw + 1.0) * s;
                for j in range {
                    if let Some((x, y, c)) = self.point(desc, j) {
                        let color = pine_color(c);
                        if style == PlotStyle::Circles {
                            mesh.circle(color, x, y, r);
                        } else {
                            let arm = r + 2.0 * s;
                            let t = width / 2.0;
                            mesh.rect(color, x - arm, y - t, x + arm, y + t);
                            mesh.rect(color, x - t, y - arm, x + t, y + arm);
                        }
                    }
                }
            }
            _ => self.line(mesh, desc, style, width, base),
        }
    }

    /// Line-like styles: line, step line and area, bridging or breaking at `na`.
    fn line(&self, mesh: &mut Mesh, desc: &OutputDesc, style: PlotStyle, width: f64, base: f64) {
        let bridge = matches!(
            style,
            PlotStyle::Line | PlotStyle::StepLine | PlotStyle::StepLineDiamond | PlotStyle::Area
        );
        let step = matches!(
            style,
            PlotStyle::StepLine | PlotStyle::StepLineDiamond | PlotStyle::StepLineBr
        );
        let area = matches!(style, PlotStyle::Area | PlotStyle::AreaBr);
        let range = self.range(desc);
        if range.is_empty() {
            return;
        }
        let mut start = *range.start();
        if bridge {
            // Find the previous valid point left of the view so the line enters from it.
            let data = self.data(desc);
            let floor = start.saturating_sub(BRIDGE_LOOKBACK);
            while start > floor && !data.value(0, start).is_finite() {
                start -= 1;
            }
        }
        let odd = (width as i64) % 2 == 1;
        let crisp = |v: f64| if odd { snap(v) } else { v.round() };
        let yb = self.y(base);
        let mut pts: Vec<(f64, f64)> = Vec::new();
        let mut cols: Vec<Color> = Vec::new();
        let mut diamonds: Vec<(f64, f64, Color)> = Vec::new();
        // Draws the current run; a lone point becomes a short tick so it stays visible.
        let flush =
            |pts: &mut Vec<(f64, f64)>, cols: &mut Vec<Color>, lone: Color, mesh: &mut Mesh| {
                if pts.len() >= 2 {
                    mesh.polyline(pts, cols, width);
                } else if let (Some(&(x, y)), false) = (pts.first(), area) {
                    mesh.rect(lone, x - width, y - width / 2.0, x + width, y + width / 2.0);
                }
                pts.clear();
                cols.clear();
            };
        let mut lone = Color::hex(0).with_alpha(0.0);
        for j in start..=*range.end() {
            let Some((x, y, c)) = self.point(desc, j) else {
                if !bridge {
                    flush(&mut pts, &mut cols, lone, mesh);
                }
                continue;
            };
            let (x, y) = (crisp(x), crisp(y));
            let color = pine_color(c);
            match pts.last().copied() {
                Some(_) if c & 0xFF == 0 => {
                    // An `na` colour hides the segment into this bar: start a new run.
                    flush(&mut pts, &mut cols, lone, mesh);
                    pts.push((x, y));
                }
                Some((x0, y0)) => {
                    if area {
                        let p = |x, y| P { x, y, d: 0.0 };
                        if step {
                            mesh.rect(color, x0, y0, x, yb);
                        } else {
                            mesh.tri(color, 0.0, p(x0, y0), p(x, y), p(x, yb));
                            mesh.tri(color, 0.0, p(x0, y0), p(x, yb), p(x0, yb));
                        }
                    }
                    if step {
                        pts.push((x, y0));
                        cols.push(color);
                    }
                    pts.push((x, y));
                    cols.push(color);
                }
                None => pts.push((x, y)),
            }
            lone = color;
            if style == PlotStyle::StepLineDiamond && c & 0xFF != 0 {
                diamonds.push((x, y, color));
            }
        }
        flush(&mut pts, &mut cols, lone, mesh);
        let r = width + 2.0 * self.p.s;
        for (x, y, c) in diamonds {
            mesh.polygon(c, &[(x, y - r), (x + r, y), (x, y + r), (x - r, y)]);
        }
    }

    fn hline(&self, mesh: &mut Mesh, desc: &OutputDesc, style: LineStyle, lw: f64) {
        let len = self.ind.len();
        if len == 0 {
            return;
        }
        let data = self.data(desc);
        let (v, c) = (data.value(0, len - 1), data.color(0, len - 1));
        if !v.is_finite() || c & 0xFF == 0 {
            return;
        }
        let s = self.p.s;
        let t = (lw * s).round().max(1.0);
        let y = (self.y(v) - t / 2.0).round();
        let dash = match style {
            LineStyle::Solid => 0.0,
            LineStyle::Dashed => 4.0,
            LineStyle::Dotted => 1.0 * lw,
        };
        let color = pine_color(c);
        let (x0, x1) = (self.rect.x * s, self.rect.right() * s);
        self.p.dashes(x0.round(), x1.round(), dash, |a, b| {
            mesh.rect(color, a, y, b, y + t);
        });
    }

    fn fill_hlines(&self, mesh: &mut Mesh, desc: &OutputDesc, a: u32, b: u32) {
        let len = self.ind.len();
        let data = self.ind.data();
        let (Some(da), Some(db), Some(df)) = (
            data.get(a as usize),
            data.get(b as usize),
            data.get(desc.id as usize),
        ) else {
            return;
        };
        if len == 0 {
            return;
        }
        let (va, vb, c) = (
            da.value(0, len - 1),
            db.value(0, len - 1),
            df.color(0, len - 1),
        );
        if va.is_finite() && vb.is_finite() && c & 0xFF != 0 {
            let s = self.p.s;
            mesh.rect(
                pine_color(c),
                self.rect.x * s,
                self.y(va).round(),
                self.rect.right() * s,
                self.y(vb).round(),
            );
        }
    }

    fn fill_plots(&self, mesh: &mut Mesh, desc: &OutputDesc, a: u32, b: u32) {
        let outs = self.ind.outputs();
        let (Some(oa), Some(ob)) = (outs.get(a as usize), outs.get(b as usize)) else {
            return;
        };
        let fill = self.data(desc);
        let pt = |o: &OutputDesc, i: i64| -> Option<(f64, f64)> {
            let j = self.ind.data_index(o, usize::try_from(i).ok()?)?;
            let v = self.data(o).value(0, j);
            v.is_finite().then(|| (self.x(i), self.y(v)))
        };
        let mut prev: Option<((f64, f64), (f64, f64))> = None;
        for i in self.vis.0.max(0)..=self.vis.1 {
            let cur = pt(oa, i).zip(pt(ob, i));
            let c = usize::try_from(i)
                .ok()
                .and_then(|i| self.ind.data_index(desc, i))
                .map_or(0, |j| fill.color(0, j));
            if let (Some(((x0, a0), (_, b0))), Some(((x1, a1), (_, b1)))) = (prev, cur)
                && c & 0xFF != 0
            {
                let color = pine_color(c);
                let p = |x, y| P { x, y, d: 0.0 };
                let (d0, d1) = (a0 - b0, a1 - b1);
                if d0 * d1 < 0.0 {
                    // The lines cross: two triangles meeting at the crossing.
                    let t = d0 / (d0 - d1);
                    let xc = x0 + (x1 - x0) * t;
                    let yc = a0 + (a1 - a0) * t;
                    mesh.tri(color, 0.0, p(x0, a0), p(x0, b0), p(xc, yc));
                    mesh.tri(color, 0.0, p(xc, yc), p(x1, a1), p(x1, b1));
                } else {
                    mesh.tri(color, 0.0, p(x0, a0), p(x1, a1), p(x1, b1));
                    mesh.tri(color, 0.0, p(x0, a0), p(x1, b1), p(x0, b0));
                }
            }
            prev = cur;
        }
    }

    /// The gradient of a fill at data index `j`; `None` when a value or colour is `na`.
    fn gradient(&self, desc: &OutputDesc, j: usize) -> Option<Gradient> {
        let data = self.data(desc);
        let (top_value, bottom_value) = (data.value(0, j), data.value(1, j));
        // `0` is `na`; a colour that only is fully transparent keeps its red, green and blue.
        let (top, bottom) = (data.color(0, j), data.color(1, j));
        (top_value.is_finite() && bottom_value.is_finite() && top != 0 && bottom != 0).then(|| {
            Gradient {
                top_value,
                bottom_value,
                top: pine_color(top),
                bottom: pine_color(bottom),
            }
        })
    }

    /// `fill()` with a gradient. At every bar the colours are exactly that bar's gradient;
    /// between two bars values and colours change linearly, so there are no seams.
    fn fill_gradient(&self, mesh: &mut Mesh, desc: &OutputDesc, a: u32, b: u32, hlines: bool) {
        let outs = self.ind.outputs();
        let (Some(oa), Some(ob)) = (outs.get(a as usize), outs.get(b as usize)) else {
            return;
        };
        if hlines {
            // Like the plain fill: the whole pane with the values of the last bar.
            let Some(last) = self.ind.len().checked_sub(1) else {
                return;
            };
            let (va, vb) = (self.data(oa).value(0, last), self.data(ob).value(0, last));
            if let (true, Some(gradient)) =
                (va.is_finite() && vb.is_finite(), self.gradient(desc, last))
            {
                let s = self.p.s;
                let side = |x| Side {
                    x,
                    a: va,
                    b: vb,
                    gradient,
                };
                self.gradient_strip(mesh, side(self.rect.x * s), side(self.rect.right() * s));
            }
            return;
        }
        let value = |o: &OutputDesc, i: usize| -> Option<f64> {
            let v = self.data(o).value(0, self.ind.data_index(o, i)?);
            v.is_finite().then_some(v)
        };
        let mut prev: Option<(f64, f64, f64, Option<Gradient>)> = None;
        for i in self.vis.0.max(0)..=self.vis.1 {
            let at = usize::try_from(i).unwrap_or(0);
            let cur = value(oa, at).zip(value(ob, at)).map(|(a, b)| {
                let g = self
                    .ind
                    .data_index(desc, at)
                    .and_then(|j| self.gradient(desc, j));
                (self.x(i), a, b, g)
            });
            if let (Some((x0, a0, b0, g0)), Some((x1, a1, b1, Some(g1)))) = (prev, cur) {
                let left = Side {
                    x: x0,
                    a: a0,
                    b: b0,
                    gradient: g0.unwrap_or(g1),
                };
                let right = Side {
                    x: x1,
                    a: a1,
                    b: b1,
                    gradient: g1,
                };
                let (d0, d1) = (self.y(a0) - self.y(b0), self.y(a1) - self.y(b1));
                if d0 * d1 < 0.0 {
                    // The plots cross: two triangles that meet at the crossing.
                    let t = d0 / (d0 - d1);
                    let y = self.y(a0) + (self.y(a1) - self.y(a0)) * t;
                    let price = self.scale.y_to_price(y / self.p.s - self.rect.y);
                    let mid = Side {
                        x: x0 + (x1 - x0) * t,
                        a: price,
                        b: price,
                        gradient: left.gradient.lerp(&right.gradient, t),
                    };
                    self.gradient_strip(mesh, left, mid);
                    self.gradient_strip(mesh, mid, right);
                } else {
                    self.gradient_strip(mesh, left, right);
                }
            }
            prev = cur;
        }
    }

    /// The area between two sides, cut where a gradient starts or ends so that the colours
    /// in between are linear.
    fn gradient_strip(&self, mesh: &mut Mesh, l: Side, r: Side) {
        let ys = |s: &Side| (self.y(s.a), self.y(s.b));
        let mut cuts = vec![0.0, 1.0];
        for s in [&l, &r] {
            let (ya, yb) = ys(s);
            if (yb - ya).abs() < 1e-6 {
                continue;
            }
            for v in [s.gradient.top_value, s.gradient.bottom_value] {
                let u = (self.y(v) - ya) / (yb - ya);
                if u > 0.0 && u < 1.0 {
                    cuts.push(u);
                }
            }
        }
        if self.scale.mode() == PriceScaleMode::Logarithmic {
            let n = LOG_GRADIENT_STEPS;
            cuts.extend((1..n).map(|k| k as f64 / n as f64));
        }
        cuts.sort_by(f64::total_cmp);
        cuts.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        // A gradient without height changes its colour at once: take the colour inside.
        let corner = |s: &Side, u: f64, inside: f64| {
            let (ya, yb) = ys(s);
            let price = |u: f64| {
                let y = ya + (yb - ya) * u;
                self.scale.y_to_price(y / self.p.s - self.rect.y)
            };
            let flat = s.gradient.top_value == s.gradient.bottom_value;
            let color = s.gradient.at(price(if flat { inside } else { u }));
            ((s.x, ya + (yb - ya) * u), color)
        };
        for w in cuts.windows(2) {
            let inside = (w[0] + w[1]) / 2.0;
            let (p0, c0) = corner(&l, w[0], inside);
            let (p1, c1) = corner(&r, w[0], inside);
            let (p2, c2) = corner(&r, w[1], inside);
            let (p3, c3) = corner(&l, w[1], inside);
            mesh.tri_shaded([p0, p1, p2], [c0, c1, c2]);
            mesh.tri_shaded([p0, p2, p3], [c0, c2, c3]);
        }
    }

    /// Y (physical) of a shape centre for bar data index `j`.
    fn shape_y(&self, loc: Location, j: usize, i: i64, v: f64, size: f64) -> Option<f64> {
        let s = self.p.s;
        let half = size * s / 2.0;
        let gap = SHAPE_GAP * s;
        let bar = usize::try_from(i)
            .ok()
            .and_then(|i| self.chart.bars.get(i))
            .or_else(|| self.chart.bars.get(j));
        let top = self.rect.y * s + gap + half;
        let bottom = self.rect.bottom() * s - gap - half;
        Some(match loc {
            Location::Absolute => self.y(v),
            Location::Top => top,
            Location::Bottom => bottom,
            Location::AboveBar if self.pane == 0 => self.y(bar?.high) - gap - half,
            Location::BelowBar if self.pane == 0 => self.y(bar?.low) + gap + half,
            Location::AboveBar => top,
            Location::BelowBar => bottom,
        })
    }

    fn shapes(&self, layer: &mut Layer, clip: Rect, desc: &OutputDesc) {
        let (shape, ch, loc, size, text) = match &desc.spec {
            OutputSpec::Shape {
                shape,
                location,
                size,
                text,
            } => (Some(*shape), None, *location, *size, text.as_str()),
            OutputSpec::Char {
                ch,
                location,
                size,
                text,
            } => (None, Some(ch.as_str()), *location, *size, text.as_str()),
            _ => return,
        };
        let s = self.p.s;
        let data = self.data(desc);
        let theme = &self.chart.theme;
        for j in self.range(desc) {
            let v = data.value(0, j);
            let drawn = v.is_finite() && (loc == Location::Absolute || v != 0.0);
            let c = data.color(0, j);
            if !drawn || c & 0xFF == 0 {
                continue;
            }
            let i = j as i64 + desc.offset;
            let Some(cy) = self.shape_y(loc, j, i, v, size) else {
                continue;
            };
            let cx = self.x(i);
            let color = pine_color(c);
            let tc = match data.color(1, j) {
                0 => color,
                t => pine_color(t),
            };
            let half = size * s / 2.0;
            let below = matches!(loc, Location::BelowBar | Location::Bottom);
            match (shape, ch) {
                (Some(Shape::LabelUp | Shape::LabelDown), _) if !text.is_empty() => {
                    let up = shape == Some(Shape::LabelUp);
                    let tw = (text_width(text, SHAPE_FONT) + 8.0) * s;
                    let th = (SHAPE_FONT + 6.0) * s;
                    let mut mesh = Mesh::new(&mut layer.tris, clip);
                    let (y0, y1) = if up {
                        (cy - half + 4.0 * s, cy - half + 4.0 * s + th)
                    } else {
                        (cy + half - 4.0 * s - th, cy + half - 4.0 * s)
                    };
                    mesh.rect(color, cx - tw / 2.0, y0, cx + tw / 2.0, y1);
                    let (tip, edge) = if up {
                        (y0 - 4.0 * s, y0)
                    } else {
                        (y1 + 4.0 * s, y1)
                    };
                    mesh.polygon(
                        color,
                        &[(cx, tip), (cx + 4.0 * s, edge), (cx - 4.0 * s, edge)],
                    );
                    let label_color = if data.color(1, j) == 0 {
                        theme.label_text
                    } else {
                        tc
                    };
                    self.text(layer, text, cx, (y0 + y1) / 2.0, label_color);
                    continue;
                }
                (Some(shape), _) => {
                    let mut mesh = Mesh::new(&mut layer.tris, clip);
                    draw_shape(&mut mesh, shape, color, cx, cy, half, s);
                }
                (None, Some(ch)) => {
                    if (cy / s) >= self.rect.y && (cy / s) <= self.rect.bottom() {
                        self.p.text(
                            layer,
                            ch.to_owned(),
                            cx / s,
                            cy / s,
                            size * 1.2,
                            color,
                            TextAlign::Center,
                        );
                    }
                }
                (None, None) => {}
            }
            if !text.is_empty() {
                let off = half + (SHAPE_FONT / 2.0 + 2.0) * s;
                let ty = if below { cy + off } else { cy - off };
                self.text(layer, text, cx, ty, tc);
            }
        }
    }

    /// Small text centred at physical (x, y), culled outside the pane.
    fn text(&self, layer: &mut Layer, text: &str, x: f64, y: f64, color: Color) {
        let s = self.p.s;
        let (lx, ly) = (x / s, y / s);
        if ly < self.rect.y || ly > self.rect.bottom() || lx < self.rect.x || lx > self.rect.right()
        {
            return;
        }
        self.p.text(
            layer,
            text.to_owned(),
            lx,
            ly,
            SHAPE_FONT,
            color,
            TextAlign::Center,
        );
    }

    fn arrows(&self, mesh: &mut Mesh, desc: &OutputDesc, minh: f64, maxh: f64) {
        let data = self.data(desc);
        let range = self.range(desc);
        let max = range
            .clone()
            .map(|j| data.value(0, j).abs())
            .filter(|v| v.is_finite())
            .fold(0.0, f64::max);
        if max <= 0.0 {
            return;
        }
        let s = self.p.s;
        for j in range {
            let v = data.value(0, j);
            if !v.is_finite() || v == 0.0 {
                continue;
            }
            let up = v > 0.0;
            let c = data.color(if up { 0 } else { 1 }, j);
            if c & 0xFF == 0 {
                continue;
            }
            let i = j as i64 + desc.offset;
            let h = (minh + (maxh - minh) * v.abs() / max) * s;
            let loc = if up {
                Location::BelowBar
            } else {
                Location::AboveBar
            };
            let Some(start) = self.shape_y(loc, j, i, v, 0.0) else {
                continue;
            };
            let cx = self.x(i);
            let color = pine_color(c);
            let head = 4.0 * s;
            let (tip, end) = if up {
                (start, start + h)
            } else {
                (start, start - h)
            };
            let dir = if up { 1.0 } else { -1.0 };
            mesh.polygon(
                color,
                &[
                    (cx, tip),
                    (cx + head, tip + dir * head),
                    (cx - head, tip + dir * head),
                ],
            );
            let t = s.max(1.0) / 2.0;
            mesh.rect(color, cx - t, tip + dir * head, cx + t, end);
        }
    }

    fn candles(&self, mesh: &mut Mesh, desc: &OutputDesc) {
        let data = self.data(desc);
        let s = self.p.s;
        let body = self.chart.body_width(self.p);
        let wick = self.p.line_width();
        for j in self.range(desc) {
            let [o, h, l, c] = [0, 1, 2, 3].map(|k| data.value(k, j));
            let col = data.color(0, j);
            if !(o.is_finite() && h.is_finite() && l.is_finite() && c.is_finite())
                || col & 0xFF == 0
            {
                continue;
            }
            let color = pine_color(col);
            let cx = self.x(j as i64 + desc.offset).round();
            let (yo, yh, yl, yc) = (
                self.y(o).round(),
                self.y(h).round(),
                self.y(l).round(),
                self.y(c).round(),
            );
            if desc.spec == OutputSpec::Candle {
                let wick_color = match data.color(1, j) {
                    0 => color,
                    w => pine_color(w),
                };
                let wx = cx - (wick / 2.0).floor();
                mesh.rect(wick_color, wx, yh, wx + wick, yl.max(yh + 1.0));
                let bx = cx - (body / 2.0).floor();
                mesh.rect(
                    color,
                    bx,
                    yo.min(yc),
                    bx + body,
                    yo.max(yc).max(yo.min(yc) + 1.0),
                );
            } else {
                let wx = cx - (wick / 2.0).floor();
                let arm = (body / 2.0).floor().max(s);
                mesh.rect(color, wx, yh, wx + wick, yl.max(yh + 1.0));
                mesh.rect(color, cx - arm, yo, wx, yo + wick);
                mesh.rect(color, wx + wick, yc, cx + arm + wick, yc + wick);
            }
        }
    }
}

/// Draws `shape` centred at (cx, cy) with half size `h` (physical px).
fn draw_shape(mesh: &mut Mesh, shape: Shape, color: Color, cx: f64, cy: f64, h: f64, s: f64) {
    let t = (h / 3.0).max(s);
    match shape {
        Shape::TriangleUp => {
            mesh.polygon(color, &[(cx, cy - h), (cx + h, cy + h), (cx - h, cy + h)])
        }
        Shape::TriangleDown => {
            mesh.polygon(color, &[(cx - h, cy - h), (cx + h, cy - h), (cx, cy + h)]);
        }
        Shape::ArrowUp => {
            mesh.polygon(
                color,
                &[(cx, cy - h), (cx + h * 0.8, cy), (cx - h * 0.8, cy)],
            );
            mesh.rect(color, cx - t / 2.0, cy, cx + t / 2.0, cy + h);
        }
        Shape::ArrowDown => {
            mesh.polygon(
                color,
                &[(cx - h * 0.8, cy), (cx + h * 0.8, cy), (cx, cy + h)],
            );
            mesh.rect(color, cx - t / 2.0, cy - h, cx + t / 2.0, cy);
        }
        Shape::Circle => mesh.circle(color, cx, cy, h),
        Shape::Square => mesh.rect(color, cx - h, cy - h, cx + h, cy + h),
        Shape::Diamond => {
            mesh.polygon(
                color,
                &[(cx, cy - h), (cx + h, cy), (cx, cy + h), (cx - h, cy)],
            );
        }
        Shape::Cross => {
            mesh.rect(color, cx - h, cy - t / 2.0, cx + h, cy + t / 2.0);
            mesh.rect(color, cx - t / 2.0, cy - h, cx + t / 2.0, cy + h);
        }
        Shape::XCross => {
            let d = h * std::f64::consts::FRAC_1_SQRT_2;
            mesh.polyline(&[(cx - d, cy - d), (cx + d, cy + d)], &[color], t);
            mesh.polyline(&[(cx - d, cy + d), (cx + d, cy - d)], &[color], t);
        }
        Shape::Flag => {
            let pole = t.min(2.0 * s);
            mesh.rect(color, cx - h, cy - h, cx - h + pole, cy + h);
            mesh.polygon(
                color,
                &[
                    (cx - h + pole, cy - h),
                    (cx + h, cy - h / 2.0),
                    (cx - h + pole, cy),
                ],
            );
        }
        Shape::LabelUp | Shape::LabelDown => {
            let up = shape == Shape::LabelUp;
            let (y0, y1) = (cy - h * 0.6, cy + h * 0.6);
            mesh.rect(color, cx - h, y0, cx + h, y1);
            let (tip, edge) = if up { (cy - h, y0) } else { (cy + h, y1) };
            mesh.polygon(
                color,
                &[(cx, tip), (cx + h / 2.0, edge), (cx - h / 2.0, edge)],
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::tests::chart;
    use crate::scene::{LAYER_BASE, LAYER_INDICATORS, tests::all_inside};
    use std::collections::BTreeMap;

    fn with(src: &str) -> Chart {
        let mut c = chart(300);
        c.add_indicator(src, BTreeMap::new()).unwrap();
        c
    }

    fn tris_with(c: &Chart, color: Color) -> usize {
        c.scene().layers[LAYER_INDICATORS]
            .tris
            .iter()
            .filter(|v| v.color == color)
            .count()
            / 3
    }

    #[test]
    fn clipping_keeps_triangles_inside() {
        let r = Rect::new(0.0, 0.0, 10.0, 10.0);
        let p = |x, y| P { x, y, d: 1.0 };
        let poly = clip_polygon(&[p(-5.0, 5.0), p(5.0, -5.0), p(15.0, 15.0)], &r);
        assert!(poly.len() >= 3);
        assert!(
            poly.iter()
                .all(|q| q.x >= -1e-9 && q.x <= 10.0 + 1e-9 && q.y >= -1e-9 && q.y <= 10.0 + 1e-9)
        );
        let mut out = Vec::new();
        let mut m = Mesh::new(&mut out, r);
        m.tri(
            Color::hex(0xFF0000),
            0.0,
            p(20.0, 20.0),
            p(30.0, 20.0),
            p(25.0, 30.0),
        );
        assert!(out.is_empty(), "fully outside");
    }

    #[test]
    fn line_plot_draws_visible_segments_with_aa() {
        let c = with(
            "//@version=6\nindicator(\"l\", overlay = true)\nplot(close, color = #FF0000, linewidth = 2)\n",
        );
        let scene = c.scene();
        let red = Color::hex(0xFF0000);
        let tris: Vec<_> = scene.layers[LAYER_INDICATORS]
            .tris
            .iter()
            .filter(|v| v.color == red)
            .collect();
        let (from, to) = c.time_scale().visible_range().unwrap();
        // two triangles per segment plus two bevel triangles per join
        assert!(tris.len() / 3 >= 2 * (to - from), "{}", tris.len());
        assert!(tris.iter().all(|v| v.half_width == 1.0));
        assert!(all_inside(&scene));
    }

    #[test]
    fn na_breaks_linebr_and_bridges_line() {
        let src = |style: &str| {
            format!(
                "//@version=6\nindicator(\"b\", overlay = true)\nplot(bar_index % 10 == 0 ? na : close, color = #00FF00, style = {style})\n"
            )
        };
        let br = tris_with(&with(&src("plot.style_linebr")), Color::hex(0x00FF00));
        let line = tris_with(&with(&src("plot.style_line")), Color::hex(0x00FF00));
        assert!(line > br, "bridging draws the gaps too: {line} vs {br}");
    }

    #[test]
    fn histogram_columns_area_fill_and_hline() {
        let c = with(
            "//@version=6\nindicator(\"h\")\nm = close - ta.sma(close, 10)\nplot(m, style = plot.style_columns, color = m > 0 ? #00FF00 : #FF0000)\na = plot(m * 2, color = #0000FF)\nb = plot(m * -2, color = #0000FF)\nfill(a, b, color = #FFFF0080)\nh1 = hline(1, color = #FF00FF)\nh2 = hline(-1, color = #FF00FF)\nfill(h1, h2, color = #00FFFF33)\nbgcolor(m > 0 ? #11223344 : na)\n",
        );
        let scene = c.scene();
        let ind = &scene.layers[LAYER_INDICATORS];
        let count = |col: u32| {
            ind.tris
                .iter()
                .filter(|v| v.color.to_rgba8() == pine_color(col).to_rgba8())
                .count()
        };
        assert!(count(0x00FF00FF) + count(0xFF0000FF) > 0, "columns");
        assert!(count(0xFFFF0080) > 0, "plot fill");
        assert!(count(0xFF00FFFF) > 0, "hlines");
        assert_eq!(count(0x00FFFF33), 6, "hline fill is one rectangle");
        // fills come before lines
        let first_fill = ind
            .tris
            .iter()
            .position(|v| v.color.to_rgba8() == pine_color(0xFFFF0080).to_rgba8());
        let first_line = ind
            .tris
            .iter()
            .position(|v| v.color == Color::hex(0x0000FF));
        assert!(first_fill < first_line);
        assert!(
            scene.layers[LAYER_BASE]
                .rects
                .iter()
                .any(|r| r.color.to_rgba8() == [0x11, 0x22, 0x33, 0x44]),
            "bgcolor"
        );
        let pane = c.layout().panes[1].rect;
        assert!(
            ind.tris
                .iter()
                .all(|v| f64::from(v.y) >= pane.y - 0.01 && f64::from(v.y) <= pane.bottom() + 0.01)
        );
        assert!(all_inside(&scene));
    }

    #[test]
    fn shapes_chars_and_barcolor() {
        let c = with(
            "//@version=6\nindicator(\"s\", overlay = true)\nup = close > open\nplotshape(up, style = shape.triangleup, location = location.belowbar, color = #00FF00, text = \"B\")\nplotshape(not up, style = shape.labeldown, location = location.abovebar, color = #FF0000, text = \"S\")\nplotchar(bar_index % 5 == 0, char = \"x\", location = location.top, color = #0000FF)\nplotarrow(up ? 1 : -1)\nbarcolor(up ? #FFFFFF : na)\n",
        );
        let scene = c.scene();
        let ind = &scene.layers[LAYER_INDICATORS];
        assert!(ind.tris.iter().any(|v| v.color == Color::hex(0x00FF00)));
        assert!(ind.tris.iter().any(|v| v.color == Color::hex(0xFF0000)));
        assert!(ind.texts.iter().any(|t| t.text == "B"));
        assert!(ind.texts.iter().any(|t| t.text == "S"));
        assert!(ind.texts.iter().any(|t| t.text == "x"));
        let (from, to) = c.time_scale().visible_range().unwrap();
        let ups = c.bars()[from..=to]
            .iter()
            .filter(|b| b.close > b.open)
            .count();
        let white = scene.layers[LAYER_BASE]
            .rects
            .iter()
            .filter(|r| r.color == Color::hex(0xFFFFFF))
            .count();
        assert!(
            white >= 2 * ups - 2,
            "barcolor overrides wick and body: {white} {ups}"
        );
        assert!(all_inside(&scene));
    }

    #[test]
    fn step_lines_circles_cross_candles_and_offsets() {
        for style in [
            "plot.style_stepline",
            "plot.style_stepline_diamond",
            "plot.style_steplinebr",
            "plot.style_area",
            "plot.style_areabr",
            "plot.style_circles",
            "plot.style_cross",
            "plot.style_histogram",
        ] {
            let c = with(&format!(
                "//@version=6\nindicator(\"x\", overlay = true)\nplot(close, color = #ABCDEF, style = {style}, offset = 3)\nplotcandle(open, high, low, close, color = #123456)\nplotbar(open, high, low, close, color = #654321)\n"
            ));
            let scene = c.scene();
            assert!(tris_with(&c, Color::hex(0xABCDEF)) > 10, "{style}");
            assert!(tris_with(&c, Color::hex(0x123456)) > 10);
            assert!(tris_with(&c, Color::hex(0x654321)) > 10);
            assert!(all_inside(&scene), "{style}");
        }
    }

    #[test]
    fn hidden_indicator_draws_nothing() {
        let mut c =
            with("//@version=6\nindicator(\"l\", overlay = true)\nplot(close, color = #FF0000)\n");
        let id = c.indicators()[0].id();
        c.set_indicator_visible(id, false);
        assert!(c.scene().layers[LAYER_INDICATORS].tris.is_empty());
    }

    /// Colours of the fill at the x of bar `i`, by price: (price, colour) of its corners.
    fn gradient_corners(c: &Chart, i: usize) -> Vec<(f64, Color)> {
        let x = c.time_scale().index_to_x(i as f64) as f32;
        let mut out: Vec<(f64, Color)> = c.scene().layers[LAYER_INDICATORS]
            .tris
            .iter()
            .filter(|v| v.half_width == 0.0 && (v.x - x).abs() < 0.01)
            .map(|v| (c.y_to_price(f64::from(v.y)), v.color))
            .collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-3);
        out
    }

    fn same(a: Color, b: [f32; 4]) {
        for (x, y) in [a.r, a.g, a.b, a.a].into_iter().zip(b) {
            assert!((x - y).abs() < 1e-3, "{a:?} {b:?}");
        }
    }

    #[test]
    fn gradient_fill_follows_the_contract() {
        // The area is 95..105, the gradient 98 (blue, half transparent) .. 102 (red).
        let c = with(
            "//@version=6\nindicator(\"g\", overlay = true)\na = plot(105, display = display.none)\nb = plot(95, display = display.none)\nfill(a, b, 102, 98, #FF0000, #0000FF80)\n",
        );
        let got = gradient_corners(&c, 290);
        let prices: Vec<_> = got.iter().map(|p| (p.0 * 100.0).round() / 100.0).collect();
        assert_eq!(prices, [95.0, 98.0, 102.0, 105.0]);
        let (red, blue) = ([1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 128.0 / 255.0]);
        same(got[0].1, blue);
        same(got[1].1, blue);
        same(got[2].1, red);
        same(got[3].1, red);
        assert!(all_inside(&c.scene()));

        // Top and bottom swapped, wider than the area: 40 % and 60 % of the way.
        let c = with(
            "//@version=6\nindicator(\"g\", overlay = true)\na = plot(102, display = display.none)\nb = plot(98, display = display.none)\nfill(a, b, 90, 110, #000000, #FFFFFF)\n",
        );
        let got = gradient_corners(&c, 290);
        assert_eq!(got.len(), 2);
        same(got[0].1, [0.4, 0.4, 0.4, 1.0]);
        same(got[1].1, [0.6, 0.6, 0.6, 1.0]);
    }

    #[test]
    fn gradient_fill_skips_na_and_crosses() {
        let src = |top: &str, color: &str| {
            format!(
                "//@version=6\nindicator(\"g\", overlay = true)\na = plot(bar_index % 2 == 0 ? 105 : 95, display = display.none)\nb = plot(100, display = display.none)\nfill(a, b, {top}, 95, {color}, #0000FF)\n"
            )
        };
        let n = |c: &Chart| c.scene().layers[LAYER_INDICATORS].tris.len();
        let all = with(&src("105", "#FF0000"));
        assert!(n(&all) > 0);
        assert!(all_inside(&all.scene()));
        // At a crossing the colour is the one of the price there (100: half way).
        let mid = all.scene().layers[LAYER_INDICATORS]
            .tris
            .iter()
            .filter(|v| (all.y_to_price(f64::from(v.y)) - 100.0).abs() < 1e-3)
            .map(|v| v.color)
            .collect::<Vec<_>>();
        assert!(!mid.is_empty());
        mid.iter().for_each(|c| same(*c, [0.5, 0.0, 0.5, 1.0]));
        assert_eq!(n(&with(&src("float(na)", "#FF0000"))), 0);
        assert_eq!(n(&with(&src("105", "color(na)"))), 0);
        // Transparent black is a colour, not `na`.
        assert!(n(&with(&src("105", "#00000000"))) > 0);
        // On a logarithmic scale the mix is still linear in price.
        let mut log = with(
            "//@version=6\nindicator(\"g\", overlay = true)\na = plot(200, display = display.none)\nb = plot(50, display = display.none)\nfill(a, b, 200, 50, #FFFFFF, #000000)\n",
        );
        log.set_price_scale_mode(PriceScaleMode::Logarithmic);
        log.set_auto_scale(false);
        log.scale_price(20.0);
        let got = gradient_corners(&log, 290);
        assert!(got.len() > 10);
        for (price, c) in got {
            assert!(
                (f64::from(c.r) - (price - 50.0) / 150.0).abs() < 2e-3,
                "{price} {c:?}"
            );
        }
    }

    #[test]
    fn gradient_between_hlines_covers_the_pane() {
        let c = with(
            "//@version=6\nindicator(\"g\", overlay = true)\na = hline(105)\nb = hline(95)\nfill(a, b, 105, 95, #FF0000, #0000FF)\n",
        );
        let tris: Vec<_> = c.scene().layers[LAYER_INDICATORS]
            .tris
            .iter()
            .filter(|v| {
                v.color.a == 1.0
                    && (v.color == Color::hex(0xFF0000) || v.color == Color::hex(0x0000FF))
            })
            .map(|v| v.x)
            .collect();
        assert_eq!(tris.len(), 6);
        let w = c.layout().pane.w as f32;
        assert!(tris.iter().all(|x| *x == 0.0 || *x == w));
    }
}
