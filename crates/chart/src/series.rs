//! Draws the main series in every chart type, and the volume columns.
//!
//! Boxes (candles, bricks, bars, columns) are pixel-snapped rectangles; lines, areas and
//! the X and O of point & figure are triangles. Only visible bars are visited, except for
//! Kagi, whose line thickness depends on the lines before.

use candela_model::Bar;

use crate::chart::Chart;
use crate::chart_type::ChartType;
use crate::layout::Rect;
use crate::plots::{Mesh, snap};
use crate::scene::{Layer, Painter, VOLUME_ALPHA};
use crate::theme::{CandleColors, Color};

/// Width of the line of line-like types (logical px).
const LINE_WIDTH: f64 = 2.0;
/// Opacity of the fill of areas and baselines.
const AREA_ALPHA: f32 = 0.15;
/// Opacity of a brick or line that is not finished.
const UNFINISHED_ALPHA: f32 = 0.45;
/// Dash length of the level of a baseline (logical px).
const LEVEL_DASH: f64 = 2.0;
/// Widths of thick (rising) and thin (falling) Kagi lines (logical px).
const KAGI_WIDTHS: (f64, f64) = (3.0, 1.0);
/// Smallest point & figure box that is drawn as an X or O (logical px); columns with
/// smaller boxes are plain blocks.
const MIN_GLYPH: f64 = 4.0;
/// Segments of an O.
const O_SEGMENTS: usize = 20;

/// Where a Kagi line is thick (yang) or thin (yin).
#[derive(Debug, Clone, Copy, PartialEq)]
struct KagiLine {
    /// Whether it starts thick.
    from: bool,
    /// Whether it ends thick.
    to: bool,
    /// Price at which that changes.
    turn: Option<f64>,
}

/// A line gets thick where it rises above the last high (shoulder) and thin where it falls
/// below the last low (waist). The first line is thick when it rises.
fn kagi_lines(bars: &[Bar]) -> Vec<KagiLine> {
    let mut thick = bars.first().is_some_and(|b| b.close >= b.open);
    let mut out = Vec::with_capacity(bars.len());
    for (i, b) in bars.iter().enumerate() {
        let from = thick;
        let mut turn = None;
        // The line before went the other way, so it started at the last shoulder (waist).
        if let Some(prev) = i.checked_sub(1).and_then(|p| bars.get(p)) {
            let level = prev.open;
            if b.close > b.open && !thick && b.close > level {
                (thick, turn) = (true, Some(level));
            } else if b.close < b.open && thick && b.close < level {
                (thick, turn) = (false, Some(level));
            }
        }
        out.push(KagiLine {
            from,
            to: thick,
            turn,
        });
    }
    out
}

/// Number of boxes in a column of `bar`.
fn box_count(bar: &Bar, size: f64) -> usize {
    let n = ((bar.close - bar.open).abs() / size).round();
    if n.is_finite() && n >= 1.0 {
        n.min(10_000.0) as usize
    } else {
        0
    }
}

impl CandleColors {
    fn map(self, f: impl Fn(Color) -> Color) -> Self {
        Self {
            body: self.body.map(&f),
            wick: self.wick.map(&f),
            border: self.border.map(&f),
        }
    }
}

impl Chart {
    /// Volume columns behind the series, coloured by the direction of the bar.
    pub(crate) fn draw_volume(&self, p: &Painter, layer: &mut Layer) {
        let Some((from, to)) = self.time.visible_range() else {
            return;
        };
        if !(self.volume_listed && self.volume_visible && self.volume_max > 0.0) {
            return;
        }
        let pane = p.clip(&self.layout.pane);
        let body = self.body_width(p);
        let bottom = p.px(self.layout.volume.bottom());
        for (i, b) in self.bars[from..=to].iter().enumerate() {
            if !b.volume.is_finite() {
                continue;
            }
            let h = (b.volume / self.volume_max * self.layout.volume.h * p.s)
                .round()
                .max(1.0);
            let x0 = self.bar_x(p, from + i) - (body / 2.0).floor();
            let c = self
                .direction_color(b.close >= b.open)
                .with_alpha(VOLUME_ALPHA);
            Painter::push(layer, &pane, x0, bottom - h, x0 + body, bottom, c);
        }
    }

