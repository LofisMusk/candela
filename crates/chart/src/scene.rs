//! Renderer-independent display list.
//!
//! [`Chart::scene`] turns the model into flat primitives in **physical pixels**: axis-aligned
//! rectangles snapped to the pixel grid (candle bodies, wicks, volume columns, grid and
//! crosshair lines, label backgrounds), triangles with an optional anti-aliased edge
//! (indicator lines, fills and shapes) and text runs. The wgpu renderer draws each layer's
//! rectangles as instanced quads, then its triangles, then its text, so tests can check
//! what will be drawn without a GPU. Everything is clipped to its pane on the CPU.

use crate::chart::Chart;
use crate::layout::{AXIS_FONT_SIZE, LABEL_PADDING_X, Rect, STATUS_FONT_SIZE, text_width};
use crate::legend::{STATUS_INSET, VOLUME_TITLE, legend_width};
use crate::theme::Color;
use crate::ticks::format_crosshair_time;

/// Opacity of volume columns.
pub const VOLUME_ALPHA: f32 = 0.5;
/// Height of price/time labels on the axes (logical px).
pub const AXIS_LABEL_HEIGHT: f64 = 20.0;
/// Dash and gap length of the crosshair (logical px).
pub const CROSSHAIR_DASH: f64 = 4.0;
/// Dash and gap length of the last price line (logical px).
pub const LAST_PRICE_DASH: f64 = 2.0;

/// A filled rectangle in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RectPrim {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
    /// Fill colour.
    pub color: Color,
}

/// A triangle vertex in physical pixels.
///
/// Lines are drawn as quads around their centre line: `dist` is the signed distance from
/// the centre line (interpolated across the triangle) and `half_width` the line's half
/// width, so the fragment shader fades the outermost pixel for anti-aliasing. Fills use
/// `half_width = 0` (no fading).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    /// X.
    pub x: f32,
    /// Y.
    pub y: f32,
    /// Colour.
    pub color: Color,
    /// Distance from the centre line.
    pub dist: f32,
    /// Half line width; `0` disables edge anti-aliasing.
    pub half_width: f32,
}

/// Horizontal alignment of a text run relative to its anchor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextAlign {
    /// Anchor is the left edge.
    Left,
    /// Anchor is the centre.
    Center,
    /// Anchor is the right edge.
    Right,
}

/// A single-line text run in physical pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct TextPrim {
    /// The text.
    pub text: String,
    /// Horizontal anchor (see `align`).
    pub x: f32,
    /// Vertical centre of the line.
    pub y: f32,
    /// Font size.
    pub size: f32,
    /// Colour.
    pub color: Color,
    /// Alignment relative to `x`.
    pub align: TextAlign,
    /// Glyphs outside `[x0, y0, x1, y1]` are cut off; `None` = the whole target.
    pub clip: Option<[f32; 4]>,
}

/// One drawing layer: its rectangles are drawn first, then its triangles, then its text.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layer {
    /// Rectangles in draw order.
    pub rects: Vec<RectPrim>,
    /// Triangles (three vertices each) in draw order.
    pub tris: Vec<Vertex>,
    /// Text runs.
    pub texts: Vec<TextPrim>,
}

/// Index of the base layer (grid, background colours, volume, candles).
pub const LAYER_BASE: usize = 0;
/// Index of the indicator layer (plots, fills, shapes).
pub const LAYER_INDICATORS: usize = 1;
/// Index of the drawings layer (user drawings, handles, measure tool).
pub const LAYER_DRAWINGS: usize = 2;
/// Index of the trading layer (order and position lines with their label blocks).
pub const LAYER_TRADING: usize = 3;
/// Index of the label layer (axes, separators, tick labels, status lines).
pub const LAYER_LABELS: usize = 4;
/// Index of the last price layer (also indicator and trading line labels on the axes).
pub const LAYER_LAST_PRICE: usize = 5;
/// Index of the crosshair layer.
pub const LAYER_CROSSHAIR: usize = 6;

/// Everything needed to draw one frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    /// Target width in physical pixels.
    pub width: u32,
    /// Target height in physical pixels.
    pub height: u32,
    /// Clear colour.
    pub background: Color,
    /// Layers, bottom to top (see the `LAYER_*` constants).
    pub layers: Vec<Layer>,
}

