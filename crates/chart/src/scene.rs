//! Renderer-independent display list.
//!
//! [`Chart::scene`] turns the model into flat primitives in **physical pixels**, snapped to
//! the pixel grid: axis-aligned rectangles (candle bodies, wicks, volume columns, grid and
//! crosshair lines, label backgrounds) and text runs. The wgpu renderer draws rectangles as
//! instanced quads and text through glyphon, layer by layer (rectangles of a layer first,
//! then its text), so tests can check what will be drawn without a GPU.

use crate::chart::Chart;
use crate::layout::{AXIS_FONT_SIZE, LABEL_PADDING_X, Rect, STATUS_FONT_SIZE, text_width};
use crate::theme::Color;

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
}

/// One drawing layer: its rectangles are drawn first, then its text.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layer {
    /// Rectangles in draw order.
    pub rects: Vec<RectPrim>,
    /// Text runs.
    pub texts: Vec<TextPrim>,
}

/// Index of the base layer (grid, volume, candles, axis labels, status line).
pub const LAYER_BASE: usize = 0;
/// Index of the last price layer.
pub const LAYER_LAST_PRICE: usize = 1;
/// Index of the crosshair layer.
pub const LAYER_CROSSHAIR: usize = 2;

/// Everything needed to draw one frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    /// Target width in physical pixels.
    pub width: u32,
    /// Target height in physical pixels.
    pub height: u32,
    /// Clear colour.
    pub background: Color,
    /// Layers, bottom to top.
    pub layers: Vec<Layer>,
}

/// Physical-pixel helper: converts logical coordinates and clips.
struct Painter {
    s: f64,
}

impl Painter {
    fn px(&self, v: f64) -> f64 {
        (v * self.s).round()
    }

    fn line_width(&self) -> f64 {
        self.s.floor().max(1.0)
    }

