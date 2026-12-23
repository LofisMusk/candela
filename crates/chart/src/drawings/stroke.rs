//! Lines with many points: smoothing and simplifying freehand strokes, curves, dashes, and
//! ribbons without overlap (so translucent strokes have an even colour).

use super::geom::Pt;
use super::model::LineDash;
use crate::layout::Rect;
use crate::plots::Mesh;
use crate::scene::Vertex;
use crate::theme::Color;

/// Segments per span of a smoothed stroke.
const SMOOTH_STEPS: usize = 6;
/// Distance (logical px) a simplified stroke may be off the drawn one, to begin with.
const SIMPLIFY_START: f64 = 0.75;

fn dist(a: Pt, b: Pt) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// A line through `pts` in logical px.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Stroke {
    pub pts: Vec<Pt>,
    pub closed: bool,
    pub color: Color,
    pub width: f64,
    pub dash: LineDash,
}

/// Turns the points of a freehand stroke into at most `max` that keep its shape: jitter is
/// averaged out, then points close to the line between their neighbours are dropped.
pub(crate) fn simplify(raw: &[Pt], max: usize) -> Vec<Pt> {
    let mut pts: Vec<Pt> = Vec::with_capacity(raw.len());
    for &p in raw {
        if pts.last().is_none_or(|&q| dist(p, q) > 1e-6) {
            pts.push(p);
        }
    }
    if pts.len() < 3 {
        return pts;
    }
    let smooth: Vec<Pt> = (0..pts.len())
        .map(|i| {
            if i == 0 || i + 1 == pts.len() {
                return pts[i];
            }
            let (a, b, c) = (pts[i - 1], pts[i], pts[i + 1]);
            ((a.0 + 2.0 * b.0 + c.0) / 4.0, (a.1 + 2.0 * b.1 + c.1) / 4.0)
        })
        .collect();
    let mut eps = SIMPLIFY_START;
    loop {
        let out = douglas_peucker(&smooth, eps);
        if out.len() <= max.max(2) {
            return out;
        }
        eps *= 1.3;
    }
}

/// Ramer–Douglas–Peucker with a work list instead of recursion.
fn douglas_peucker(pts: &[Pt], eps: f64) -> Vec<Pt> {
    let last = pts.len() - 1;
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[last] = true;
    let mut work = vec![(0, last)];
    while let Some((a, b)) = work.pop() {
        let far = (a + 1..b)
            .map(|i| (i, super::geom::dist_to_segment(pts[i], pts[a], pts[b])))
            .max_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((i, d)) = far
            && d > eps
        {
            keep[i] = true;
            work.push((a, i));
            work.push((i, b));
        }
    }
    pts.iter()
        .zip(keep)
        .filter_map(|(&p, k)| k.then_some(p))
        .collect()
}

/// A smooth curve through `pts` (centripetal Catmull–Rom, which makes no loops between
/// points at uneven distances).
pub(crate) fn smooth_curve(pts: &[Pt]) -> Vec<Pt> {
    let n = pts.len();
    if n < 3 {
        return pts.to_vec();
    }
    let mirrored = |a: Pt, b: Pt| (2.0 * a.0 - b.0, 2.0 * a.1 - b.1);
    let get = |i: isize| -> Pt {
        if i < 0 {
            mirrored(pts[0], pts[1])
        } else if i as usize >= n {
            mirrored(pts[n - 1], pts[n - 2])
        } else {
            pts[i as usize]
        }
    };
    let mut out = Vec::with_capacity((n - 1) * SMOOTH_STEPS + 1);
    for i in 0..n as isize - 1 {
        let p = [get(i - 1), get(i), get(i + 1), get(i + 2)];
        let mut t = [0.0; 4];
        for k in 1..4 {
            t[k] = t[k - 1] + dist(p[k - 1], p[k]).sqrt().max(1e-3);
        }
        let mix = |a: Pt, b: Pt, ta: f64, tb: f64, x: f64| {
            let w = (x - ta) / (tb - ta);
            (a.0 + (b.0 - a.0) * w, a.1 + (b.1 - a.1) * w)
        };
        for k in 0..SMOOTH_STEPS {
            let x = t[1] + (t[2] - t[1]) * k as f64 / SMOOTH_STEPS as f64;
            let a1 = mix(p[0], p[1], t[0], t[1], x);
            let a2 = mix(p[1], p[2], t[1], t[2], x);
            let a3 = mix(p[2], p[3], t[2], t[3], x);
            let b1 = mix(a1, a2, t[0], t[2], x);
            let b2 = mix(a2, a3, t[1], t[3], x);
            out.push(mix(b1, b2, t[1], t[2], x));
        }
    }
    out.push(pts[n - 1]);
    out
}