/// Physical-pixel helper: converts logical coordinates and clips.
pub(crate) struct Painter {
    pub(crate) s: f64,
}

impl Painter {
    pub(crate) fn px(&self, v: f64) -> f64 {
        (v * self.s).round()
    }

    pub(crate) fn line_width(&self) -> f64 {
        self.s.floor().max(1.0)
    }

    /// Pushes the physical rectangle `x0..x1` x `y0..y1`, clipped to `clip` (physical).
    pub(crate) fn push(
        layer: &mut Layer,
        clip: &Rect,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        color: Color,
    ) {
        let (x0, x1) = (x0.min(x1).max(clip.x), x0.max(x1).min(clip.right()));
        let (y0, y1) = (y0.min(y1).max(clip.y), y0.max(y1).min(clip.bottom()));
        if x1 > x0 && y1 > y0 {
            layer.rects.push(RectPrim {
                x: x0 as f32,
                y: y0 as f32,
                w: (x1 - x0) as f32,
                h: (y1 - y0) as f32,
                color,
            });
        }
    }

    pub(crate) fn clip(&self, r: &Rect) -> Rect {
        let x = self.px(r.x);
        let y = self.px(r.y);
        Rect::new(x, y, self.px(r.right()) - x, self.px(r.bottom()) - y)
    }

    /// Logical rectangle, snapped.
    pub(crate) fn rect(&self, layer: &mut Layer, clip: &Rect, r: Rect, color: Color) {
        let (x0, y0) = (self.px(r.x), self.px(r.y));
        let (x1, y1) = (self.px(r.right()), self.px(r.bottom()));
        Self::push(layer, clip, x0, y0, x1, y1, color);
    }

