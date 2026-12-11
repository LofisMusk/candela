//! Drawing geometry in logical pixels: coordinate mapping, line extension, magnet,
//! angle constraint and hit-testing. Renderer-independent; the painter turns a [`Geom`]
//! into triangles and text.

use candela_model::TimestampMs;

use super::model::{Drawing, DrawingKind, DrawingPoint, LineDash, MagnetMode};
use crate::chart::Chart;
use crate::layout::{Rect, text_width};
use crate::scene::TextAlign;
use crate::theme::Color;
use crate::time_scale::{index_to_time, time_to_index};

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

/// A line segment to draw (logical px).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Seg {
    pub a: (f64, f64),
    pub b: (f64, f64),
    pub color: Color,
    pub width: f64,
    pub dash: LineDash,
}

/// A text run to draw (logical px), optionally on a filled box.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Label {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub color: Color,
    pub align: TextAlign,
}

/// Everything a drawing consists of on screen.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Geom {
    pub fills: Vec<(Rect, Color)>,
    pub segs: Vec<Seg>,
    pub labels: Vec<Label>,
    /// Handle centres, indexed like [`handle_map`].
    pub handles: Vec<(f64, f64)>,
    /// Area that also hits the drawing (rectangle interior, text box).
    pub body: Option<Rect>,
}

/// Which part of a drawing was hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HitPart {
    /// The drawing itself (moves it as a whole).
    Body,
    /// Handle `i` (see [`handle_map`]).
    Handle(usize),
}

/// What dragging handle `i` changes: `(time from point a, price into point b)` as
/// `(index of the point whose time is set, index of the point whose price is set)`.
/// Rectangles have two extra corner handles that mix their points.
pub(crate) fn handle_map(kind: DrawingKind) -> &'static [(usize, usize)] {
    match kind {
        DrawingKind::Rectangle => &[(0, 0), (1, 1), (0, 1), (1, 0)],
        k if k.point_count() == 1 => &[(0, 0)],
        _ => &[(0, 0), (1, 1)],
    }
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

/// Time at a fractional logical index (interpolated between bars, extrapolated outside).
pub(crate) fn time_at_index(bars: &[candela_model::Bar], idx: f64) -> Option<TimestampMs> {
    if !idx.is_finite() {
        return None;
    }
    let f = idx.floor();
    let frac = idx - f;
    let t0 = index_to_time(bars, f as i64)?;
    if frac < 1e-9 {
        return Some(t0);
    }
    let t1 = index_to_time(bars, f as i64 + 1)?;
    Some(t0 + ((t1 - t0) as f64 * frac).round() as i64)
}

impl Chart {
    /// The price pane's rectangle (drawings live there).
    pub(crate) fn drawing_rect(&self) -> Rect {
        self.layout.pane
    }