/// Points of an ellipse (or a part of it): `centre + u cos + v sin` for angles `from..to`.
pub(crate) fn elliptic(centre: Pt, u: Pt, v: Pt, from: f64, to: f64) -> Vec<Pt> {
    let r = u.0.hypot(u.1).max(v.0.hypot(v.1));
    let full = (r.sqrt() * 8.0).clamp(24.0, 360.0);
    let steps = ((to - from).abs() / std::f64::consts::TAU * full)
        .ceil()
        .max(8.0) as usize;
    (0..=steps)
        .map(|k| {
            let (s, c) = (from + (to - from) * k as f64 / steps as f64).sin_cos();
            (centre.0 + u.0 * c + v.0 * s, centre.1 + u.1 * c + v.1 * s)
        })
        .collect()
}

/// Cuts a line into its dashes (`on` px drawn, `off` px left out), only where it is inside
/// `r`.
fn dashes(pts: &[Pt], on: f64, off: f64, r: &Rect) -> Vec<Vec<Pt>> {
    let mut out: Vec<Vec<Pt>> = Vec::new();
    let period = on + off;
    let mut at = 0.0;
    let mut cur: Vec<Pt> = Vec::new();
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = dist(a, b);
        if len < 1e-9 {
            continue;
        }
        let Some((ca, cb)) = super::geom::clip_segment(a, b, r) else {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            at += len;
            continue;
        };
        let point = |d: f64| {
            let t = d / len;
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
        };
        let (mut d, end) = (dist(a, ca), dist(a, cb));
        while d < end - 1e-9 {
            let phase = (at + d).rem_euclid(period);
            if phase < on - 1e-9 {
                let e = (d + on - phase).min(end);
                if cur.is_empty() {
                    cur.push(point(d));
                }
                cur.push(point(e));
                if e < end || on - phase <= end - d {
                    out.push(std::mem::take(&mut cur));
                }
                d = e;
            } else {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                d += (period - phase).max(1e-6);
            }
        }
        at += len;
    }
    if cur.len() > 1 {
        out.push(cur);
    }
    out
}

/// Draws `st` scaled by `s` to physical px.
pub(crate) fn draw(tris: &mut Vec<Vertex>, clip: &Rect, st: &Stroke, s: f64) {
    let mut pts: Vec<Pt> = Vec::with_capacity(st.pts.len() + 2);
    for &(x, y) in &st.pts {
        let p = (x * s, y * s);
        if !(p.0.is_finite() && p.1.is_finite()) {
            return;
        }
        if pts.last().is_none_or(|&q| dist(p, q) > 0.05) {
            pts.push(p);
        }
    }
    let w = (st.width * s).max(1.0);
    let margin = w + 2.0;
    let wide = Rect::new(
        clip.x - margin,
        clip.y - margin,
        clip.w + 2.0 * margin,
        clip.h + 2.0 * margin,
    );
    if st.closed && pts.len() > 2 {
        pts.push(pts[0]);
    }
    let (on, off) = match st.dash {
        LineDash::Solid if st.color.a < 1.0 => {
            ribbon(tris, clip, &pts, st.color, w);
            return;
        }
        LineDash::Solid => {
            if st.closed && pts.len() > 2 {
                // once more over the first segment for the last join
                pts.push(pts[1]);
            }
            let colors = vec![st.color; pts.len()];
            Mesh::new(tris, *clip).polyline(&pts, &colors, w);
            return;
        }
        LineDash::Dashed => (super::paint::DASH.0 * s, super::paint::DASH.1 * s),
        LineDash::Dotted => (w, (2.0 * w).max(2.0 * s)),
    };
    for d in dashes(&pts, on, off, &wide) {
        ribbon(tris, clip, &d, st.color, w);
    }
}

type Edge = (f64, f64, f64);

/// A band `width` px wide along `pts` with an anti-aliased edge. Neighbouring pieces share
/// their corners, so translucent colours do not add up at the joins (except in turns
/// sharper than the band can follow).
pub(crate) fn ribbon(tris: &mut Vec<Vertex>, clip: &Rect, pts: &[Pt], color: Color, width: f64) {
    if pts.len() < 2 || color.a <= 0.0 {
        return;
    }
    let hw = (width / 2.0).max(0.5);
    let h = hw + 1.0;
    let normal = |a: Pt, b: Pt| {
        let l = dist(a, b).max(1e-9);
        (-(b.1 - a.1) / l, (b.0 - a.0) / l)
    };
    let last = pts.len() - 1;
    let side = |i: usize| -> (Edge, Edge) {
        let n1 = normal(pts[i.max(1) - 1], pts[i.max(1)]);
        let n2 = normal(pts[i.min(last - 1)], pts[i.min(last - 1) + 1]);
        let (mut nx, mut ny) = (n1.0 + n2.0, n1.1 + n2.1);
        let l = nx.hypot(ny);
        if l < 0.2 {
            (nx, ny) = n1;
        } else {
            // longer in a corner so that the band keeps its width, within reason
            let k = (2.0 / l).min(1.5) / l;
            nx *= k;
            ny *= k;
        }
        let (x, y) = pts[i];
        ((x + nx * h, y + ny * h, h), (x - nx * h, y - ny * h, -h))
    };
    let mut prev = side(0);
    for i in 1..=last {
        let next = side(i);
        let quad = clip_poly(&[prev.0, next.0, next.1, prev.1], clip);
        for k in 1..quad.len().saturating_sub(1) {
            for p in [quad[0], quad[k], quad[k + 1]] {
                tris.push(Vertex {
                    x: p.0 as f32,
                    y: p.1 as f32,
                    color,
                    dist: p.2 as f32,
                    half_width: hw as f32,
                });
            }
        }
        prev = next;
    }
}

