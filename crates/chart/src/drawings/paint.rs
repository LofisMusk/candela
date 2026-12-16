//! Turns drawing geometry into scene triangles and text (the drawings layer, between the
//! indicators and the axis labels).

use super::Measurement;
use super::Op;
use super::geom::{Geom, Label, Seg, clip_segment};
use super::model::{Drawing, LineDash, ToolKind};
use crate::chart::Chart;
use crate::layout::{AXIS_FONT_SIZE, LABEL_PADDING_X, Rect, text_width};
use crate::plots::Mesh;
use crate::scene::{Layer, Painter, TextAlign};
use crate::theme::Color;
use crate::ticks::format_fixed;

/// Radius of a selection handle (logical px).
pub const HANDLE_RADIUS: f64 = 4.5;
/// Dash and gap of dashed drawing lines (logical px).
const DASH: (f64, f64) = (6.0, 4.0);
/// Opacity of the measure area.
const MEASURE_ALPHA: f32 = 0.15;

impl Chart {
    /// Draws all visible drawings, the creation preview, selection handles and the
    /// measurement into `layer`.
    pub(crate) fn draw_drawings(&self, p: &Painter, layer: &mut Layer) {
        let st = &self.drawings;
        let s = p.s;
        let pane = self.layout.pane;
        let clip = p.clip(&pane);
        let mut labels: Vec<Label> = Vec::new();
        {
            let mut mesh = Mesh::new(&mut layer.tris, clip);
            if !st.hidden {
                for d in st.list.iter().filter(|d| d.visible) {
                    let Some(g) = self.drawing_geom(d) else {
                        continue;
                    };
                    emit(&mut mesh, &clip, &g, s, &mut labels);
                    if st.selected.as_deref() == Some(d.id.as_str()) {
                        self.handles(&mut mesh, &g, self.drawing_color(d), s);
                    }
                }
            }
            if let Some(d) = self.preview_drawing()
                && let Some(g) = self.drawing_geom(&d)
            {
                emit(&mut mesh, &clip, &g, s, &mut labels);
                self.handles(&mut mesh, &g, self.drawing_color(&d), s);
            }
            if let Some(m) = self.measurement()
                && let Some(g) = self.measure_geom(&m)
            {
                emit(&mut mesh, &clip, &g, s, &mut labels);
            }
        }
        for l in labels {
            if pane.contains(l.x, l.y) {
                p.text(layer, l.text, l.x, l.y, l.size, l.color, l.align);
            }
        }
    }

    /// The drawing being created, completed with the pointer position.
    pub(crate) fn preview_drawing(&self) -> Option<Drawing> {
        let Op::Create {
            tool: ToolKind::Draw(kind),
            points,
            cursor,
            ..
        } = &self.drawings.op
        else {
            return None;
        };
        let mut pts = points.clone();
        let n = kind.point_count();
        if pts.len() < n
            && let Some(c) = cursor
        {
            pts.push(*c);
        }
        let last = *pts.last()?;
        pts.resize(n, last);
        Some(Drawing::new("", *kind, pts))
    }

    fn handles(&self, mesh: &mut Mesh, g: &Geom, color: Color, s: f64) {
        for &(x, y) in &g.handles {
            mesh.circle(color, x * s, y * s, HANDLE_RADIUS * s);
            mesh.circle(self.theme.bg_chart, x * s, y * s, (HANDLE_RADIUS - 1.5) * s);
        }
    }

    /// Area, cross lines and a label with the deltas.
    pub(crate) fn measure_geom(&self, m: &Measurement) -> Option<Geom> {
        let (xa, ya) = (self.d_x(m.from.time)?, self.d_y(m.from.price));
        let (xb, yb) = (self.d_x(m.to.time)?, self.d_y(m.to.price));
        let color = if m.price_change >= 0.0 {
            self.theme.up
        } else {
            self.theme.down
        };
        let area = Rect::new(xa.min(xb), ya.min(yb), (xb - xa).abs(), (yb - ya).abs());
        let (xm, ym) = ((xa + xb) / 2.0, (ya + yb) / 2.0);
        let line = |a, b| Seg {
            a,
            b,
            color,
            width: 1.0,
            dash: LineDash::Solid,
        };
        let sign = if m.price_change > 0.0 { "+" } else { "" };
        let pct = if m.percent.is_finite() {
            format!(" ({sign}{}%)", format_fixed(m.percent, 2))
        } else {
            String::new()
        };
        let texts = [
            format!("{sign}{}{pct}", self.format_price(m.price_change)),
            format!("{} bars, {}", m.bars, format_duration(m.duration_ms)),
        ];
        let size = AXIS_FONT_SIZE;
        let lh = size * 1.4;
        let w = texts
            .iter()
            .map(|t| text_width(t, size))
            .fold(0.0, f64::max)
            + 2.0 * LABEL_PADDING_X;
        let h = lh * texts.len() as f64 + 4.0;
        let gap = 6.0;
        // The label sits past the end point: below a fall, above a rise.
        let top = if yb >= ya {
            area.bottom() + gap
        } else {
            area.y - gap - h
        };
        let pane = self.drawing_rect();
        let top = top.clamp(pane.y, (pane.bottom() - h).max(pane.y));
        let left = (xm - w / 2.0).clamp(pane.x, (pane.right() - w).max(pane.x));
        let mut g = Geom {
            fills: vec![
                (area, color.with_alpha(MEASURE_ALPHA)),
                (Rect::new(left, top, w, h), color),
            ],
            segs: vec![line((xm, ya), (xm, yb)), line((xa, ym), (xb, ym))],
            ..Geom::default()
        };
        for (i, t) in texts.into_iter().enumerate() {
            g.labels.push(Label {
                text: t,
                x: left + w / 2.0,
                y: top + 2.0 + lh * (i as f64 + 0.5),
                size,
                color: self.theme.label_text,
                align: TextAlign::Center,
            });
        }
        Some(g)
    }
}

