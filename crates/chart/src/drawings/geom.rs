//! Drawing geometry in logical pixels: coordinate mapping, line extension, magnet,
//! angle constraint and hit-testing. Renderer-independent; the painter turns a [`Geom`]
//! into triangles and text.

use candela_model::TimestampMs;

use super::kinds::DrawingKind;
use super::model::{Drawing, DrawingPoint, LineDash, MagnetMode};
use super::stroke::Stroke;
use crate::chart::Chart;
use crate::layout::{LABEL_PADDING_X, Rect, text_width};
use crate::scene::TextAlign;
use crate::theme::Color;

/// Weak magnet: snap only within this distance of a bar's O/H/L/C (logical px).
pub const MAGNET_WEAK_DISTANCE: f64 = 24.0;
/// Hit tolerance around lines for mouse and pen (logical px, added to half the width).
pub const LINE_HIT_MOUSE: f64 = 5.0;
/// Hit tolerance around lines for touch.
pub const LINE_HIT_TOUCH: f64 = 12.0;
/// Hit radius of a handle for mouse and pen (logical px).
pub const HANDLE_HIT_MOUSE: f64 = 7.0;
/// Hit radius of a handle for touch: a 44 px target.
pub const HANDLE_HIT_TOUCH: f64 = 22.0;
/// Font size of fib level labels (logical px).
pub const FIB_LABEL_FONT: f64 = 11.0;
/// Line height of text notes, as a multiple of the font size.
pub const NOTE_LINE_HEIGHT: f64 = 1.3;
/// Opacity of a rectangle's default fill.
pub const RECT_FILL_ALPHA: f32 = 0.2;

/// Font size of statistics and pattern labels (logical px).
pub(crate) const INFO_FONT: f64 = 12.0;

/// A position in logical px.
pub(crate) type Pt = (f64, f64);

/// A line segment to draw (logical px).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Seg {
    pub a: (f64, f64),
    pub b: (f64, f64),
    pub color: Color,
    pub width: f64,
    pub dash: LineDash,
}

/// A text run to draw (logical px).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Label {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub color: Color,
    pub align: TextAlign,
}

/// A filled box behind labels, drawn over the lines.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Panel {
    pub rect: Rect,
    pub fill: Color,
    pub border: Option<Color>,
}

/// Everything a drawing consists of on screen, in draw order.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Geom {
    pub fills: Vec<(Rect, Color)>,
    pub polys: Vec<(Vec<Pt>, Color)>,
    pub segs: Vec<Seg>,
    pub strokes: Vec<Stroke>,
    pub panels: Vec<Panel>,
    pub labels: Vec<Label>,
    /// Handle centres; `Chart::drag_handle` says what each one changes.
    pub handles: Vec<Pt>,
    /// Areas that also hit the drawing (rectangle interior, text box).
    pub body: Vec<Rect>,
    /// Same, with any outline.
    pub shapes: Vec<Vec<Pt>>,
}

/// Which part of a drawing was hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HitPart {
    /// The drawing itself (moves it as a whole).
    Body,
    /// Handle `i` of [`Geom::handles`].
    Handle(usize),
}

/// Extends the segment `a`→`b` past `a` (`left`) and/or past `b` (`right`) up to the edges
/// of `r`. A degenerate segment or a line missing `r` is returned unchanged.
pub(crate) fn extend_segment(
    a: (f64, f64),
    b: (f64, f64),
    left: bool,
    right: bool,
    r: &Rect,
) -> ((f64, f64), (f64, f64)) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    if !(left || right) || (dx.abs() < 1e-9 && dy.abs() < 1e-9) {
        return (a, b);
    }
    let Some((t0, t1)) = line_rect_params(a, (dx, dy), r) else {
        return (a, b);
    };
    let ta = if left { t0.min(0.0) } else { 0.0 };
    let tb = if right { t1.max(1.0) } else { 1.0 };
    let at = |t: f64| (a.0 + dx * t, a.1 + dy * t);
    (at(ta), at(tb))
}