/// Clips a convex polygon to `r`, interpolating the distance from the centre line.
fn clip_poly(poly: &[Edge], r: &Rect) -> Vec<Edge> {
    let mut cur = poly.to_vec();
    for side in 0..4 {
        let inside = |p: &Edge| match side {
            0 => p.0 - r.x,
            1 => r.right() - p.0,
            2 => p.1 - r.y,
            _ => r.bottom() - p.1,
        };
        let mut next = Vec::with_capacity(cur.len() + 2);
        for (i, a) in cur.iter().enumerate() {
            let b = &cur[(i + 1) % cur.len()];
            let (da, db) = (inside(a), inside(b));
            if da >= 0.0 {
                next.push(*a);
            }
            if (da >= 0.0) != (db >= 0.0) {
                let t = da / (da - db);
                next.push((
                    a.0 + (b.0 - a.0) * t,
                    a.1 + (b.1 - a.1) * t,
                    a.2 + (b.2 - a.2) * t,
                ));
            }
        }
        cur = next;
    }
    cur
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simplify_keeps_the_shape_within_the_cap() {
        // a straight stroke with jitter becomes its two ends
        let line: Vec<Pt> = (0..200)
            .map(|i| (f64::from(i), 0.3 * f64::from(i % 2)))
            .collect();
        assert_eq!(simplify(&line, 64).len(), 2);
        // a long scribble fits the cap and stays close to what was drawn
        let wave: Vec<Pt> = (0..4000)
            .map(|i| {
                let t = f64::from(i) * 0.02;
                (t * 10.0, 40.0 * t.sin())
            })
            .collect();
        let out = simplify(&wave, 64);
        assert!((20..=64).contains(&out.len()), "{}", out.len());
        assert_eq!((out[0], out[out.len() - 1]), (wave[0], wave[3999]));
        let curve = smooth_curve(&out);
        let off = wave
            .iter()
            .map(|&p| {
                curve
                    .windows(2)
                    .map(|w| crate::drawings::geom::dist_to_segment(p, w[0], w[1]))
                    .fold(f64::INFINITY, f64::min)
            })
            .fold(0.0, f64::max);
        assert!(off < 6.0, "{off}");
        assert_eq!(simplify(&[(1.0, 1.0), (1.0, 1.0)], 64).len(), 1);
    }

    #[test]
    fn smooth_curve_passes_through_its_points() {
        let pts = [(0.0, 0.0), (10.0, 5.0), (11.0, 40.0), (60.0, 41.0)];
        let c = smooth_curve(&pts);
        for (i, p) in pts.iter().enumerate() {
            assert!(dist(c[i * SMOOTH_STEPS], *p) < 1e-9);
        }
    }

    #[test]
    fn dashes_follow_corners() {
        let r = Rect::new(-10.0, -10.0, 200.0, 200.0);
        let pts = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)];
        let d = dashes(&pts, 6.0, 4.0, &r);
        assert_eq!(d.len(), 2);
        assert_eq!(d[0], vec![(0.0, 0.0), (6.0, 0.0)]);
        assert_eq!(d[1], vec![(10.0, 0.0), (10.0, 6.0)]);
        // one dash around the corner
        let d = dashes(&[(0.0, 0.0), (3.0, 0.0), (3.0, 3.0)], 6.0, 4.0, &r);
        assert_eq!(d, vec![vec![(0.0, 0.0), (3.0, 0.0), (3.0, 3.0)]]);
        // far outside: nothing, and quickly
        assert!(dashes(&[(1e9, 1e9), (2e9, 1e9)], 1.0, 1.0, &r).is_empty());
    }

    #[test]
    fn ribbon_covers_its_area_once() {
        let clip = Rect::new(0.0, 0.0, 100.0, 100.0);
        let mut tris = Vec::new();
        let pts = [(10.0, 50.0), (50.0, 50.0), (90.0, 50.0)];
        ribbon(&mut tris, &clip, &pts, Color::hex(0), 10.0);
        let area: f64 = tris
            .chunks(3)
            .map(|t| {
                f64::from(
                    ((t[1].x - t[0].x) * (t[2].y - t[0].y) - (t[2].x - t[0].x) * (t[1].y - t[0].y))
                        .abs()
                        / 2.0,
                )
            })
            .sum();
        assert!((area - 80.0 * 12.0).abs() < 1e-3, "{area}");
        // clipped to the pane
        let mut tris = Vec::new();
        ribbon(
            &mut tris,
            &clip,
            &[(-50.0, 0.0), (500.0, 0.0)],
            Color::hex(0),
            10.0,
        );
        assert!(
            tris.iter()
                .all(|v| (0.0..=100.0).contains(&v.x) && (0.0..=100.0).contains(&v.y))
        );
    }
}