    /// The main series in the current chart type.
    pub(crate) fn draw_series(&self, p: &Painter, layer: &mut Layer) {
        let Some((from, to)) = self.time.visible_range() else {
            return;
        };
        let range = from..=to;
        match self.chart_type {
            ChartType::Line
            | ChartType::LineMarkers
            | ChartType::StepLine
            | ChartType::Area
            | ChartType::Baseline { .. } => self.draw_line_series(p, layer, from, to),
            ChartType::Kagi { .. } => self.draw_kagi(p, layer, from, to),
            ChartType::PointFigure { .. } => {
                for i in range {
                    self.draw_column(p, layer, i);
                }
            }
            ChartType::Bars => range.for_each(|i| self.draw_ohlc_bar(p, layer, i)),
            ChartType::HighLow => {
                for i in range {
                    let b = &self.bars[i];
                    let c = self.bar_main_color(i, b.close >= b.open);
                    self.draw_block(p, layer, i, b.low, b.high, c);
                }
            }
            ChartType::Columns => {
                let bottom = p.px(self.layout.pane.bottom());
                let pane = p.clip(&self.layout.pane);
                let w = self.body_width(p);
                for i in range {
                    let y = self.price_y(p, self.bars[i].close);
                    if y.is_finite() {
                        let c = self.bar_main_color(i, self.rises_from_previous(i));
                        let x0 = self.bar_x(p, i) - (w / 2.0).floor();
                        Painter::push(layer, &pane, x0, y.min(bottom - 1.0), x0 + w, bottom, c);
                    }
                }
            }
            ChartType::HollowCandles => {
                for i in range {
                    let up = self.rises_from_previous(i);
                    let hollow = self.bars[i].close >= self.bars[i].open;
                    self.draw_candle(p, layer, i, self.candle_colors(i, up), hollow);
                }
            }
            ChartType::Candles
            | ChartType::HeikinAshi
            | ChartType::Renko { .. }
            | ChartType::LineBreak { .. } => {
                for i in range {
                    let up = self.bars[i].close >= self.bars[i].open;
                    let mut colors = self.candle_colors(i, up);
                    if self.is_unfinished(i) {
                        colors = colors.map(|c| c.with_alpha(c.a * UNFINISHED_ALPHA));
                    }
                    self.draw_candle(p, layer, i, colors, false);
                }
            }
        }
    }

    /// Whether bar `i` is the unfinished one of a type without time.
    fn is_unfinished(&self, i: usize) -> bool {
        self.chart_type.is_timeless() && i + 1 == self.bars.len()
    }

    /// Whether bar `i` closes at or above the bar before it.
    fn rises_from_previous(&self, i: usize) -> bool {
        let b = &self.bars[i];
        let reference = i
            .checked_sub(1)
            .map(|j| self.bars[j].close)
            .filter(|c| c.is_finite())
            .unwrap_or(b.open);
        b.close >= reference
    }

    fn direction_color(&self, up: bool) -> Color {
        if up {
            self.theme.series_up
        } else {
            self.theme.series_down
        }
    }

    /// The colour of a bar drawn in one colour; `barcolor()` wins.
    fn bar_main_color(&self, i: usize, up: bool) -> Color {
        self.bar_color(i)
            .unwrap_or_else(|| self.direction_color(up))
    }

    /// The colours of candle `i`; `barcolor()` replaces the colour of every drawn part.
    fn candle_colors(&self, i: usize, up: bool) -> CandleColors {
        let c = if up {
            self.theme.candle_up
        } else {
            self.theme.candle_down
        };
        match self.bar_color(i) {
            Some(script) => c.map(|_| script),
            None => c,
        }
    }

    /// Centre of bar `i` (physical px, snapped).
    fn bar_x(&self, p: &Painter, i: usize) -> f64 {
        p.px(self.time.index_to_x(i as f64))
    }

    /// Y of a price (physical px, snapped).
    fn price_y(&self, p: &Painter, price: f64) -> f64 {
        p.px(self.layout.pane.y + self.price.price_to_y(price))
    }

    /// A body-wide block between two prices, at least one pixel high.
    fn draw_block(&self, p: &Painter, layer: &mut Layer, i: usize, a: f64, b: f64, c: Color) {
        let (ya, yb) = (self.price_y(p, a), self.price_y(p, b));
        if !(ya.is_finite() && yb.is_finite()) {
            return;
        }
        let w = self.body_width(p);
        let x0 = self.bar_x(p, i) - (w / 2.0).floor();
        let (y0, y1) = (ya.min(yb), ya.max(yb).max(ya.min(yb) + 1.0));
        let pane = p.clip(&self.layout.pane);
        Painter::push(layer, &pane, x0, y0, x0 + w, y1, c);
    }