/// Liang–Barsky: the parameter range of the infinite line `a + t * d` inside `r`.
fn line_rect_params(a: (f64, f64), d: (f64, f64), r: &Rect) -> Option<(f64, f64)> {
    let (mut t0, mut t1) = (f64::NEG_INFINITY, f64::INFINITY);
    for (p, q) in [
        (-d.0, a.0 - r.x),
        (d.0, r.right() - a.0),
        (-d.1, a.1 - r.y),
        (d.1, r.bottom() - a.1),
    ] {
        if p.abs() < 1e-12 {
            if q < 0.0 {
                return None;
            }
            continue;
        }
        let t = q / p;
        if p < 0.0 {
            t0 = t0.max(t);
        } else {
            t1 = t1.min(t);
        }
    }
    (t0 <= t1).then_some((t0, t1))
}

/// Clips the segment `a`→`b` to `r`; `None` when it lies outside.
pub(crate) fn clip_segment(
    a: (f64, f64),
    b: (f64, f64),
    r: &Rect,
) -> Option<((f64, f64), (f64, f64))> {
    let d = (b.0 - a.0, b.1 - a.1);
    if d.0.abs() < 1e-12 && d.1.abs() < 1e-12 {
        return r.contains(a.0, a.1).then_some((a, b));
    }
    let (t0, t1) = line_rect_params(a, d, r)?;
    let (t0, t1) = (t0.max(0.0), t1.min(1.0));
    (t0 <= t1).then(|| {
        let at = |t: f64| (a.0 + d.0 * t, a.1 + d.1 * t);
        (at(t0), at(t1))
    })
}

/// Distance from `p` to the segment `a`→`b`.
pub(crate) fn dist_to_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 < 1e-12 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
    };
    (p.0 - a.0 - dx * t).hypot(p.1 - a.1 - dy * t)
}

/// Whether `p` is inside the polygon (even-odd rule).
pub(crate) fn in_polygon(p: Pt, poly: &[Pt]) -> bool {
    let mut inside = false;
    for (i, a) in poly.iter().enumerate() {
        let b = poly[(i + 1) % poly.len()];
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
    }
    inside
}

/// The point where the lines `a`–`b` and `c`–`d` cross.
pub(crate) fn intersection(a: Pt, b: Pt, c: Pt, d: Pt) -> Option<Pt> {
    let (r, s) = ((b.0 - a.0, b.1 - a.1), (d.0 - c.0, d.1 - c.1));
    let det = r.0 * s.1 - r.1 * s.0;
    if det.abs() < 1e-9 {
        return None;
    }
    let t = ((c.0 - a.0) * s.1 - (c.1 - a.1) * s.0) / det;
    Some((a.0 + r.0 * t, a.1 + r.1 * t))
}

/// Builds the geometry of one drawing. The kinds are in `lines.rs`, `position.rs`,
/// `fib.rs`, `shapes.rs`, `notes.rs` and `patterns.rs`.
pub(crate) struct Builder<'a> {
    pub chart: &'a Chart,
    pub d: &'a Drawing,
    /// The anchors on screen.
    pub pts: Vec<Pt>,
    pub color: Color,
    /// The price pane.
    pub r: Rect,
    pub g: Geom,
}