    /// Pushes the physical rectangle `x0..x1` x `y0..y1`, clipped to `clip` (physical).
    fn push(layer: &mut Layer, clip: &Rect, x0: f64, y0: f64, x1: f64, y1: f64, color: Color) {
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

    fn clip(&self, r: &Rect) -> Rect {
        let x = self.px(r.x);
        let y = self.px(r.y);
        Rect::new(x, y, self.px(r.right()) - x, self.px(r.bottom()) - y)
    }

    /// Logical rectangle, snapped.
    fn rect(&self, layer: &mut Layer, clip: &Rect, r: Rect, color: Color) {
        let (x0, y0) = (self.px(r.x), self.px(r.y));
        let (x1, y1) = (self.px(r.right()), self.px(r.bottom()));
        Self::push(layer, clip, x0, y0, x1, y1, color);
    }

    /// Horizontal line at logical y from x0 to x1, optionally dashed (`dash` logical px).
    #[allow(clippy::too_many_arguments)]
    fn hline(&self, layer: &mut Layer, clip: &Rect, y: f64, x0: f64, x1: f64, c: Color, dash: f64) {
        let t = self.line_width();
        let yp = (y * self.s - t / 2.0).round();
        self.dashes(self.px(x0), self.px(x1), dash, |a, b| {
            Self::push(layer, clip, a, yp, b, yp + t, c);
        });
    }

    /// Vertical line at logical x from y0 to y1, optionally dashed.
    #[allow(clippy::too_many_arguments)]
    fn vline(&self, layer: &mut Layer, clip: &Rect, x: f64, y0: f64, y1: f64, c: Color, dash: f64) {
        let t = self.line_width();
        let xp = (x * self.s - t / 2.0).round();
        self.dashes(self.px(y0), self.px(y1), dash, |a, b| {
            Self::push(layer, clip, xp, a, xp + t, b, c);
        });
    }

    fn dashes(&self, from: f64, to: f64, dash: f64, mut f: impl FnMut(f64, f64)) {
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
    fn text(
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
        let mut last = Layer::default();
        let mut cross = Layer::default();

        // Grid.
        let price_ticks = self.price_ticks();
        let time_ticks = self.time_ticks();
        for t in &price_ticks {
            p.hline(&mut base, &pane, t.y, 0.0, l.pane.w, theme.grid, 0.0);
        }
        for t in &time_ticks {
            p.vline(&mut base, &pane, t.x, 0.0, l.pane.h, theme.grid, 0.0);
        }

        // Candles and volume.
        if let Some((from, to)) = self.time.visible_range() {
            let sp = self.time.bar_spacing() * p.s;
            let wick = p.line_width();
            let mut body = (sp * 0.8).floor().max(1.0);
            if body > wick && (body - wick) % 2.0 == 1.0 {
                body -= 1.0;
            }
            let vol_h = l.volume.h;
            let vol_bottom = p.px(l.volume.bottom());
            for (i, b) in self.bars[from..=to].iter().enumerate() {
                let cx = p.px(self.time.index_to_x((from + i) as f64));
                let up = b.close >= b.open;
                let color = if up { theme.up } else { theme.down };
                if self.volume_visible && self.volume_max > 0.0 && b.volume.is_finite() {
                    let h = (b.volume / self.volume_max * vol_h * p.s).round().max(1.0);
                    let x0 = cx - (body / 2.0).floor();
                    let c = color.with_alpha(VOLUME_ALPHA);
                    Painter::push(
                        &mut base,
                        &pane,
                        x0,
                        vol_bottom - h,
                        x0 + body,
                        vol_bottom,
                        c,
                    );
                }
                if !(b.high.is_finite() && b.low.is_finite() && b.open.is_finite())
                    || !b.close.is_finite()
                {
                    continue;
                }
                let (yh, yl) = (
                    p.px(self.price.price_to_y(b.high)),
                    p.px(self.price.price_to_y(b.low)),
                );
                let wx = cx - (wick / 2.0).floor();
                let (wy0, wy1) = (yh.min(yl), yh.max(yl).max(yh.min(yl) + 1.0));
                Painter::push(&mut base, &pane, wx, wy0, wx + wick, wy1, color);
                let (yo, yc) = (
                    p.px(self.price.price_to_y(b.open)),
                    p.px(self.price.price_to_y(b.close)),
                );
                let (by0, by1) = (yo.min(yc), yo.max(yc).max(yo.min(yc) + 1.0));
                let bx = cx - (body / 2.0).floor();
                Painter::push(&mut base, &pane, bx, by0, bx + body, by1, color);
            }
        }

        // Axis separators.
        p.vline(
            &mut base,
            &full,
            l.price_axis.x,
            0.0,
            l.size.h,
            theme.border,
            0.0,
        );
        p.hline(
            &mut base,
            &full,
            l.time_axis.y,
            0.0,
            l.pane.w,
            theme.border,
            0.0,
        );

        // Axis labels.
        // Tick labels hidden behind the last price / crosshair labels are skipped.
        let half = AXIS_FONT_SIZE / 2.0 + 1.0;
        let covered: Vec<f64> = self
            .last_price()
            .map(|lp| lp.y)
            .into_iter()
            .chain(self.crosshair.as_ref().map(|c| c.y))
            .map(|y| {
                // `max` keeps the range valid when the pane is shorter than a label
                // (a hidden 0 x 0 canvas); `f64::clamp` panics on `min > max`.
                let lo = AXIS_LABEL_HEIGHT / 2.0;
                y.clamp(lo, (l.pane.h - lo).max(lo))
            })
            .collect();
        for t in &price_ticks {
            let hidden = covered
                .iter()
                .any(|&y| (y - t.y).abs() < (AXIS_LABEL_HEIGHT + AXIS_FONT_SIZE) / 2.0);
            if !hidden && t.y >= half && t.y <= l.pane.h - half {
                let x = l.price_axis.x + LABEL_PADDING_X;
                p.text(
                    &mut base,
                    t.label.clone(),
                    x,
                    t.y,
                    AXIS_FONT_SIZE,
                    theme.text_secondary,
                    TextAlign::Left,
                );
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
                    &mut base,
                    t.label.clone(),
                    t.x,
                    time_y,
                    AXIS_FONT_SIZE,
                    theme.text_secondary,
                    TextAlign::Center,
                );
            }
        }

        self.status_line(&p, &mut base);

        // Last price.
        if let Some(lp) = self.last_price() {
            let color = if lp.up { theme.up } else { theme.down };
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
                lp.y,
                lp.label,
                color,
                theme.label_text,
            );
        }

        // Crosshair.
        if let Some(ch) = &self.crosshair {
            p.vline(
                &mut cross,
                &pane,
                ch.x,
                0.0,
                l.pane.h,
                theme.crosshair,
                CROSSHAIR_DASH,
            );
            p.hline(
                &mut cross,
                &pane,
                ch.y,
                0.0,
                l.pane.w,
                theme.crosshair,
                CROSSHAIR_DASH,
            );
            let (bg, fg) = (theme.text_primary, theme.bg_chart);
            self.axis_label(&p, &mut cross, &full, ch.y, ch.price_label.clone(), bg, fg);
            if !ch.time_label.is_empty() {
                let w = text_width(&ch.time_label, AXIS_FONT_SIZE) + 2.0 * LABEL_PADDING_X;
                let x = (ch.x - w / 2.0).clamp(0.0, (l.pane.w - w).max(0.0));
                let r = Rect::new(x, l.time_axis.y + 1.0, w, l.time_axis.h - 2.0);
                p.rect(&mut cross, &full, r, bg);
                p.text(
                    &mut cross,
                    ch.time_label.clone(),
                    x + w / 2.0,
                    time_y,
                    AXIS_FONT_SIZE,
                    fg,
                    TextAlign::Center,
                );
            }
        }

        Scene {
            width: full.w.max(0.0) as u32,
            height: full.h.max(0.0) as u32,
            background: theme.bg_chart,
            layers: vec![base, last, cross],
        }
    }