    /// Wick, outline and body of candle `i`. `hollow`: no body, whatever `colors` says; the
    /// outline then uses the body's colour if there is no border.
    fn draw_candle(
        &self,
        p: &Painter,
        layer: &mut Layer,
        i: usize,
        colors: CandleColors,
        hollow: bool,
    ) {
        let b = &self.bars[i];
        if ![b.open, b.high, b.low, b.close]
            .iter()
            .all(|v| v.is_finite())
        {
            return;
        }
        let pane = p.clip(&self.layout.pane);
        let t = p.line_width();
        let cx = self.bar_x(p, i);
        let (yh, yl) = (self.price_y(p, b.high), self.price_y(p, b.low));
        let (yo, yc) = (self.price_y(p, b.open), self.price_y(p, b.close));
        let (y0, y1) = (yo.min(yc), yo.max(yc).max(yo.min(yc) + 1.0));
        let w = self.body_width(p);
        let x0 = cx - (w / 2.0).floor();
        let x1 = x0 + w;

        let (body, border) = if hollow {
            (None, colors.border.or(colors.body))
        } else {
            (colors.body, colors.border)
        };
        // Too small for an outline around something: one block in the colour that shows.
        let small = w < 3.0 * t || y1 - y0 < 3.0 * t;
        let solid = body.is_some() || (small && border.is_some());

        if let Some(c) = colors.wick {
            let wx = cx - (t / 2.0).floor();
            let (wy0, wy1) = (yh.min(yl), yh.max(yl).max(yh.min(yl) + 1.0));
            // An opaque body covers the wick; otherwise it must not show through.
            let covered = solid && body.or(border).is_some_and(|c| c.a >= 1.0);
            if covered || (body.is_none() && border.is_none()) {
                Painter::push(layer, &pane, wx, wy0, wx + t, wy1, c);
            } else {
                Painter::push(layer, &pane, wx, wy0, wx + t, y0.max(wy0), c);
                Painter::push(layer, &pane, wx, y1.min(wy1), wx + t, wy1, c);
            }
        }
        let mut block = |x0: f64, y0: f64, x1: f64, y1: f64, c: Color| {
            Painter::push(layer, &pane, x0, y0, x1, y1, c);
        };
        match (body, border) {
            (None, None) => {}
            (Some(c), None) => block(x0, y0, x1, y1, c),
            (Some(c), Some(line)) if c == line => block(x0, y0, x1, y1, c),
            (body, Some(line)) if small => {
                let bg = self.theme.bg_chart;
                let c = match body {
                    Some(c) if c.contrast(bg) >= line.contrast(bg) => c,
                    _ => line,
                };
                block(x0, y0, x1, y1, c);
            }
            (body, Some(line)) => {
                if let Some(c) = body {
                    block(x0 + t, y0 + t, x1 - t, y1 - t, c);
                }
                block(x0, y0, x1, y0 + t, line);
                block(x0, y1 - t, x1, y1, line);
                block(x0, y0 + t, x0 + t, y1 - t, line);
                block(x1 - t, y0 + t, x1, y1 - t, line);
            }
        }
    }

    fn draw_ohlc_bar(&self, p: &Painter, layer: &mut Layer, i: usize) {
        let b = &self.bars[i];
        let [yo, yh, yl, yc] = [b.open, b.high, b.low, b.close].map(|v| self.price_y(p, v));
        if ![yo, yh, yl, yc].iter().all(|v| v.is_finite()) {
            return;
        }
        let c = self.bar_main_color(i, b.close >= b.open);
        let pane = p.clip(&self.layout.pane);
        let t = p.line_width();
        let arm = (self.body_width(p) / 2.0).floor();
        let x = self.bar_x(p, i) - (t / 2.0).floor();
        let (y0, y1) = (yh.min(yl), yh.max(yl).max(yh.min(yl) + t));
        Painter::push(layer, &pane, x, y0, x + t, y1, c);
        if arm >= 1.0 {
            // Inside the range, so that a close at the low does not stick out.
            let tick = |y: f64| (y - (t / 2.0).floor()).clamp(y0, y1 - t);
            let (o, cl) = (tick(yo), tick(yc));
            Painter::push(layer, &pane, x - arm, o, x, o + t, c);
            Painter::push(layer, &pane, x + t, cl, x + t + arm, cl + t, c);
        }
    }

