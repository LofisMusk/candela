//! Text, callouts, price labels, notes and ranges.

use super::geom::{Builder, INFO_FONT, Label, NOTE_LINE_HEIGHT, Panel, Pt, clip_segment};
use super::kinds::DrawingKind as K;
use crate::layout::{LABEL_PADDING_X, Rect, text_width};
use crate::scene::TextAlign;
use crate::theme::Color;
use crate::ticks::format_fixed;

/// Padding of text boxes above and below the text.
const BOX_PADDING_Y: f64 = 5.0;
/// Radius of a note's pin, and how far its middle is above the point.
const PIN: (f64, f64) = (7.0, 15.0);

impl Builder<'_> {
    /// The drawing's text line by line, the first one centred on `y`.
    fn text_lines(&mut self, x: f64, y: f64, color: Color, align: TextAlign) -> (f64, f64) {
        let size = self.d.style.font_size;
        let lh = size * NOTE_LINE_HEIGHT;
        let mut w: f64 = 0.0;
        let mut n = 0;
        for line in self.d.style.text.split('\n') {
            w = w.max(text_width(line, size));
            self.g.labels.push(Label {
                text: line.to_owned(),
                x,
                y: y + f64::from(n) * lh,
                size,
                color,
                align,
            });
            n += 1;
        }
        (w, lh * f64::from(n))
    }

    pub(crate) fn text(&mut self) {
        let (x, y) = self.pts[0];
        let size = self.d.style.font_size;
        let (w, h) = self.text_lines(x, y, self.color, TextAlign::Left);
        let top = y - size * NOTE_LINE_HEIGHT / 2.0;
        self.g.body.push(Rect::new(x, top, w.max(size), h));
        self.anchor_handles();
    }

    /// Size of a box around the drawing's text.
    fn text_box_size(&self) -> (f64, f64) {
        let size = self.d.style.font_size;
        let lines = self.d.style.text.split('\n');
        let n = lines.clone().count() as f64;
        let w = lines.map(|l| text_width(l, size)).fold(size, f64::max);
        (
            w + 2.0 * LABEL_PADDING_X,
            n * size * NOTE_LINE_HEIGHT + 2.0 * BOX_PADDING_Y,
        )
    }

    /// The drawing's text in a box with its colour as the border.
    fn text_box(&mut self, rect: Rect, fill: Color) {
        self.g.panels.push(Panel {
            rect,
            fill,
            border: Some(self.color),
        });
        self.g.body.push(rect);
        let lh = self.d.style.font_size * NOTE_LINE_HEIGHT;
        let color = self.chart.theme.text_primary;
        let (x, y) = (rect.x + rect.w / 2.0, rect.y + BOX_PADDING_Y + lh / 2.0);
        self.text_lines(x, y, color, TextAlign::Center);
    }

    pub(crate) fn callout(&mut self) {
        let (tip, centre) = (self.pts[0], self.pts[1]);
        let (w, h) = self.text_box_size();
        let rect = Rect::new(centre.0 - w / 2.0, centre.1 - h / 2.0, w, h);
        if !rect.contains(tip.0, tip.1)
            && let Some((_, edge)) = clip_segment(centre, tip, &rect)
        {
            self.seg(edge, tip);
        }
        let fill = self.d.style.fill_color.unwrap_or(self.chart.theme.bg_chart);
        self.text_box(rect, fill);
        self.anchor_handles();
    }

    /// The point's price in a bubble above it, with the text (if any) under the price.
    pub(crate) fn price_label(&mut self) {
        let (x, y) = self.pts[0];
        let size = self.d.style.font_size;
        let mut lines = vec![self.chart.format_price(self.d.points[0].price)];
        if !self.d.style.text.is_empty() {
            lines.extend(self.d.style.text.split('\n').map(str::to_owned));
        }
        let lh = size * NOTE_LINE_HEIGHT;
        let w = lines
            .iter()
            .map(|l| text_width(l, size))
            .fold(0.0, f64::max)
            + 2.0 * LABEL_PADDING_X;
        let h = lh * lines.len() as f64 + 2.0 * BOX_PADDING_Y;
        let rect = Rect::new(x - w / 2.0, y - 8.0 - h, w, h);
        let bottom = rect.bottom() - 0.5;
        let tail = vec![(x - 6.0, bottom), (x + 6.0, bottom), (x, y)];
        self.g.shapes.push(tail.clone());
        self.g.polys.push((tail, self.color));
        self.g.panels.push(Panel {
            rect,
            fill: self.color,
            border: None,
        });
        self.g.body.push(rect);
        let color = self.chart.theme.text_on(self.color);
        for (i, text) in lines.into_iter().enumerate() {
            self.g.labels.push(Label {
                text,
                x,
                y: rect.y + BOX_PADDING_Y + lh * (i as f64 + 0.5),
                size,
                color,
                align: TextAlign::Center,
            });
        }
        self.anchor_handles();
    }

    /// A pin; its text shows while it is selected, being placed or under the mouse.
    pub(crate) fn note(&mut self) {
        let (x, y) = self.pts[0];
        let (r, up) = PIN;
        let c: Pt = (x, y - up);
        let tau = std::f64::consts::TAU;
        let ring = |r: f64| super::stroke::elliptic(c, (r, 0.0), (0.0, r), 0.0, tau);
        let pin = Rect::new(x - r, c.1 - r, 2.0 * r, up + r);
        self.g.body.push(pin);
        self.g.polys.push((
            vec![(x - r * 0.8, c.1 + 3.0), (x + r * 0.8, c.1 + 3.0), (x, y)],
            self.color,
        ));
        self.g.polys.push((ring(r), self.color));
        self.g.polys.push((ring(2.5), self.chart.theme.bg_chart));
        self.anchor_handles();
        let near = |p: Pt| {
            Rect::new(pin.x - 4.0, pin.y - 4.0, pin.w + 8.0, pin.h + 8.0).contains(p.0, p.1)
        };
        let open = self.d.id.is_empty()
            || self.chart.selected_drawing() == Some(self.d.id.as_str())
            || self.chart.pointer.is_some_and(near);
        if open && !self.d.style.text.is_empty() {
            let (w, h) = self.text_box_size();
            let rect = Rect::new(x - w / 2.0, pin.y - 6.0 - h, w, h);
            self.text_box(rect, self.chart.theme.bg_chart);
        }
    }

    /// Date, price, and date and price range.
    pub(crate) fn range(&mut self) {
        let (a, b) = (self.pts[0], self.pts[1]);
        let kind = self.d.kind;
        let (price, date) = (kind != K::DateRange, kind != K::PriceRange);
        self.fill(vec![a, (b.0, a.1), b, (a.0, b.1)], true);
        let m = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        let mut lines = Vec::new();
        let (p, q) = (self.d.points[0], self.d.points[1]);
        if price {
            self.seg((a.0, a.1), (b.0, a.1));
            self.seg((a.0, b.1), (b.0, b.1));
            self.seg((m.0, a.1), (m.0, b.1));
            self.arrow_head((m.0, a.1), (m.0, b.1));
            let ticks = ((q.price - p.price) / self.chart.tick_size()).round();
            lines.push(format!(
                "{}, {} ticks",
                self.chart.format_change(p.price, q.price),
                format_fixed(ticks, 0)
            ));
        }
        if date {
            self.seg((a.0, a.1), (a.0, b.1));
            self.seg((b.0, a.1), (b.0, b.1));
            self.seg((a.0, m.1), (b.0, m.1));
            self.arrow_head((a.0, m.1), (b.0, m.1));
            lines.push(self.chart.format_span(p.time, q.time));
        }
        self.anchor_handles();
        if self.d.style.hide_labels {
            return;
        }
        let h = lines.len() as f64 * INFO_FONT * 1.4 + 4.0;
        // past the end: below a fall, above a rise
        let y = if b.1 >= a.1 { b.1 + 6.0 } else { b.1 - 6.0 - h };
        let y = y.clamp(self.r.y, (self.r.bottom() - h).max(self.r.y));
        let bg = self.chart.theme.bg_chart;
        self.info_box(lines, m.0, y, bg, Some(self.color));
    }
}