    /// A label on the price axis centred at `y` (clamped into the pane).
    #[allow(clippy::too_many_arguments)]
    fn axis_label(
        &self,
        p: &Painter,
        layer: &mut Layer,
        clip: &Rect,
        y: f64,
        text: String,
        bg: Color,
        fg: Color,
    ) {
        let l = &self.layout;
        let h = AXIS_LABEL_HEIGHT;
        let cy = y.clamp(h / 2.0, (l.pane.h - h / 2.0).max(h / 2.0));
        let r = Rect::new(l.price_axis.x + 1.0, cy - h / 2.0, l.price_axis.w - 1.0, h);
        p.rect(layer, clip, r, bg);
        p.text(
            layer,
            text,
            l.price_axis.x + LABEL_PADDING_X,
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
        let y = 8.0 + size / 2.0;
        let mut x = 8.0;
        let gap = size * 0.602;
        let mut put = |layer: &mut Layer, text: String, color: Color, gap: f64| {
            let w = text_width(&text, size);
            p.text(layer, text, x, y, size, color, TextAlign::Left);
            x += w + gap;
        };
        if !self.title.is_empty() {
            put(layer, self.title.clone(), theme.text_primary, gap * 2.0);
        }
        let Some(b) = self.status_bar() else { return };
        let value_color = if b.close >= b.open {
            theme.up
        } else {
            theme.down
        };
        for (name, v) in [("O", b.open), ("H", b.high), ("L", b.low), ("C", b.close)] {
            put(layer, name.to_string(), theme.text_primary, gap * 0.5);
            put(layer, self.format_price(v), value_color, gap);
        }
        let change = b.close - b.open;
        let pct = if b.open != 0.0 {
            change / b.open * 100.0
        } else {
            0.0
        };
        let sign = if change > 0.0 { "+" } else { "" };
        put(
            layer,
            format!("{sign}{} ({sign}{:.2}%)", self.format_price(change), pct),
            value_color,
            gap,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::tests::chart;
    use crate::theme::ThemeKind;

    fn all_rects_inside(scene: &Scene) -> bool {
        scene.layers.iter().flat_map(|l| &l.rects).all(|r| {
            r.x >= 0.0
                && r.y >= 0.0
                && r.w > 0.0
                && r.h > 0.0
                && r.x + r.w <= scene.width as f32
                && r.y + r.h <= scene.height as f32
        })
    }

    #[test]
    fn scene_draws_candles_volume_and_labels() {
        let c = chart(300);
        let scene = c.scene();
        assert_eq!((scene.width, scene.height), (800, 600));
        assert_eq!(scene.background, c.theme().bg_chart);
        assert_eq!(scene.layers.len(), 3);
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
        assert!(
            base.texts.iter().any(|t| t.align == TextAlign::Center),
            "time labels"
        );
        assert!(base.texts.iter().any(|t| t.text == "O"), "status line");
        assert!(all_rects_inside(&scene));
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
        assert!(all_rects_inside(&scene));
    }

    #[test]
    fn hidpi_scene_is_in_physical_pixels() {
        let mut c = chart(300);
        c.resize(800.0, 600.0, 2.0);
        c.set_theme(ThemeKind::Light);
        let scene = c.scene();
        assert_eq!((scene.width, scene.height), (1600, 1200));
        assert_eq!(scene.background, c.theme().bg_chart);
        assert!(all_rects_inside(&scene));
        let t = &scene.layers[LAYER_BASE].texts[0];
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
        assert!(all_rects_inside(&scene));
    }
}