    /// Line, line with markers, step line, area and baseline.
    fn draw_line_series(&self, p: &Painter, layer: &mut Layer, from: usize, to: usize) {
        let pane = p.clip(&self.layout.pane);
        // One bar more on each side, so that the line leaves the pane.
        let (from, to) = (from.saturating_sub(1), (to + 1).min(self.bars.len() - 1));
        let width = (LINE_WIDTH * p.s).round().max(1.0);
        let odd = width as i64 % 2 == 1;
        let crisp = |v: f64| if odd { snap(v) } else { v.round() };
        let y_of = |price: f64| (self.layout.pane.y + self.price.price_to_y(price)) * p.s;
        // Runs of bars with a close.
        let mut runs: Vec<Vec<(f64, f64)>> = vec![Vec::new()];
        for i in from..=to {
            let y = y_of(self.bars[i].close);
            let x = self.time.index_to_x(i as f64) * p.s;
            match runs.last_mut() {
                Some(run) if y.is_finite() => run.push((x, y)),
                Some(run) if !run.is_empty() => runs.push(Vec::new()),
                _ => {}
            }
        }
        if let ChartType::Baseline { level } = self.chart_type {
            let y = (self.layout.pane.bottom() - self.layout.pane.h * level / 100.0) * p.s;
            let y = snap(y);
            let mut mesh = Mesh::new(&mut layer.tris, pane);
            for run in &runs {
                self.draw_baseline_run(&mut mesh, run, y, width);
            }
            let line = self.theme.text_secondary;
            let t = p.line_width();
            p.dashes(pane.x, pane.right(), LEVEL_DASH, |a, b| {
                Painter::push(layer, &pane, a, y - t / 2.0, b, y + t / 2.0, line);
            });
            return;
        }
        let color = self.theme.accent;
        let mut mesh = Mesh::new(&mut layer.tris, pane);
        for run in &runs {
            let mut pts = run.clone();
            match self.chart_type {
                ChartType::Area => {
                    fill_to(&mut mesh, run, pane.bottom(), color.with_alpha(AREA_ALPHA));
                }
                ChartType::StepLine => {
                    pts.clear();
                    for &(x, y) in run {
                        let (x, y) = (crisp(x), crisp(y));
                        if let Some(&(_, y0)) = pts.last() {
                            pts.push((x, y0));
                        }
                        pts.push((x, y));
                    }
                }
                _ => {}
            }
            draw_run(&mut mesh, &pts, color, width);
            if self.chart_type == ChartType::LineMarkers {
                // Dots that would touch each other are left out.
                let r = (LINE_WIDTH + 1.0) * p.s;
                if self.time.bar_spacing() * p.s >= 2.0 * r + p.s {
                    for &(x, y) in run {
                        mesh.circle(color, x, y, r);
                    }
                }
            }
        }
    }

    /// One run of a baseline: split where it crosses the level at `level_y`.
    fn draw_baseline_run(&self, mesh: &mut Mesh, run: &[(f64, f64)], level_y: f64, width: f64) {
        let above = |y: f64| y <= level_y;
        let mut part: Vec<(f64, f64)> = Vec::new();
        let mut parts: Vec<(bool, Vec<(f64, f64)>)> = Vec::new();
        for &(x, y) in run {
            if let Some(&(x0, y0)) = part.last()
                && above(y0) != above(y)
            {
                let t = (level_y - y0) / (y - y0);
                let cross = (x0 + (x - x0) * t, level_y);
                part.push(cross);
                parts.push((above(y0), std::mem::replace(&mut part, vec![cross])));
                part.push((x, y));
                continue;
            }
            part.push((x, y));
        }
        if let Some(&(_, y)) = part.last() {
            parts.push((above(y), part));
        }
        for (up, pts) in &parts {
            let c = self.direction_color(*up);
            fill_to(mesh, pts, level_y, c.with_alpha(AREA_ALPHA));
        }
        for (up, pts) in &parts {
            draw_run(mesh, pts, self.direction_color(*up), width);
        }
    }