impl Builder<'_> {
    /// A line in the drawing's style.
    pub(crate) fn seg(&mut self, a: Pt, b: Pt) {
        self.seg_in(a, b, self.color);
    }

    /// Same, in another colour.
    pub(crate) fn seg_in(&mut self, a: Pt, b: Pt, color: Color) {
        self.g.segs.push(Seg {
            a,
            b,
            color,
            width: self.d.style.width,
            dash: self.d.style.line_style,
        });
    }

    /// A thin dashed helper line.
    pub(crate) fn helper(&mut self, a: Pt, b: Pt) {
        self.g.segs.push(Seg {
            a,
            b,
            color: self.color.with_alpha(0.5 * self.color.a),
            width: 1.0,
            dash: LineDash::Dashed,
        });
    }

    /// A line through many points in the drawing's style.
    pub(crate) fn stroke(&mut self, pts: Vec<Pt>, closed: bool, color: Color) {
        self.g.strokes.push(Stroke {
            pts,
            closed,
            color,
            width: self.d.style.width,
            dash: self.d.style.line_style,
        });
    }

    /// An open arrow head at `tip` of a line coming from `from`.
    pub(crate) fn arrow_head(&mut self, from: Pt, tip: Pt) {
        let (dx, dy) = (tip.0 - from.0, tip.1 - from.1);
        let len = dx.hypot(dy);
        if len < 1e-6 {
            return;
        }
        let size = 8.0 + 2.0 * self.d.style.width;
        let (ux, uy) = (dx / len * size, dy / len * size);
        let (sin, cos) = 0.45f64.sin_cos();
        let wing = |s: f64| {
            (
                tip.0 - ux * cos + uy * sin * s,
                tip.1 - uy * cos - ux * sin * s,
            )
        };
        self.g.strokes.push(Stroke {
            pts: vec![wing(1.0), tip, wing(-1.0)],
            closed: false,
            color: self.color,
            width: self.d.style.width,
            dash: LineDash::Solid,
        });
    }

    /// The fill colour, `None` when the user turned the fill off.
    pub(crate) fn fill_color(&self) -> Option<Color> {
        let c = self
            .d
            .style
            .fill_color
            .unwrap_or(self.color.with_alpha(self.d.kind.fill_alpha()));
        (c.a > 0.0).then_some(c)
    }

    /// Fills an outline; with `hit` its inside also selects the drawing.
    pub(crate) fn fill(&mut self, poly: Vec<Pt>, hit: bool) {
        if let Some(c) = self.fill_color() {
            if hit {
                self.g.shapes.push(poly.clone());
            }
            self.g.polys.push((poly, c));
        }
    }

    pub(crate) fn label(&mut self, text: String, x: f64, y: f64, color: Color, align: TextAlign) {
        self.g.labels.push(Label {
            text,
            x,
            y,
            size: INFO_FONT,
            color,
            align,
        });
    }

    /// A box of centred lines of text, `x` its centre and `y` its top.
    pub(crate) fn info_box(
        &mut self,
        lines: Vec<String>,
        x: f64,
        y: f64,
        fill: Color,
        border: Option<Color>,
    ) -> Rect {
        let lh = INFO_FONT * 1.4;
        let w = lines
            .iter()
            .map(|t| text_width(t, INFO_FONT))
            .fold(0.0, f64::max)
            + 2.0 * LABEL_PADDING_X;
        let rect = Rect::new(x - w / 2.0, y, w, lh * lines.len() as f64 + 4.0);
        self.g.panels.push(Panel { rect, fill, border });
        let color = if border.is_some() {
            self.chart.theme.text_primary
        } else {
            self.chart.theme.text_on(fill)
        };
        for (i, t) in lines.into_iter().enumerate() {
            let ly = y + 2.0 + lh * (i as f64 + 0.5);
            self.label(t, x, ly, color, TextAlign::Center);
        }
        rect
    }

    /// Handles at the anchors.
    pub(crate) fn anchor_handles(&mut self) {
        self.g.handles = self.pts.clone();
    }

    /// The segment `a`→`b`, extended to the pane's sides as the style says.
    pub(crate) fn extended(&self, a: Pt, b: Pt) -> (Pt, Pt) {
        let st = &self.d.style;
        extend_to_sides(a, b, st.extend_left, st.extend_right, &self.r)
    }

    /// Long enough to leave the pane from `p` in direction `dir`; `None` without one.
    pub(crate) fn far(&self, p: Pt, dir: Pt) -> Option<Pt> {
        let len = dir.0.hypot(dir.1);
        if len < 1e-6 || !len.is_finite() {
            return None;
        }
        let reach = self.r.w + self.r.h + (p.0 - self.r.x).abs() + (p.1 - self.r.y).abs();
        Some((p.0 + dir.0 / len * reach, p.1 + dir.1 / len * reach))
    }
}

/// Extends `a`→`b` past `a` and/or `b` to the left or right side of `r`, whichever lies in
/// that direction. Parallel lines extended this way end at the same x.
pub(crate) fn extend_to_sides(a: Pt, b: Pt, left: bool, right: bool, r: &Rect) -> (Pt, Pt) {
    let dx = b.0 - a.0;
    if dx.abs() < 1e-6 {
        return (a, b);
    }
    let at = |x: f64| (x, a.1 + (b.1 - a.1) * (x - a.0) / dx);
    let (mut p, mut q) = (a, b);
    if left {
        p = if dx > 0.0 {
            at(a.0.min(r.x))
        } else {
            at(a.0.max(r.right()))
        };
    }
    if right {
        q = if dx > 0.0 {
            at(b.0.max(r.right()))
        } else {
            at(b.0.min(r.x))
        };
    }
    (p, q)
}