    /// Horizontal line at logical y from x0 to x1, optionally dashed (`dash` logical px).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn hline(
        &self,
        layer: &mut Layer,
        clip: &Rect,
        y: f64,
        x0: f64,
        x1: f64,
        c: Color,
        dash: f64,
    ) {
        let t = self.line_width();
        let yp = (y * self.s - t / 2.0).round();
        self.dashes(self.px(x0), self.px(x1), dash, |a, b| {
            Self::push(layer, clip, a, yp, b, yp + t, c);
        });
    }

    /// Vertical line at logical x from y0 to y1, optionally dashed.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn vline(
        &self,
        layer: &mut Layer,
        clip: &Rect,
        x: f64,
        y0: f64,
        y1: f64,
        c: Color,
        dash: f64,
    ) {
        let t = self.line_width();
        let xp = (x * self.s - t / 2.0).round();
        self.dashes(self.px(y0), self.px(y1), dash, |a, b| {
            Self::push(layer, clip, xp, a, xp + t, b, c);
        });
    }

    /// Calls `f` for each dash of `from..to` (physical), `dash` logical px long.
    pub(crate) fn dashes(&self, from: f64, to: f64, dash: f64, mut f: impl FnMut(f64, f64)) {
        if dash <= 0.0 {
            f(from, to);
            return;
        }
        let d = (dash * self.s).round().max(1.0);
        let mut a = from;
        while a < to {
            f(a, (a + d).min(to));
            a += 2.0 * d;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn text(
        &self,
        layer: &mut Layer,
        text: String,
        x: f64,
        y: f64,
        size: f64,
        c: Color,
        align: TextAlign,
    ) {
        layer.texts.push(TextPrim {
            text,
            x: (x * self.s) as f32,
            y: (y * self.s) as f32,
            size: (size * self.s) as f32,
            color: c,
            align,
            clip: None,
        });
    }
}

impl Chart {
    /// Builds the display list for the current state.
    pub fn scene(&self) -> Scene {
        let p = Painter {
            s: self.scale_factor,
        };
        let theme = &self.theme;
        let l = &self.layout;
        let full = p.clip(&l.size);
        let pane = p.clip(&l.pane);
        let mut base = Layer::default();
        let mut indicators = Layer::default();
        let mut drawings = Layer::default();
        let mut trading = Layer::default();
        let mut labels = Layer::default();
        let mut last = Layer::default();
        let mut cross = Layer::default();

        // Grid, per pane.
        let pane_ticks: Vec<_> = (0..l.panes.len())
            .map(|i| self.pane_price_ticks(i))
            .collect();
        let time_ticks = self.time_ticks();
        for (pl, ticks) in l.panes.iter().zip(&pane_ticks) {
            let clip = p.clip(&pl.rect);
            if !theme.grid_visible {
                break;
            }
            for t in ticks {
                let y = pl.rect.y + t.y;
                p.hline(&mut base, &clip, y, 0.0, pl.rect.w, theme.grid, 0.0);
            }
            for t in &time_ticks {
                let (y0, y1) = (pl.rect.y, pl.rect.bottom());
                p.vline(&mut base, &clip, t.x, y0, y1, theme.grid, 0.0);
            }
        }

        // Indicator background colours sit below the series.
        self.draw_bgcolors(&p, &mut base);

        // Volume, then the main series.
        self.draw_volume(&p, &mut base);
        self.draw_series(&p, &mut base);

        // Compared symbols, then indicator plots, fills and shapes.
        self.draw_compared(&p, &mut indicators);
        self.draw_indicators(&p, &mut indicators);
        // Pine drawing objects (lines, labels, boxes, tables, ...) above the plots.
        self.draw_pine_objects(&p, &mut indicators);
        // Strategy trade markers on top of the indicators.
        self.draw_trade_markers(&p, &mut indicators);

        // User drawings, the creation preview and the measure tool.
        self.draw_drawings(&p, &mut drawings);

        // Order and position lines.
        self.draw_trading_lines(&p, &mut trading);

        // Axis and pane separators.
        p.vline(
            &mut labels,
            &full,
            l.price_axis.x,
            0.0,
            l.size.h,
            theme.border,
            0.0,
        );
        p.hline(
            &mut labels,
            &full,
            l.time_axis.y,
            0.0,
            l.pane.w,
            theme.border,
            0.0,
        );
        for pl in l.panes.iter().skip(1) {
            p.hline(
                &mut labels,
                &full,
                pl.rect.y,
                0.0,
                l.size.w,
                theme.border,
                0.0,
            );
        }

        // Axis labels. Tick labels hidden behind the last price / indicator / crosshair
        // labels are skipped.
        let axis_labels: Vec<_> = self
            .indicator_axis_labels()
            .into_iter()
            .map(|a| (a, theme.label_text))
            .chain(self.compared_axis_labels().into_iter().map(|a| {
                let text = theme.text_on(a.color);
                (a, text)
            }))
            .collect();
        let trading_ys: Vec<f64> = self.trading_line_layout().iter().map(|g| g.y).collect();
        let last_price = self.last_price();
        let half = AXIS_FONT_SIZE / 2.0 + 1.0;
        for (i, (pl, ticks)) in l.panes.iter().zip(&pane_ticks).enumerate() {
            let lo = pl.rect.y + AXIS_LABEL_HEIGHT / 2.0;
            let hi = (pl.rect.bottom() - AXIS_LABEL_HEIGHT / 2.0).max(lo);
            let covered: Vec<f64> = last_price
                .iter()
                .filter(|_| i == 0)
                .map(|lp| lp.y)
                .chain(
                    axis_labels
                        .iter()
                        .filter(|(a, _)| a.pane == i)
                        .map(|(a, _)| a.y),
                )
                .chain(trading_ys.iter().copied().filter(|_| i == 0))
                .chain(self.crosshair.as_ref().filter(|c| c.pane == i).map(|c| c.y))
                .map(|y| y.clamp(lo, hi))
                .collect();
            for t in ticks {
                let y = pl.rect.y + t.y;
                let hidden = covered
                    .iter()
                    .any(|&c| (c - y).abs() < (AXIS_LABEL_HEIGHT + AXIS_FONT_SIZE) / 2.0);
                if !hidden && y >= pl.rect.y + half && y <= pl.rect.bottom() - half {
                    p.text(
                        &mut labels,
                        t.label.clone(),
                        pl.axis.x + LABEL_PADDING_X,
                        y,
                        AXIS_FONT_SIZE,
                        theme.scale_text,
                        TextAlign::Left,
                    );
                }
            }
        }
        let time_y = l.time_axis.y + l.time_axis.h / 2.0;
        for t in &time_ticks {
            let hw = text_width(&t.label, AXIS_FONT_SIZE) / 2.0;
            let hidden = self.crosshair.as_ref().is_some_and(|c| {
                let cw = text_width(&c.time_label, AXIS_FONT_SIZE) / 2.0 + LABEL_PADDING_X;
                (c.x - t.x).abs() < cw + hw + LABEL_PADDING_X
            });
            if !hidden && t.x - hw >= 0.0 && t.x + hw <= l.pane.w {
                p.text(
                    &mut labels,
                    t.label.clone(),
                    t.x,
                    time_y,
                    AXIS_FONT_SIZE,
                    theme.scale_text,
                    TextAlign::Center,
                );
            }
        }

        self.status_line(&p, &mut labels);
        self.indicator_status_lines(&p, &mut labels);

        // Indicator values on the axes, then the last price on top.
        for (a, text) in axis_labels {
            self.axis_label(&p, &mut last, &full, a.pane, a.y, a.label, a.color, text);
        }
        if let Some(lp) = last_price {
            let color = if lp.up {
                theme.series_up
            } else {
                theme.series_down
            };
            if (0.0..=l.pane.h).contains(&lp.y) {
                p.hline(
                    &mut last,
                    &pane,
                    lp.y,
                    0.0,
                    l.pane.w,
                    color,
                    LAST_PRICE_DASH,
                );
            }
            self.axis_label(
                &p,
                &mut last,
                &full,
                0,
                lp.y,
                lp.label,
                color,
                theme.text_on(color),
            );
        }
        // Order and position prices above the last price.
        self.draw_trading_axis_labels(&p, &mut last, &full);

        // Crosshair: the vertical line spans every pane, the horizontal one only the
        // hovered pane.
        if let Some(ch) = &self.crosshair {
            let bottom = l.time_axis.y;
            for pl in &l.panes {
                let clip = p.clip(&pl.rect);
                p.vline(
                    &mut cross,
                    &clip,
                    ch.x,
                    0.0,
                    bottom,
                    theme.crosshair,
                    CROSSHAIR_DASH,
                );
            }
            if let Some(pl) = l.panes.get(ch.pane) {
                let clip = p.clip(&pl.rect);
                p.hline(
                    &mut cross,
                    &clip,
                    ch.y,
                    0.0,
                    pl.rect.w,
                    theme.crosshair,
                    CROSSHAIR_DASH,
                );
            }
            let (bg, fg) = (theme.text_primary, theme.bg_chart);
            self.axis_label(
                &p,
                &mut cross,
                &full,
                ch.pane,
                ch.y,
                ch.price_label.clone(),
                bg,
                fg,
            );
            self.draw_time_label(&p, &mut cross, &full, ch.x, &ch.time_label);
        } else if let Some((index, x)) = self.linked_bar() {
            for pl in &l.panes {
                let clip = p.clip(&pl.rect);
                let (y, color) = (l.time_axis.y, theme.crosshair);
                p.vline(&mut cross, &clip, x, 0.0, y, color, CROSSHAIR_DASH);
            }
            let label = self
                .time_at(index)
                .map(|t| format_crosshair_time(t, self.is_intraday()));
            self.draw_time_label(&p, &mut cross, &full, x, &label.unwrap_or_default());
        }

        self.draw_replay_pick(&p, &mut cross);

        // Tooltip of a hovered or tapped Pine label / table cell.
        self.draw_pine_tooltip(&p, &mut cross);

        Scene {
            width: full.w.max(0.0) as u32,
            height: full.h.max(0.0) as u32,
            background: theme.bg_chart,
            layers: vec![base, indicators, drawings, trading, labels, last, cross],
        }
    }

    /// The crosshair's label on the time axis, centred at `x`.
    fn draw_time_label(&self, p: &Painter, layer: &mut Layer, full: &Rect, x: f64, label: &str) {
        if label.is_empty() {
            return;
        }
        let l = &self.layout;
        let w = text_width(label, AXIS_FONT_SIZE) + 2.0 * LABEL_PADDING_X;
        let x = (x - w / 2.0).clamp(0.0, (l.pane.w - w).max(0.0));
        let r = Rect::new(x, l.time_axis.y + 1.0, w, l.time_axis.h - 2.0);
        p.rect(layer, full, r, self.theme.text_primary);
        p.text(
            layer,
            label.to_owned(),
            x + w / 2.0,
            l.time_axis.y + l.time_axis.h / 2.0,
            AXIS_FONT_SIZE,
            self.theme.bg_chart,
            TextAlign::Center,
        );
    }

    /// Candle body width in physical px (odd/even matched to the wick so it centres).
    pub(crate) fn body_width(&self, p: &Painter) -> f64 {
        let sp = self.time.bar_spacing() * p.s;
        let wick = p.line_width();
        let mut body = (sp * 0.8).floor().max(1.0);
        if body > wick && (body - wick) % 2.0 == 1.0 {
            body -= 1.0;
        }
        body
    }

    /// A label on pane `pane`'s price axis centred at `y` (clamped into the pane).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn axis_label(
        &self,
        p: &Painter,
        layer: &mut Layer,
        clip: &Rect,
        pane: usize,
        y: f64,
        text: String,
        bg: Color,
        fg: Color,
    ) {
        let Some(pl) = self.layout.panes.get(pane) else {
            return;
        };
        let h = AXIS_LABEL_HEIGHT;
        let lo = pl.rect.y + h / 2.0;
        let cy = y.clamp(lo, (pl.rect.bottom() - h / 2.0).max(lo));
        let r = Rect::new(pl.axis.x + 1.0, cy - h / 2.0, pl.axis.w - 1.0, h);
        p.rect(layer, clip, r, bg);
        p.text(
            layer,
            text,
            pl.axis.x + LABEL_PADDING_X,
            cy,
            AXIS_FONT_SIZE,
            fg,
            TextAlign::Left,
        );
    }

    /// Title and OHLC values of the hovered (or latest) bar, top left.
    fn status_line(&self, p: &Painter, layer: &mut Layer) {
        let theme = &self.theme;
        let size = STATUS_FONT_SIZE;
        let y = STATUS_INSET + size / 2.0;
        let mut x = STATUS_INSET;
        let gap = size * 0.602;
        let mut put = |layer: &mut Layer, text: String, color: Color, gap: f64| {
            let w = text_width(&text, size);
            p.text(layer, text, x, y, size, color, TextAlign::Left);
            x += w + gap;
        };
        if !self.title.is_empty() {
            put(layer, self.title.clone(), theme.text_primary, gap * 2.0);
        }
        if let Some(e) = self.chart_type_error() {
            put(layer, e.to_owned(), theme.down, gap);
        }
        let Some(b) = self.status_bar() else { return };
        let value_color = if b.close >= b.open {
            theme.series_up
        } else {
            theme.series_down
        };
        let prices = [("O", b.open), ("H", b.high), ("L", b.low), ("C", b.close)]
            .map(|(name, v)| (name, self.format_price(v)));
        let change = b.close - b.open;
        let pct = if b.open != 0.0 {
            change / b.open * 100.0
        } else {
            0.0
        };
        let sign = if change > 0.0 { "+" } else { "" };
        let change = format!("{sign}{} ({sign}{:.2}%)", self.format_price(change), pct);
        // A narrow chart shows what fits before the price axis; the close goes last.
        let width = |prices: &[(&str, String)], change: &str| -> f64 {
            let prices = prices
                .iter()
                .map(|(name, v)| text_width(name, size) + text_width(v, size) + gap * 1.5);
            prices.sum::<f64>() + text_width(change, size)
        };
        let room = self.layout.panes.first().map_or(0.0, |pl| pl.axis.x) - x;
        let Some((prices, change)) = [
            (&prices[..], change.as_str()),
            (&prices[..], ""),
            (&prices[3..], change.as_str()),
            (&prices[3..], ""),
        ]
        .into_iter()
        .find(|(prices, change)| width(prices, change) <= room) else {
            return;
        };
        let mut put = |text: &str, color: Color, gap: f64| {
            p.text(layer, text.to_owned(), x, y, size, color, TextAlign::Left);
            x += text_width(text, size) + gap;
        };
        for (name, v) in prices {
            put(name, theme.text_primary, gap * 0.5);
            put(v, value_color, gap);
        }
        if !change.is_empty() {
            put(change, value_color, gap);
        }
    }

    /// One status line per indicator (see [`Chart::legend`]).
    fn indicator_status_lines(&self, p: &Painter, layer: &mut Layer) {
        let theme = &self.theme;
        let size = STATUS_FONT_SIZE;
        let gap = size * 0.602;
        if let Some(v) = self.volume_legend() {
            let color = if v.visible {
                theme.text_primary
            } else {
                theme.text_secondary
            };
            let title = VOLUME_TITLE.to_owned();
            p.text(
                layer,
                title,
                STATUS_INSET,
                v.y,
                size,
                color,
                TextAlign::Left,
            );
            if !v.value.is_empty() {
                let x = STATUS_INSET + text_width(VOLUME_TITLE, size) + gap;
                p.text(layer, v.value, x, v.y, size, v.color, TextAlign::Left);
            }
        }
        for e in self.compared_legend() {
            let Some(pl) = self.layout.panes.get(e.pane) else {
                continue;
            };
            if e.y + size / 2.0 > pl.rect.bottom() {
                continue;
            }
            let mut x = STATUS_INSET;
            let mut put = |text: &str, color: Color| {
                p.text(layer, text.to_owned(), x, e.y, size, color, TextAlign::Left);
                x += text_width(text, size) + gap;
            };
            let title = if e.visible {
                theme.text_primary
            } else {
                theme.text_secondary
            };
            put(&e.title, title);
            for v in &e.values {
                put(&v.text, v.color);
            }
            if let Some(s) = &e.status {
                let color = if e.failed {
                    theme.down
                } else {
                    theme.text_secondary
                };
                put(s, color);
            }
        }
        for e in self.legend() {
            let Some(pl) = self.layout.panes.get(e.pane) else {
                continue;
            };
            if e.y + size / 2.0 > pl.rect.bottom() || legend_width(&e) <= 0.0 {
                continue;
            }
            let mut x = STATUS_INSET;
            let title_color = if e.visible {
                theme.text_primary
            } else {
                theme.text_secondary
            };
            let mut put = |text: &str, color: Color| {
                if text.is_empty() {
                    return;
                }
                p.text(layer, text.to_owned(), x, e.y, size, color, TextAlign::Left);
                x += text_width(text, size) + gap;
            };
            put(&e.title, title_color);
            put(&e.inputs, title_color);
            for v in &e.values {
                put(&v.text, v.color);
            }
            if let Some(err) = &e.error {
                put(err, theme.down);
            }
            if let Some(st) = &e.status {
                put(st, theme.text_secondary);
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::chart::tests::chart;
    use crate::theme::ThemeKind;

    pub(crate) fn all_inside(scene: &Scene) -> bool {
        let (w, h) = (scene.width as f32, scene.height as f32);
        scene.layers.iter().all(|l| {
            l.rects.iter().all(|r| {
                r.x >= 0.0
                    && r.y >= 0.0
                    && r.w > 0.0
                    && r.h > 0.0
                    && r.x + r.w <= w
                    && r.y + r.h <= h
            }) && l.tris.len() % 3 == 0
                && l.tris
                    .iter()
                    .all(|v| v.x >= -0.01 && v.y >= -0.01 && v.x <= w + 0.01 && v.y <= h + 0.01)
        })
    }

    #[test]
    fn the_status_line_ends_before_the_price_axis() {
        let mut c = chart(300);
        c.set_title("SYMBOL");
        let mut shown = |width: f64| {
            c.resize(width, 400.0, 1.0);
            let axis = c.layout().panes[0].axis.x;
            let y = STATUS_INSET + STATUS_FONT_SIZE / 2.0;
            let texts: Vec<String> = c
                .scene()
                .layers
                .iter()
                .flat_map(|l| l.texts.iter())
                .filter(|t| (f64::from(t.y) - y).abs() < 0.01 && f64::from(t.x) < axis)
                .map(|t| {
                    assert!(f64::from(t.x) + text_width(&t.text, STATUS_FONT_SIZE) <= axis);
                    t.text.clone()
                })
                .collect();
            texts
        };
        let wide = shown(900.0);
        assert_eq!(wide.len(), 10);
        let narrow = shown(300.0);
        assert_eq!(narrow[..2], ["SYMBOL", "C"]);
        assert_eq!(narrow[2..], wide[8..]);
        assert_eq!(shown(150.0), ["SYMBOL"]);
    }

    #[test]
    fn scene_draws_candles_volume_and_labels() {
        let c = chart(300);
        let scene = c.scene();
        assert_eq!((scene.width, scene.height), (800, 600));
        assert_eq!(scene.background, c.theme().bg_chart);
        assert_eq!(scene.layers.len(), 7);
        let base = &scene.layers[LAYER_BASE];
        let (from, to) = c.time_scale().visible_range().unwrap();
        let n = to - from + 1;
        let up = base
            .rects
            .iter()
            .filter(|r| r.color == c.theme().up)
            .count();
        let down = base
            .rects
            .iter()
            .filter(|r| r.color == c.theme().down)
            .count();
        // wick + body per bar; a bar half outside the pane may be clipped away
        assert!(
            up + down >= 2 * n - 2 && up + down <= 2 * n,
            "{up} {down} {n}"
        );
        let vol = base
            .rects
            .iter()
            .filter(|r| r.color.a == VOLUME_ALPHA)
            .count();
        assert!(vol >= n - 1 && vol <= n);
        let labels = &scene.layers[LAYER_LABELS];
        assert!(
            labels.texts.iter().any(|t| t.align == TextAlign::Center),
            "time labels"
        );
        assert!(labels.texts.iter().any(|t| t.text == "O"), "status line");
        assert!(scene.layers[LAYER_INDICATORS].tris.is_empty());
        assert!(all_inside(&scene));
    }

    #[test]
    fn last_price_layer() {
        let c = chart(300);
        let scene = c.scene();
        let layer = &scene.layers[LAYER_LAST_PRICE];
        let lp = c.last_price().unwrap();
        assert_eq!(layer.texts.len(), 1);
        assert_eq!(layer.texts[0].text, lp.label);
        assert_eq!(layer.texts[0].color, c.theme().label_text);
        let color = if lp.up { c.theme().up } else { c.theme().down };
        assert!(layer.rects.iter().all(|r| r.color == color));
        assert!(layer.rects.len() > 10, "dashed line + label");
    }

    #[test]
    fn crosshair_layer_only_when_visible() {
        let mut c = chart(300);
        assert!(c.scene().layers[LAYER_CROSSHAIR].rects.is_empty());
        c.set_crosshair(300.0, 250.0);
        let scene = c.scene();
        let layer = &scene.layers[LAYER_CROSSHAIR];
        let ch = c.crosshair().unwrap();
        let texts: Vec<_> = layer.texts.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(texts, [ch.price_label.as_str(), ch.time_label.as_str()]);
        assert!(layer.rects.iter().any(|r| r.color == c.theme().crosshair));
        assert!(all_inside(&scene));
    }

    #[test]
    fn hidpi_scene_is_in_physical_pixels() {
        let mut c = chart(300);
        c.resize(800.0, 600.0, 2.0);
        c.set_theme(ThemeKind::Light);
        let scene = c.scene();
        assert_eq!((scene.width, scene.height), (1600, 1200));
        assert_eq!(scene.background, c.theme().bg_chart);
        assert!(all_inside(&scene));
        let t = &scene.layers[LAYER_LABELS].texts[0];
        assert!(t.size >= 24.0);
    }

    #[test]
    fn hidden_volume_and_empty_chart() {
        let mut c = chart(300);
        c.set_volume_visible(false);
        let scene = c.scene();
        assert!(
            !scene.layers[LAYER_BASE]
                .rects
                .iter()
                .any(|r| r.color.a == VOLUME_ALPHA)
        );
        let empty = Chart::new(400.0, 300.0, 1.0);
        let scene = empty.scene();
        assert!(scene.layers[LAYER_LAST_PRICE].rects.is_empty());
        assert!(all_inside(&scene));
    }
}