    fn draw_kagi(&self, p: &Painter, layer: &mut Layer, from: usize, to: usize) {
        let pane = p.clip(&self.layout.pane);
        let to = (to + 1).min(self.bars.len() - 1);
        let lines = kagi_lines(&self.bars[..=to]);
        let pen = |thick: bool| {
            let w = if thick { KAGI_WIDTHS.0 } else { KAGI_WIDTHS.1 };
            ((w * p.s).round().max(1.0), self.direction_color(thick))
        };
        for (i, line) in lines.iter().enumerate().skip(from.saturating_sub(1)) {
            let b = &self.bars[i];
            let x = self.bar_x(p, i);
            let mut vertical = |a: f64, b: f64, thick: bool| {
                let (w, c) = pen(thick);
                let (ya, yb) = (self.price_y(p, a), self.price_y(p, b));
                if ya.is_finite() && yb.is_finite() {
                    let x0 = x - (w / 2.0).floor();
                    Painter::push(layer, &pane, x0, ya, x0 + w, yb, c);
                }
            };
            match line.turn {
                Some(level) => {
                    vertical(b.open, level, line.from);
                    vertical(level, b.close, line.to);
                }
                None => vertical(b.open, b.close, line.to),
            }
            // The shoulder or waist that leads to the next line.
            if i < to {
                let (w, c) = pen(line.to);
                let half = (w / 2.0).floor();
                let y = self.price_y(p, b.close) - half;
                let x1 = self.bar_x(p, i + 1) - half + w;
                if y.is_finite() {
                    Painter::push(layer, &pane, x - half, y, x1, y + w, c);
                }
            }
        }
    }

    /// Column `i` of a point & figure chart: one X or O per box.
    fn draw_column(&self, p: &Painter, layer: &mut Layer, i: usize) {
        let b = &self.bars[i];
        let size = self.displayed.box_sizes.get(i).copied();
        let n = box_count(b, size.unwrap_or(f64::NAN));
        let up = b.close >= b.open;
        let color = self.bar_main_color(i, up);
        if n == 0 {
            // The first column before its first box.
            self.draw_block(p, layer, i, b.open, b.close, color);
            return;
        }
        let height = (self.price.price_to_y(b.open) - self.price.price_to_y(b.close)).abs();
        let cell = self.time.bar_spacing() * 0.9;
        if height / n as f64 - 1.0 < MIN_GLYPH || cell < MIN_GLYPH {
            self.draw_block(p, layer, i, b.open, b.close, color);
            return;
        }
        let pane = p.clip(&self.layout.pane);
        let cx = self.time.index_to_x(i as f64) * p.s;
        let width = (1.5 * p.s).max(1.0);
        let step = (b.close - b.open) / n as f64;
        let y =
            |k: usize| (self.layout.pane.y + self.price.price_to_y(b.open + step * k as f64)) * p.s;
        let mut mesh = Mesh::new(&mut layer.tris, pane);
        for k in 0..n {
            let (ya, yb) = (y(k), y(k + 1));
            let (top, bottom) = (ya.min(yb), ya.max(yb));
            if bottom < pane.y || top > pane.bottom() {
                continue;
            }
            // Boxes are square unless the bars are closer together.
            let hh = (bottom - top) / 2.0 - p.s;
            let hw = (cell * p.s / 2.0).min(hh.max(MIN_GLYPH * p.s / 2.0) * 1.6);
            let cy = (top + bottom) / 2.0;
            if up {
                let r = Rect::new(cx - hw, cy - hh, 2.0 * hw, 2.0 * hh);
                mesh.polyline(&[(r.x, r.y), (r.right(), r.bottom())], &[color], width);
                mesh.polyline(&[(r.x, r.bottom()), (r.right(), r.y)], &[color], width);
            } else {
                let pts: Vec<_> = (0..=O_SEGMENTS + 1)
                    .map(|s| {
                        let a = s as f64 / O_SEGMENTS as f64 * std::f64::consts::TAU;
                        (cx + hw * a.cos(), cy + hh * a.sin())
                    })
                    .collect();
                mesh.polyline(&pts, &vec![color; pts.len()], width);
            }
        }
    }
}

/// Fills between a run of points and the horizontal line at `y`.
fn fill_to(mesh: &mut Mesh, run: &[(f64, f64)], y: f64, c: Color) {
    for w in run.windows(2) {
        mesh.polygon(c, &[w[0], w[1], (w[1].0, y), (w[0].0, y)]);
    }
}

