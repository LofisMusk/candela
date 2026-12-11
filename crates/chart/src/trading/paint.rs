//! Turns trading line and marker layouts into scene primitives.

use super::geom::{LABEL_FONT_SIZE, MARKER_FONT_SIZE, MARKER_LINE_HEIGHT};
use crate::chart::Chart;
use crate::layout::Rect;
use crate::plots::Mesh;
use crate::scene::{Layer, Painter, TextAlign};

/// Dash and gap of pending order lines (logical px).
const ORDER_DASH: f64 = 4.0;
/// Dash and gap of the marker connecting lines (logical px).
const CONNECTOR_DASH: f64 = 3.0;
/// Opacity of the marker connecting lines.
const CONNECTOR_ALPHA: f32 = 0.7;
/// Half the size of the "×" of a cancel button (logical px).
const CROSS_HALF: f64 = 3.5;

impl Chart {
    /// Lines and label blocks (the trading layer, above drawings, below the axes).
    pub(crate) fn draw_trading_lines(&self, p: &Painter, layer: &mut Layer) {
        let pane = self.layout.pane;
        let clip = p.clip(&pane);
        let theme = &self.theme;
        let geoms = self.trading_line_layout();
        // All lines first, so no line crosses another line's label.
        for g in &geoms {
            let dash = if g.dashed { ORDER_DASH } else { 0.0 };
            p.hline(layer, &clip, g.y, pane.x, pane.right(), g.color, dash);
        }
        for g in &geoms {
            // Border, background, then the filled segments and separators.
            p.rect(layer, &clip, g.label, g.color);
            let inner = Rect::new(
                g.label.x + 1.0,
                g.label.y + 1.0,
                g.label.w - 2.0,
                g.label.h - 2.0,
            );
            p.rect(layer, &clip, inner, theme.bg_chart);
            for (k, s) in g.segments.iter().enumerate() {
                if s.filled {
                    p.rect(layer, &clip, s.rect, g.color);
                } else if k > 0 {
                    let sep = Rect::new(s.rect.x, s.rect.y, 1.0, s.rect.h);
                    p.rect(layer, &clip, sep, g.color);
                }
                if pane.contains(s.rect.x + s.rect.w / 2.0, g.y) {
                    p.text(
                        layer,
                        s.text.clone(),
                        s.rect.x + s.rect.w / 2.0,
                        g.y,
                        LABEL_FONT_SIZE,
                        s.text_color,
                        TextAlign::Center,
                    );
                }
            }
            if let Some(c) = g.cancel {
                p.rect(layer, &clip, Rect::new(c.x, c.y, 1.0, c.h), g.color);
                let mut mesh = Mesh::new(&mut layer.tris, clip);
                let (cx, cy) = (c.x + c.w / 2.0, c.y + c.h / 2.0);
                let s = p.s;
                let w = p.line_width() * 1.5;
                let d = CROSS_HALF;
                for (ax, ay, bx, by) in [(-d, -d, d, d), (-d, d, d, -d)] {
                    mesh.polyline(
                        &[
                            ((cx + ax) * s, (cy + ay) * s),
                            ((cx + bx) * s, (cy + by) * s),
                        ],
                        &[theme.text_primary],
                        w,
                    );
                }
            }
        }
    }

    /// Price labels of the trading lines on the price axis (above the last price label).
    pub(crate) fn draw_trading_axis_labels(&self, p: &Painter, layer: &mut Layer, clip: &Rect) {
        for g in self.trading_line_layout() {
            self.axis_label(
                p,
                layer,
                clip,
                0,
                g.y,
                g.axis_label,
                g.color,
                self.theme.label_text,
            );
        }
    }

    /// Trade markers and their connecting lines (end of the indicator layer).
    pub(crate) fn draw_trade_markers(&self, p: &Painter, layer: &mut Layer) {
        let pane = self.layout.pane;
        let clip = p.clip(&pane);
        let s = p.s;
        let markers = self.trade_marker_layout();
        let connectors = self.marker_connectors();
        {
            let mut mesh = Mesh::new(&mut layer.tris, clip);
            for ((x0, y0), (x1, y1), profit) in connectors {
                let color = if profit {
                    self.theme.up
                } else {
                    self.theme.down
                }
                .with_alpha(CONNECTOR_ALPHA);
                let len = (x1 - x0).hypot(y1 - y0);
                if !(len.is_finite() && len > 0.0) {
                    continue;
                }
                let (ux, uy) = ((x1 - x0) / len, (y1 - y0) / len);
                let mut t = 0.0;
                while t < len {
                    let e = (t + CONNECTOR_DASH).min(len);
                    mesh.polyline(
                        &[
                            ((x0 + ux * t) * s, (y0 + uy * t) * s),
                            ((x0 + ux * e) * s, (y0 + uy * e) * s),
                        ],
                        &[color],
                        p.line_width(),
                    );
                    t += 2.0 * CONNECTOR_DASH;
                }
            }
            for m in &markers {
                let h = m.size * 0.8;
                let dir = if m.up { 1.0 } else { -1.0 };
                let base = m.tip_y + dir * h;
                mesh.polygon(
                    m.color,
                    &[
                        (m.x * s, m.tip_y * s),
                        ((m.x + m.size / 2.0) * s, base * s),
                        ((m.x - m.size / 2.0) * s, base * s),
                    ],
                );
            }
        }
        for m in markers {
            let Some((label, qty)) = m.text else {
                continue;
            };
            for (k, t) in [label, qty].into_iter().enumerate() {
                let y = m.text_y + k as f64 * MARKER_LINE_HEIGHT;
                if !t.is_empty() && pane.contains(m.x, y) {
                    p.text(
                        layer,
                        t,
                        m.x,
                        y,
                        MARKER_FONT_SIZE,
                        m.color,
                        TextAlign::Center,
                    );
                }
            }
        }
    }
}