impl Chart {
    /// The price pane's rectangle (drawings live there).
    pub(crate) fn drawing_rect(&self) -> Rect {
        self.layout.pane
    }

    /// X of time `t` on the price pane (logical px).
    pub(crate) fn d_x(&self, t: TimestampMs) -> Option<f64> {
        self.index_at(t)
            .map(|i| self.layout.pane.x + self.time.index_to_x(i))
    }

    /// Y of `price` on the price pane (logical px).
    pub(crate) fn d_y(&self, price: f64) -> f64 {
        self.layout.pane.y + self.price.price_to_y(price)
    }

    pub(crate) fn d_price(&self, y: f64) -> f64 {
        self.price.y_to_price(y - self.layout.pane.y)
    }

    fn d_bar(&self, x: f64) -> i64 {
        self.time.x_to_bar(x - self.layout.pane.x)
    }

    /// The point under (x, y): the time of the nearest bar (extrapolated past the ends)
    /// and the price at `y`. `None` without bars.
    pub(crate) fn d_point(&self, x: f64, y: f64) -> Option<DrawingPoint> {
        let time = self.time_at(self.d_bar(x))?;
        let price = self.d_price(y);
        price.is_finite().then_some(DrawingPoint { time, price })
    }

    /// The point exactly under (x, y), between bars too.
    pub(crate) fn d_point_free(&self, x: f64, y: f64) -> Option<DrawingPoint> {
        let index = self.time.x_to_index(x - self.layout.pane.x);
        let time = self.time_at_fraction(index)?;
        let price = self.d_price(y);
        price.is_finite().then_some(DrawingPoint { time, price })
    }

    /// The bar's O/H/L/C nearest to `y` when the magnet applies.
    pub(crate) fn magnet_price(&self, bar: i64, y: f64, mode: MagnetMode) -> Option<f64> {
        if mode == MagnetMode::Off {
            return None;
        }
        let b = self.bars.get(usize::try_from(bar).ok()?)?;
        let (v, d) = [b.open, b.high, b.low, b.close]
            .into_iter()
            .filter(|v| v.is_finite())
            .map(|v| (v, (self.d_y(v) - y).abs()))
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        (mode == MagnetMode::Strong || d <= MAGNET_WEAK_DISTANCE).then_some(v)
    }

    /// The point a pointer at (x, y) places: bar-snapped, then either constrained to 45°
    /// steps around `anchor` (when given) or snapped by the magnet.
    pub(crate) fn pointer_point(
        &self,
        x: f64,
        y: f64,
        magnet: MagnetMode,
        anchor: Option<DrawingPoint>,
    ) -> Option<DrawingPoint> {
        if let Some(a) = anchor
            && let Some(ax) = self.d_x(a.time)
        {
            return self.constrained_point(a, ax, x, y);
        }
        let mut p = self.d_point(x, y)?;
        if let Some(v) = self.magnet_price(self.d_bar(x), y, magnet) {
            p.price = v;
        }
        Some(p)
    }

    /// The point at (x, y) constrained to a multiple of 45° (in screen space) from `a`.
    fn constrained_point(&self, a: DrawingPoint, ax: f64, x: f64, y: f64) -> Option<DrawingPoint> {
        let ay = self.d_y(a.price);
        let (dx, dy) = (x - ax, y - ay);
        let step = std::f64::consts::FRAC_PI_4;
        let k = (dy.atan2(dx) / step).round() as i64;
        match k.rem_euclid(4) {
            0 => {
                // horizontal: same price
                let time = self.time_at(self.d_bar(x))?;
                Some(DrawingPoint {
                    time,
                    price: a.price,
                })
            }
            2 => {
                // vertical: same time
                let price = self.d_price(y);
                price.is_finite().then_some(DrawingPoint {
                    time: a.time,
                    price,
                })
            }
            _ => {
                // diagonal: snap x to a bar, then derive y so the angle stays exact
                let bar = self.d_bar(x);
                let bx = self.layout.pane.x + self.time.index_to_x(bar as f64);
                let sy = (k as f64 * step).sin().signum();
                let price = self.d_price(ay + sy * (bx - ax).abs());
                let time = self.time_at(bar)?;
                price.is_finite().then_some(DrawingPoint { time, price })
            }
        }
    }