/// Strokes a run; a single point is a short dash.
fn draw_run(mesh: &mut Mesh, pts: &[(f64, f64)], c: Color, width: f64) {
    match pts {
        [] => {}
        [(x, y)] => mesh.rect(c, x - width, y - width / 2.0, x + width, y + width / 2.0),
        _ => mesh.polyline(pts, &vec![c; pts.len()], width),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::Appearance;
    use crate::chart::tests::{HOUR, T0, chart, sample_bars};
    use crate::chart_type::BoxSize;
    use crate::scene::{LAYER_BASE, LAYER_LAST_PRICE, RectPrim, tests::all_inside};
    use crate::theme::{Theme, ThemeKind};

    fn bar(i: i64, open: f64, high: f64, low: f64, close: f64) -> Bar {
        Bar {
            time: T0 + i * HOUR,
            open,
            high,
            low,
            close,
            volume: 0.0,
        }
    }

    /// Two wide candles, up 100..110 and down 110..104, without grid and volume.
    fn two(chart_type: ChartType, look: Appearance) -> Chart {
        let mut c = Chart::new(800.0, 600.0, 1.0);
        c.set_appearance(Appearance {
            grid: false,
            ..look
        });
        c.set_chart_type(chart_type);
        c.set_bars(vec![
            bar(0, 100.0, 112.0, 98.0, 110.0),
            bar(1, 110.0, 111.0, 101.0, 104.0),
        ]);
        c.zoom(800.0, 5.0); // 30 px per bar
        c
    }

    fn rects(c: &Chart, color: Color) -> Vec<RectPrim> {
        let base = &c.scene().layers[LAYER_BASE];
        base.rects
            .iter()
            .filter(|r| r.color == color)
            .copied()
            .collect()
    }

    const RED: Color = Color::hex(0xFF0000);
    const BLUE: Color = Color::hex(0x0000FF);

    #[test]
    fn every_type_draws_inside_the_pane() {
        let size = BoxSize::Atr { length: 5 };
        let types = [
            ChartType::Candles,
            ChartType::HollowCandles,
            ChartType::Bars,
            ChartType::Line,
            ChartType::LineMarkers,
            ChartType::StepLine,
            ChartType::Area,
            ChartType::Baseline { level: 50.0 },
            ChartType::HighLow,
            ChartType::Columns,
            ChartType::HeikinAshi,
            ChartType::Renko { size, wicks: true },
            ChartType::LineBreak { lines: 3 },
            ChartType::Kagi { reversal: size },
            ChartType::PointFigure {
                size: BoxSize::Fixed { value: 1.0 },
                reversal: 3,
            },
        ];
        for t in types {
            for zoom in [0.1, 1.0, 5.0] {
                let mut c = chart(300);
                c.set_appearance(Appearance {
                    grid: false,
                    ..Appearance::default()
                });
                c.set_volume_visible(false);
                c.set_chart_type(t);
                c.zoom(700.0, zoom);
                let scene = c.scene();
                assert!(all_inside(&scene), "{t:?}");
                let base = &scene.layers[LAYER_BASE];
                assert!(base.rects.len() + base.tris.len() > 20, "{t:?} at {zoom}");
            }
            // No bars, and a pane without a size.
            let mut c = Chart::new(300.0, 200.0, 1.0);
            c.set_chart_type(t);
            let _ = c.scene();
            c.set_bars(sample_bars(1));
            let _ = c.scene();
            c.resize(0.0, 0.0, 1.0);
            let _ = c.scene();
        }
    }

    #[test]
    fn candle_parts_have_their_own_colours() {
        let look = Appearance {
            body_up: Some(RED),
            border_up: Some(BLUE),
            wick_up: Some(Color::hex(0x00FF00)),
            ..Appearance::default()
        };
        let c = two(ChartType::Candles, look);
        let y = |p: f64| c.price_to_y(p).round() as f32;
        let (top, bottom) = (y(110.0), y(100.0));
        let body = rects(&c, RED);
        assert_eq!(body.len(), 1);
        assert_eq!(
            (body[0].y, body[0].y + body[0].h),
            (top + 1.0, bottom - 1.0)
        );
        // The outline is one pixel around it.
        let edge = rects(&c, BLUE);
        assert_eq!(edge.len(), 4);
        assert_eq!((edge[0].y, edge[0].h), (top, 1.0));
        assert_eq!(edge[0].x, body[0].x - 1.0);
        assert_eq!(edge[0].w, body[0].w + 2.0);
        let wick = rects(&c, Color::hex(0x00FF00));
        assert_eq!(wick.len(), 1);
        assert_eq!((wick[0].y, wick[0].y + wick[0].h), (y(112.0), y(98.0)));
        // The other candle still has the theme's colour: wick and body.
        assert_eq!(rects(&c, c.theme().down).len(), 2);
    }

    #[test]
    fn switched_off_parts_are_not_drawn() {
        let look = |body, wick, border| Appearance {
            body,
            wick,
            border,
            body_up: Some(RED),
            wick_up: Some(RED),
            border_up: Some(RED),
            ..Appearance::default()
        };
        let n = |b, w, o| rects(&two(ChartType::Candles, look(b, w, o)), RED).len();
        assert_eq!(n(true, true, true), 2);
        assert_eq!(n(true, false, false), 1);
        assert_eq!(n(false, true, false), 1, "the wick alone runs through");
        // An outline: four edges, and the wick only above and below it.
        assert_eq!(n(false, true, true), 6);
        assert_eq!(n(false, false, false), 0);
    }

    #[test]
    fn hollow_candles() {
        // Up from the previous close and above its open: hollow. The second falls: filled.
        let c = two(ChartType::HollowCandles, Appearance::default());
        assert_eq!(rects(&c, c.theme().up).len(), 6);
        assert_eq!(rects(&c, c.theme().down).len(), 2);
        // Closes above its open but below the previous close: hollow in the down colour.
        let mut c = two(ChartType::HollowCandles, Appearance::default());
        c.update_last_bar(bar(1, 102.0, 109.0, 101.0, 108.0));
        assert_eq!(rects(&c, c.theme().down).len(), 6);
    }

    #[test]
    fn bars_blocks_and_columns() {
        let y = |c: &Chart, p: f64| c.price_to_y(p).round() as f32;
        let c = two(ChartType::Bars, Appearance::default());
        let up = rects(&c, c.theme().up);
        assert_eq!(up.len(), 3);
        assert_eq!((up[0].y, up[0].y + up[0].h), (y(&c, 112.0), y(&c, 98.0)));
        assert!(
            up[1].x < up[0].x && up[1].y == y(&c, 100.0),
            "open on the left"
        );
        assert!(
            up[2].x > up[0].x && up[2].y == y(&c, 110.0),
            "close on the right"
        );

        let c = two(ChartType::HighLow, Appearance::default());
        let down = rects(&c, c.theme().down);
        assert_eq!(down.len(), 1);
        assert_eq!(
            (down[0].y, down[0].y + down[0].h),
            (y(&c, 111.0), y(&c, 101.0))
        );

        let c = two(ChartType::Columns, Appearance::default());
        let down = rects(&c, c.theme().down);
        assert_eq!(down.len(), 1);
        assert_eq!(down[0].y, y(&c, 104.0));
        assert_eq!(down[0].y + down[0].h, c.layout().pane.bottom() as f32);
    }

    #[test]
    fn lines_follow_the_closes() {
        let c = two(ChartType::Line, Appearance::default());
        // Auto-scale uses the closes only.
        assert_eq!(c.price_scale().price_range(), (104.0, 110.0));
        let tris = &c.scene().layers[LAYER_BASE].tris;
        assert_eq!(tris.len(), 6, "one segment");
        assert!(tris.iter().all(|v| v.color == c.theme().accent));
        // Centre line through both closes.
        let x = |i| c.time_scale().index_to_x(i) as f32;
        let mid =
            |a: usize, b: usize| ((tris[a].x + tris[b].x) / 2.0, (tris[a].y + tris[b].y) / 2.0);
        let near = |p: (f32, f32), q: (f32, f64)| {
            assert!(
                (p.0 - q.0).abs() < 0.01 && (f64::from(p.1) - q.1).abs() < 0.01,
                "{p:?} {q:?}"
            );
        };
        near(mid(0, 5), (x(0.0), c.price_to_y(110.0)));
        near(mid(1, 2), (x(1.0), c.price_to_y(104.0)));

        // A step line goes sideways first.
        let step = two(ChartType::StepLine, Appearance::default());
        assert!(step.scene().layers[LAYER_BASE].tris.len() > 6);
        // An area adds a translucent fill down to the bottom of the pane.
        let area = two(ChartType::Area, Appearance::default());
        let fill = area.theme().accent.with_alpha(AREA_ALPHA);
        let tris = &area.scene().layers[LAYER_BASE].tris;
        let bottom = area.layout().pane.bottom() as f32;
        assert_eq!(tris.iter().filter(|v| v.color == fill).count(), 6);
        assert!(tris.iter().any(|v| v.color == fill && v.y == bottom));
    }

    #[test]
    fn a_baseline_changes_colour_at_its_level() {
        let c = two(ChartType::Baseline { level: 50.0 }, Appearance::default());
        let level = snap(c.layout().pane.h / 2.0) as f32;
        let tris = &c.scene().layers[LAYER_BASE].tris;
        let fill = |c: Color| c.with_alpha(AREA_ALPHA);
        let above: Vec<_> = tris
            .iter()
            .filter(|v| v.color == fill(c.theme().up))
            .collect();
        let below: Vec<_> = tris
            .iter()
            .filter(|v| v.color == fill(c.theme().down))
            .collect();
        assert!(!above.is_empty() && !below.is_empty());
        assert!(above.iter().all(|v| v.y <= level + 0.01));
        assert!(below.iter().all(|v| v.y >= level - 0.01));
    }

    #[test]
    fn kagi_lines_get_thick_above_the_last_shoulder() {
        let line = |open, close| bar(0, open, 0.0, 0.0, close);
        // Up to 15, down to 12, up to 18 (thick from 15), down to 13 (above the waist 12),
        // up to 16, down to 10 (thin from 13), up to 14, below the shoulder at 16.
        let bars = [
            line(15.0, 10.0),
            line(10.0, 15.0),
            line(15.0, 12.0),
            line(12.0, 18.0),
            line(18.0, 13.0),
            line(13.0, 16.0),
            line(16.0, 10.0),
            line(10.0, 14.0),
        ];
        let got: Vec<_> = kagi_lines(&bars)
            .iter()
            .map(|l| (l.from, l.to, l.turn))
            .collect();
        assert_eq!(
            got,
            [
                (false, false, None),
                (false, false, None),
                (false, false, None),
                (false, true, Some(15.0)),
                (true, true, None),
                (true, true, None),
                (true, false, Some(13.0)),
                (false, false, None),
            ]
        );
    }

    #[test]
    fn point_and_figure_boxes() {
        assert_eq!(box_count(&bar(0, 100.0, 0.0, 0.0, 105.0), 1.0), 5);
        assert_eq!(box_count(&bar(0, 0.3, 0.0, 0.0, 0.0), 0.1), 3);
        assert_eq!(box_count(&bar(0, 5.0, 0.0, 0.0, 5.0), 1.0), 0);
        assert_eq!(box_count(&bar(0, 5.0, 0.0, 0.0, 9.0), f64::NAN), 0);

        let mut c = Chart::new(800.0, 600.0, 1.0);
        c.set_chart_type(ChartType::PointFigure {
            size: BoxSize::Fixed { value: 1.0 },
            reversal: 3,
        });
        // X from 100 to 105, then O from 104 to 102.
        c.set_bars(
            [100.0, 105.0, 102.0, 102.0]
                .iter()
                .enumerate()
                .map(|(i, p)| bar(i as i64, *p, *p, *p, *p))
                .collect(),
        );
        c.zoom(800.0, 5.0);
        let tris = &c.scene().layers[LAYER_BASE].tris;
        let count = |c: Color| tris.iter().filter(|v| v.color == c).count() / 3;
        // Two strokes of two triangles per X; an O has 21 strokes with a join before each
        // but the first.
        assert_eq!(count(c.theme().up), 5 * 2 * 2);
        assert_eq!(count(c.theme().down), 2 * (21 * 2 + 20 * 2));
    }

    #[test]
    fn volume_and_last_price_follow_a_visible_colour() {
        let white = Color::hex(0xFFFFFF);
        let look = Appearance {
            body_up: Some(Color::hex(0x101010)),
            border_up: Some(white),
            ..Appearance::default()
        };
        let mut c = two(ChartType::Candles, look);
        c.set_bars(vec![Bar {
            volume: 5.0,
            ..bar(0, 100.0, 112.0, 98.0, 110.0)
        }]);
        assert_eq!(rects(&c, white.with_alpha(VOLUME_ALPHA)).len(), 1);
        let last = &c.scene().layers[LAYER_LAST_PRICE];
        assert!(last.rects.iter().all(|r| r.color == white));
        assert_eq!(last.texts[0].color, Theme::light().text_primary);
        // A theme change keeps what was picked.
        c.set_theme(ThemeKind::Light);
        assert_eq!(c.theme().candle_up.border, Some(white));
        assert_eq!(c.scene().background, Theme::light().bg_chart);
    }

    #[test]
    fn grid_and_scale_text() {
        let mut c = chart(100);
        let lines = |c: &Chart| rects(c, c.theme().grid).len();
        assert!(lines(&c) > 5);
        c.set_appearance(Appearance {
            grid_color: Some(RED),
            scale_text_color: Some(BLUE),
            ..Appearance::default()
        });
        assert!(rects(&c, RED).len() > 5);
        let scene = c.scene();
        let labels = &scene.layers[crate::scene::LAYER_LABELS].texts;
        assert!(labels.iter().filter(|t| t.color == BLUE).count() > 5);
        c.set_appearance(Appearance {
            grid: false,
            ..Appearance::default()
        });
        assert_eq!(lines(&c), 0);
    }
}