    /// X of time `t` on the price pane (logical px).
    pub(crate) fn d_x(&self, t: TimestampMs) -> Option<f64> {
        time_to_index(&self.bars, t).map(|i| self.layout.pane.x + self.time.index_to_x(i))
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
        let time = index_to_time(&self.bars, self.d_bar(x))?;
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
                let time = index_to_time(&self.bars, self.d_bar(x))?;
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
                let time = index_to_time(&self.bars, bar)?;
                price.is_finite().then_some(DrawingPoint { time, price })
            }
        }
    }

    /// The drawing's colour (the theme accent unless set).
    pub(crate) fn drawing_color(&self, d: &Drawing) -> Color {
        d.style.color.unwrap_or(self.theme.accent)
    }

    /// Screen geometry of a drawing; `None` when it cannot be placed (no bars).
    pub(crate) fn drawing_geom(&self, d: &Drawing) -> Option<Geom> {
        let r = self.drawing_rect();
        let color = self.drawing_color(d);
        let st = &d.style;
        let seg = |a, b| Seg {
            a,
            b,
            color,
            width: st.width,
            dash: st.line_style,
        };
        let mut pts = Vec::with_capacity(d.points.len());
        for p in &d.points {
            pts.push((self.d_x(p.time)?, self.d_y(p.price)));
        }
        let mut g = Geom::default();
        match d.kind {
            DrawingKind::TrendLine | DrawingKind::Ray | DrawingKind::ExtendedLine => {
                let (a, b) = extend_segment(pts[0], pts[1], st.extend_left, st.extend_right, &r);
                g.segs.push(seg(a, b));
                g.handles = vec![pts[0], pts[1]];
            }
            DrawingKind::HorizontalLine => {
                let (x, y) = pts[0];
                g.segs.push(seg((r.x, y), (r.right(), y)));
                let hx = if (r.x..=r.right()).contains(&x) {
                    x
                } else {
                    r.x + r.w / 2.0
                };
                g.handles = vec![(hx, y)];
            }
            DrawingKind::HorizontalRay => {
                let (x, y) = pts[0];
                g.segs.push(seg((x, y), (r.right().max(x), y)));
                g.handles = vec![(x, y)];
            }
            DrawingKind::VerticalLine => {
                let (x, y) = pts[0];
                g.segs.push(seg((x, r.y), (x, r.bottom())));
                let hy = if (r.y..=r.bottom()).contains(&y) {
                    y
                } else {
                    r.y + r.h / 2.0
                };
                g.handles = vec![(x, hy)];
            }
            DrawingKind::FibRetracement => self.fib_geom(d, &pts, color, &mut g),
            DrawingKind::Rectangle => {
                let ((xa, ya), (xb, yb)) = (pts[0], pts[1]);
                let mut x0 = xa.min(xb);
                let mut x1 = xa.max(xb);
                if st.extend_left {
                    x0 = x0.min(r.x);
                }
                if st.extend_right {
                    x1 = x1.max(r.right());
                }
                let (y0, y1) = (ya.min(yb), ya.max(yb));
                let fill = st.fill_color.unwrap_or(color.with_alpha(RECT_FILL_ALPHA));
                let rect = Rect::new(x0, y0, x1 - x0, y1 - y0);
                g.fills.push((rect, fill));
                g.segs.extend([
                    seg((x0, y0), (x1, y0)),
                    seg((x1, y0), (x1, y1)),
                    seg((x1, y1), (x0, y1)),
                    seg((x0, y1), (x0, y0)),
                ]);
                g.body = Some(rect);
                g.handles = vec![pts[0], pts[1], (xa, yb), (xb, ya)];
            }
            DrawingKind::Text => {
                let (x, y) = pts[0];
                let size = st.font_size;
                let lh = size * NOTE_LINE_HEIGHT;
                let lines: Vec<&str> = st.text.split('\n').collect();
                let mut w: f64 = 0.0;
                for (i, line) in lines.iter().enumerate() {
                    w = w.max(text_width(line, size));
                    g.labels.push(Label {
                        text: (*line).to_owned(),
                        x,
                        y: y + i as f64 * lh,
                        size,
                        color,
                        align: TextAlign::Left,
                    });
                }
                let top = y - lh / 2.0;
                g.body = Some(Rect::new(x, top, w.max(size), lh * lines.len() as f64));
                g.handles = vec![(x, y)];
            }
        }
        Some(g)
    }

    fn fib_geom(&self, d: &Drawing, pts: &[(f64, f64)], color: Color, g: &mut Geom) {
        let r = self.drawing_rect();
        let st = &d.style;
        let ((xa, _), (xb, _)) = (pts[0], pts[1]);
        let mut x0 = xa.min(xb);
        let mut x1 = xa.max(xb);
        if st.extend_left {
            x0 = x0.min(r.x);
        }
        if st.extend_right {
            x1 = x1.max(r.right());
        }
        // The diagonal between the anchors, thin and dashed.
        g.segs.push(Seg {
            a: pts[0],
            b: pts[1],
            color: color.with_alpha(0.5 * color.a),
            width: 1.0,
            dash: LineDash::Dashed,
        });
        for level in st.fib_levels().iter().filter(|l| l.visible) {
            let price = fib_price(&d.points[0], &d.points[1], level.value);
            let y = self.d_y(price);
            let c = level.color.unwrap_or(color);
            g.segs.push(Seg {
                a: (x0, y),
                b: (x1, y),
                color: c,
                width: st.width,
                dash: st.line_style,
            });
            if !st.hide_labels {
                g.labels.push(Label {
                    text: format!(
                        "{} ({})",
                        format_ratio(level.value),
                        self.format_price(price)
                    ),
                    x: x0 + 4.0,
                    y: y - FIB_LABEL_FONT * 0.75,
                    size: FIB_LABEL_FONT,
                    color: c,
                    align: TextAlign::Left,
                });
            }
        }
        g.handles = vec![pts[0], pts[1]];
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
            let in_body = g.body.is_some_and(|b| {
                Rect::new(b.x - 2.0, b.y - 2.0, b.w + 4.0, b.h + 4.0).contains(x, y)
            });
            if on_line || in_body {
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
fn format_ratio(v: f64) -> String {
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

    #[test]
    fn fractional_index_times() {
        let bars: Vec<candela_model::Bar> = (0..3)
            .map(|i| candela_model::Bar {
                time: i * 100,
                open: 1.0,
                high: 1.0,
                low: 1.0,
                close: 1.0,
                volume: 0.0,
            })
            .collect();
        assert_eq!(time_at_index(&bars, 1.0), Some(100));
        assert_eq!(time_at_index(&bars, 1.5), Some(150));
        assert_eq!(time_at_index(&bars, 4.0), Some(400), "extrapolated");
        assert_eq!(time_at_index(&bars, -1.0), Some(-100));
        assert_eq!(time_at_index(&bars, f64::NAN), None);
    }
}