    /// The drawing's colour (the theme accent unless set; arrows follow their direction).
    pub(crate) fn drawing_color(&self, d: &Drawing) -> Color {
        d.style.color.unwrap_or(match d.kind {
            DrawingKind::ArrowUp => self.theme.up,
            DrawingKind::ArrowDown => self.theme.down,
            k if k.is_position() => self.theme.text_secondary,
            _ => self.theme.accent,
        })
    }

    /// Screen geometry of a drawing; `None` when it cannot be placed (no bars).
    pub(crate) fn drawing_geom(&self, d: &Drawing) -> Option<Geom> {
        use DrawingKind as K;
        let mut pts = Vec::with_capacity(d.points.len());
        for p in &d.points {
            pts.push((self.d_x(p.time)?, self.d_y(p.price)));
        }
        let mut b = Builder {
            chart: self,
            d,
            pts,
            color: self.drawing_color(d),
            r: self.drawing_rect(),
            g: Geom::default(),
        };
        match d.kind {
            K::TrendLine | K::Ray | K::ExtendedLine | K::ArrowLine => b.straight_line(),
            K::InfoLine => b.info_line(),
            K::TrendAngle => b.trend_angle(),
            K::HorizontalLine | K::HorizontalRay | K::VerticalLine | K::CrossLine => {
                b.axis_line();
            }
            K::ParallelChannel => b.parallel_channel(),
            K::FlatChannel => b.flat_channel(),
            K::RegressionTrend => b.regression(),
            K::Pitchfork | K::SchiffPitchfork | K::ModifiedSchiffPitchfork | K::InsidePitchfork => {
                b.pitchfork()
            }
            K::LongPosition | K::ShortPosition => b.position(),
            K::FibRetracement | K::FibExtension => b.fib_levels(),
            K::FibChannel => b.fib_channel(),
            K::FibTimeZones => b.fib_time_zones(),
            K::FibFan | K::GannFan => b.fan(),
            K::FibCircles => b.fib_circles(),
            K::GannBox => b.gann_box(),
            K::Rectangle => b.rectangle(),
            K::RotatedRectangle => b.rotated_rectangle(),
            K::Ellipse | K::Circle => b.ellipse(),
            K::Triangle => b.triangle(),
            K::Path | K::Polyline => b.path(),
            K::Arc | K::Curve => b.curve(),
            K::Brush | K::Highlighter => b.freehand(),
            K::ArrowUp | K::ArrowDown => b.arrow_mark(),
            K::Text => b.text(),
            K::Callout => b.callout(),
            K::PriceLabel => b.price_label(),
            K::Note => b.note(),
            K::DateRange | K::PriceRange | K::DatePriceRange => b.range(),
            K::Xabcd | K::Abcd | K::ThreeDrives => b.ratio_pattern(),
            K::HeadShoulders => b.head_shoulders(),
            K::TrianglePattern => b.triangle_pattern(),
            K::ElliottImpulse | K::ElliottCorrection => b.elliott(),
        }
        Some(b.g)
    }