/// Emits fills and lines into `mesh` and collects the labels.
fn emit(mesh: &mut Mesh, clip: &Rect, g: &Geom, s: f64, labels: &mut Vec<Label>) {
    for (r, c) in &g.fills {
        mesh.rect(*c, r.x * s, r.y * s, r.right() * s, r.bottom() * s);
    }
    for seg in &g.segs {
        line(mesh, clip, seg, s);
    }
    labels.extend(g.labels.iter().cloned());
}

/// One drawing line in physical px: clipped first (so dashes never iterate off-screen),
/// horizontal and vertical lines snapped to the pixel grid.
pub(crate) fn line(mesh: &mut Mesh, clip: &Rect, seg: &Seg, s: f64) {
    let w = (seg.width * s).round().max(1.0);
    let margin = w + 2.0;
    let wide = Rect::new(
        clip.x - margin,
        clip.y - margin,
        clip.w + 2.0 * margin,
        clip.h + 2.0 * margin,
    );
    let (mut a, mut b) = ((seg.a.0 * s, seg.a.1 * s), (seg.b.0 * s, seg.b.1 * s));
    let odd = (w as i64) % 2 == 1;
    let snap = |v: f64| {
        if odd {
            (v - 0.5).round() + 0.5
        } else {
            v.round()
        }
    };
    if (a.1 - b.1).abs() < 1e-9 {
        a.1 = snap(a.1);
        b.1 = a.1;
    }
    if (a.0 - b.0).abs() < 1e-9 {
        a.0 = snap(a.0);
        b.0 = a.0;
    }
    let Some((a, b)) = clip_segment(a, b, &wide) else {
        return;
    };
    let (on, off) = match seg.dash {
        LineDash::Solid => {
            mesh.polyline(&[a, b], &[seg.color], w);
            return;
        }
        LineDash::Dashed => (DASH.0 * s, DASH.1 * s),
        LineDash::Dotted => (w, (2.0 * w).max(2.0 * s)),
    };
    let len = (b.0 - a.0).hypot(b.1 - a.1);
    if len < 1e-9 {
        return;
    }
    let (ux, uy) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
    let mut t = 0.0;
    while t < len {
        let e = (t + on).min(len);
        mesh.polyline(
            &[(a.0 + ux * t, a.1 + uy * t), (a.0 + ux * e, a.1 + uy * e)],
            &[seg.color],
            w,
        );
        t += on + off;
    }
}

/// `45m`, `3h 20m`, `2d 4h`, `0m`; negative durations get a minus sign.
pub(crate) fn format_duration(ms: i64) -> String {
    let sign = if ms < 0 { "-" } else { "" };
    let mut rest = ms.unsigned_abs() / 60_000;
    let units = [(1440, "d"), (60, "h"), (1, "m")];
    let mut parts = Vec::new();
    for (size, name) in units {
        let n = rest / size;
        rest %= size;
        if n > 0 && parts.len() < 2 {
            parts.push(format!("{n}{name}"));
        } else if !parts.is_empty() {
            break;
        }
    }
    if parts.is_empty() {
        return "0m".to_owned();
    }
    format!("{sign}{}", parts.join(" "))
}

#[cfg(test)]
mod tests {
    use super::format_duration;

    #[test]
    fn durations() {
        assert_eq!(format_duration(0), "0m");
        assert_eq!(format_duration(45 * 60_000), "45m");
        assert_eq!(format_duration(200 * 60_000), "3h 20m");
        assert_eq!(format_duration((2 * 1440 + 4 * 60 + 5) * 60_000), "2d 4h");
        assert_eq!(format_duration(-90 * 60_000), "-1h 30m");
        assert_eq!(format_duration(1440 * 60_000 + 5 * 60_000), "1d");
    }
}