    /// The drawing under (x, y), topmost first; handles of the selected drawing win.
    pub(crate) fn hit_drawing(&self, x: f64, y: f64, touch: bool) -> Option<(usize, HitPart)> {
        let st = &self.drawings;
        if st.hidden || !self.drawing_rect().contains(x, y) {
            return None;
        }
        let (line_tol, handle_tol) = if touch {
            (LINE_HIT_TOUCH, HANDLE_HIT_TOUCH)
        } else {
            (LINE_HIT_MOUSE, HANDLE_HIT_MOUSE)
        };
        if let Some(i) = st.selected_index()
            && st.list[i].visible
            && let Some(g) = self.drawing_geom(&st.list[i])
        {
            let near = g
                .handles
                .iter()
                .enumerate()
                .map(|(k, h)| (k, (h.0 - x).hypot(h.1 - y)))
                .filter(|(_, d)| *d <= handle_tol)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((k, _)) = near {
                return Some((i, HitPart::Handle(k)));
            }
        }
        for (i, d) in st.list.iter().enumerate().rev() {
            if !d.visible {
                continue;
            }
            let Some(g) = self.drawing_geom(d) else {
                continue;
            };
            let on_line = g
                .segs
                .iter()
                .any(|s| dist_to_segment((x, y), s.a, s.b) <= line_tol + s.width / 2.0);
            let on_stroke = || {
                g.strokes.iter().any(|s| {
                    let tol = line_tol + s.width / 2.0;
                    s.pts
                        .windows(2)
                        .any(|w| dist_to_segment((x, y), w[0], w[1]) <= tol)
                        || s.closed
                            && s.pts.len() > 2
                            && dist_to_segment((x, y), s.pts[s.pts.len() - 1], s.pts[0]) <= tol
                })
            };
            let in_body = || {
                g.body
                    .iter()
                    .any(|b| Rect::new(b.x - 2.0, b.y - 2.0, b.w + 4.0, b.h + 4.0).contains(x, y))
                    || g.shapes.iter().any(|s| in_polygon((x, y), s))
            };
            if on_line || on_stroke() || in_body() {
                return Some((i, HitPart::Body));
            }
        }
        None
    }
}

/// Price of fib level `v` between the first point `a` (level 1) and the second `b`
/// (level 0).
pub fn fib_price(a: &DrawingPoint, b: &DrawingPoint, v: f64) -> f64 {
    b.price + (a.price - b.price) * v
}

/// `0.618`, `0.5`, `1`, `1.618`: up to three decimals without trailing zeros.
pub(crate) fn format_ratio(v: f64) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".to_owned()
    } else {
        s.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_reaches_the_edges() {
        let r = Rect::new(0.0, 0.0, 100.0, 100.0);
        let (a, b) = extend_segment((20.0, 20.0), (40.0, 40.0), false, true, &r);
        assert_eq!(a, (20.0, 20.0));
        assert!((b.0 - 100.0).abs() < 1e-9 && (b.1 - 100.0).abs() < 1e-9);
        let (a, b) = extend_segment((20.0, 50.0), (40.0, 50.0), true, true, &r);
        assert_eq!((a, b), ((0.0, 50.0), (100.0, 50.0)));
        // never shortened when a point lies outside
        let (a, b) = extend_segment((-50.0, 50.0), (40.0, 50.0), true, false, &r);
        assert_eq!((a, b), ((-50.0, 50.0), (40.0, 50.0)));
        // degenerate
        let p = (5.0, 5.0);
        assert_eq!(extend_segment(p, p, true, true, &r), (p, p));
    }

    #[test]
    fn clipping_and_distance() {
        let r = Rect::new(0.0, 0.0, 100.0, 100.0);
        let (a, b) = clip_segment((-100.0, 50.0), (200.0, 50.0), &r).unwrap();
        assert_eq!((a, b), ((0.0, 50.0), (100.0, 50.0)));
        assert!(clip_segment((-10.0, -10.0), (-5.0, 200.0), &r).is_none());
        assert_eq!(dist_to_segment((5.0, 5.0), (0.0, 0.0), (10.0, 0.0)), 5.0);
        assert_eq!(dist_to_segment((15.0, 0.0), (0.0, 0.0), (10.0, 0.0)), 5.0);
    }

    #[test]
    fn fib_prices_and_ratios() {
        let a = DrawingPoint {
            time: 0,
            price: 100.0,
        };
        let b = DrawingPoint {
            time: 1,
            price: 200.0,
        };
        assert_eq!(fib_price(&a, &b, 0.0), 200.0);
        assert_eq!(fib_price(&a, &b, 1.0), 100.0);
        assert_eq!(fib_price(&a, &b, 0.5), 150.0);
        assert!((fib_price(&a, &b, 0.618) - 138.2).abs() < 1e-9);
        assert!((fib_price(&a, &b, 0.236) - 176.4).abs() < 1e-9);
        assert_eq!(format_ratio(0.618), "0.618");
        assert_eq!(format_ratio(0.5), "0.5");
        assert_eq!(format_ratio(1.0), "1");
        assert_eq!(format_ratio(0.0), "0");
    }
}
