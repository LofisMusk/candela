//! Layout and hit-testing of trading lines and trade markers, in logical pixels (no GPU).

use super::{BracketKind, Op, TradeSide, TradingLine, TradingLineKind};
use crate::chart::Chart;
use crate::layout::{Rect, text_width};
use crate::theme::Color;
use crate::ticks::format_fixed;

/// Opacity of preview lines (the order ticket's draft lines).
pub const PREVIEW_ALPHA: f32 = 0.6;
/// Height of a line's label block (logical px).
pub const LABEL_HEIGHT: f64 = 20.0;
/// Distance of the label block from the pane's left edge.
pub const LABEL_INSET: f64 = 8.0;
/// Horizontal padding inside a label segment.
pub const SEGMENT_PADDING: f64 = 6.0;
/// Font size of label blocks.
pub const LABEL_FONT_SIZE: f64 = 11.0;
/// Side of the square a finger can hit a cancel button in (44 CSS px, the platforms'
/// minimum touch target); labels are as tall on touch.
pub const CANCEL_HIT_TOUCH: f64 = 44.0;
/// Half the height of the band around a line that a mouse grabs.
pub const LINE_HIT_MOUSE: f64 = 4.0;
/// Half the height of the band around a line that a finger grabs.
pub const LINE_HIT_TOUCH: f64 = 12.0;
/// Marker labels are shown only from this bar spacing (logical px) up.
pub const MARKER_TEXT_MIN_SPACING: f64 = 6.0;
/// Gap between a bar's high/low and its marker.
pub const MARKER_GAP: f64 = 4.0;
/// Font size of marker labels.
pub const MARKER_FONT_SIZE: f64 = 11.0;
/// Height of one marker text line.
pub const MARKER_LINE_HEIGHT: f64 = 13.0;
/// Smallest and largest arrow width.
const MARKER_SIZE: (f64, f64) = (6.0, 12.0);
/// Minimum horizontal gap between two marker labels.
const MARKER_TEXT_GAP: f64 = 4.0;

/// Rounds `price` to the nearest multiple of `tick`, without binary noise (`0.1 + 0.2`
/// snaps to `0.3`). Ticks that are not positive and finite leave the price unchanged.
pub fn snap_to_tick(price: f64, tick: f64) -> f64 {
    if !(tick.is_finite() && tick > 0.0 && price.is_finite()) {
        return price;
    }
    let snapped = (price / tick).round() * tick;
    // Decimals of the tick (up to 12), to strip floating point noise.
    let mut decimals = 0;
    while decimals < 12 {
        let scaled = tick * 10f64.powi(decimals);
        if (scaled - scaled.round()).abs() < 1e-9 * scaled.max(1.0) {
            break;
        }
        decimals += 1;
    }
    let f = 10f64.powi(decimals);
    (snapped * f).round() / f
}

/// Quantity without trailing zeros (`0.5`, `1200`, `0.00012`).
pub(crate) fn format_qty(q: f64) -> String {
    let s = format!("{:.8}", q.abs());
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() { "0".into() } else { s.into() }
}

/// A connecting line: entry point, exit point (logical px) and whether it made a profit.
pub(crate) type Connector = ((f64, f64), (f64, f64), bool);

/// What part of a trading line is under a point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TradingHit {
    /// The "×" of a cancellable label.
    Cancel,
    /// The label block.
    Label,
    /// The line itself (draggable lines only).
    Line,
}

/// One segment of a label block.
#[derive(Debug, Clone, PartialEq)]
pub struct LabelSegment {
    /// Where it is.
    pub rect: Rect,
    /// Its text.
    pub text: String,
    /// Background filled with the line colour (else the chart background).
    pub filled: bool,
    /// Text colour.
    pub text_color: Color,
}

/// Where a trading line and its labels are drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct TradingLineGeom {
    /// Index into [`Chart::trading_lines`]; `None` for a bracket preview.
    pub index: Option<usize>,
    /// Line id (the position's id for a bracket preview).
    pub id: String,
    /// Price drawn (the preview price while dragging).
    pub price: f64,
    /// Y of the line.
    pub y: f64,
    /// Line and label colour.
    pub color: Color,
    /// Pending orders are dashed.
    pub dashed: bool,
    /// The whole label block.
    pub label: Rect,
    /// Its segments, left to right (type, quantity, P&L, dragged price).
    pub segments: Vec<LabelSegment>,
    /// The cancel button at the right end of the block.
    pub cancel: Option<Rect>,
    /// Text of the price label on the axis.
    pub axis_label: String,
}

/// Where a trade marker is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkerGeom {
    /// Index into [`Chart::trade_markers`].
    pub index: usize,
    /// X of the bar centre.
    pub x: f64,
    /// Y of the arrow tip (pointing at the bar).
    pub tip_y: f64,
    /// Arrow points up (buy, below the bar) or down (sell, above).
    pub up: bool,
    /// Arrow width (its height is 80 % of it).
    pub size: f64,
    /// Colour.
    pub color: Color,
    /// Label and quantity lines; `None` when collapsed.
    pub text: Option<(String, String)>,
    /// Y of the first text line's centre.
    pub text_y: f64,
}

impl Chart {
    pub(crate) fn side_color(&self, side: TradeSide) -> Color {
        match side {
            TradeSide::Buy => self.theme.accent,
            TradeSide::Sell => self.theme.down,
        }
    }

    pub(crate) fn line_color(&self, kind: TradingLineKind, side: TradeSide) -> Color {
        match kind {
            TradingLineKind::TakeProfit => self.theme.up,
            TradingLineKind::StopLoss => self.theme.down,
            TradingLineKind::Position | TradingLineKind::Order => self.side_color(side),
        }
    }

    /// The price a line is drawn at: its own, or the preview of a drag in progress.
    fn shown_price(&self, l: &TradingLine) -> (f64, bool) {
        match &self.trading.op {
            Op::Drag {
                id, price, moved, ..
            } if *id == l.id && *moved => (*price, true),
            _ => (l.price, false),
        }
    }

    /// Lays out one line (or preview) at `price`; `None` when it is outside the pane.
    #[allow(clippy::too_many_arguments)]
    fn line_geom(
        &self,
        index: Option<usize>,
        id: &str,
        kind: TradingLineKind,
        color: Color,
        price: f64,
        texts: [Option<(String, Color, bool)>; 4],
        cancel: bool,
    ) -> Option<TradingLineGeom> {
        let pane = self.layout.pane;
        let y = self.d_y(price);
        if !(y.is_finite() && y >= pane.y && y <= pane.bottom()) || pane.w <= 0.0 {
            return None;
        }
        let top = y - LABEL_HEIGHT / 2.0;
        let mut x = pane.x + LABEL_INSET;
        let mut segments = Vec::new();
        for (text, text_color, filled) in texts.into_iter().flatten() {
            let w = (text_width(&text, LABEL_FONT_SIZE) + 2.0 * SEGMENT_PADDING).ceil();
            segments.push(LabelSegment {
                rect: Rect::new(x, top, w, LABEL_HEIGHT),
                text,
                filled,
                text_color,
            });
            x += w;
        }
        let cancel = cancel.then(|| {
            let r = Rect::new(x, top, LABEL_HEIGHT, LABEL_HEIGHT);
            x += LABEL_HEIGHT;
            r
        });
        let start = pane.x + LABEL_INSET;
        Some(TradingLineGeom {
            index,
            id: id.to_owned(),
            price,
            y,
            color,
            dashed: kind.is_pending(),
            label: Rect::new(start, top, x - start, LABEL_HEIGHT),
            segments,
            cancel,
            axis_label: self.format_axis_price(price),
        })
    }

    /// Layout of every visible trading line, in drawing order, followed by the bracket
    /// preview while one is dragged out of a position.
    pub fn trading_line_layout(&self) -> Vec<TradingLineGeom> {
        let theme = &self.theme;
        let mut out = Vec::new();
        for (i, l) in self.trading.lines.iter().enumerate() {
            let (price, dragging) = self.shown_price(l);
            let mut color = self.line_color(l.kind, l.side);
            if l.preview {
                color = color.with_alpha(PREVIEW_ALPHA);
            }
            let type_text = l.label.clone().unwrap_or_else(|| {
                match (l.kind, l.side) {
                    (TradingLineKind::Position, TradeSide::Buy) => "LONG",
                    (TradingLineKind::Position, TradeSide::Sell) => "SHORT",
                    (TradingLineKind::Order, TradeSide::Buy) => "BUY",
                    (TradingLineKind::Order, TradeSide::Sell) => "SELL",
                    (TradingLineKind::TakeProfit, _) => "TP",
                    (TradingLineKind::StopLoss, _) => "SL",
                }
                .to_owned()
            });
            let pnl = l.pnl_at(price).filter(|p| p.is_finite()).map(|p| {
                let sign = if p > 0.0 { "+" } else { "" };
                let c = if p >= 0.0 { theme.up } else { theme.down };
                (format!("{sign}{}", format_fixed(p, 2)), c, false)
            });
            let texts = [
                Some((type_text, theme.label_text, true)),
                Some((format_qty(l.qty), theme.text_primary, false)),
                pnl,
                dragging.then(|| (self.format_price(price), theme.text_primary, false)),
            ];
            if let Some(g) =
                self.line_geom(Some(i), &l.id, l.kind, color, price, texts, l.cancellable)
            {
                out.push(g);
            }
        }
        if let Op::Bracket {
            id,
            price,
            kind: Some(kind),
            moved: true,
            ..
        } = &self.trading.op
            && let Some(pos) = self.trading.index_of(id).map(|i| &self.trading.lines[i])
        {
            let (lk, text) = match kind {
                BracketKind::TakeProfit => (TradingLineKind::TakeProfit, "TP"),
                BracketKind::StopLoss => (TradingLineKind::StopLoss, "SL"),
            };
            let color = self.line_color(lk, pos.side);
            let texts = [
                Some((text.to_owned(), theme.label_text, true)),
                Some((format_qty(pos.qty), theme.text_primary, false)),
                Some((self.format_price(*price), theme.text_primary, false)),
                None,
            ];
            if let Some(g) = self.line_geom(None, id, lk, color, *price, texts, false) {
                out.push(g);
            }
        }
        out
    }

    /// The interactive part of a trading line under (x, y): cancel buttons first, then
    /// label blocks, then draggable lines, each top-most (last drawn) first. On touch the
    /// cancel button and labels are 44 px tall and the line band is wider.
    pub(crate) fn hit_trading(&self, x: f64, y: f64, touch: bool) -> Option<(usize, TradingHit)> {
        let pane = self.layout.pane;
        if !pane.contains(x, y) {
            return None;
        }
        let geoms: Vec<TradingLineGeom> = self
            .trading_line_layout()
            .into_iter()
            .filter(|g| g.index.is_some())
            .collect();
        let grow = |r: Rect, min_w: f64| {
            if !touch {
                return r;
            }
            let (w, h) = (r.w.max(min_w), r.h.max(CANCEL_HIT_TOUCH));
            Rect::new(r.x - (w - r.w) / 2.0, r.y - (h - r.h) / 2.0, w, h)
        };
        let hit = |r: &Rect| x >= r.x && x <= r.right() && y >= r.y && y <= r.bottom();
        for g in geoms.iter().rev() {
            if let Some(c) = g.cancel
                && hit(&grow(c, CANCEL_HIT_TOUCH))
            {
                return Some((g.index?, TradingHit::Cancel));
            }
        }
        for g in geoms.iter().rev() {
            if hit(&grow(g.label, 0.0)) {
                return Some((g.index?, TradingHit::Label));
            }
        }
        let tol = if touch {
            LINE_HIT_TOUCH
        } else {
            LINE_HIT_MOUSE
        };
        for g in geoms.iter().rev() {
            let i = g.index?;
            if self.trading.lines[i].draggable && (y - g.y).abs() <= tol {
                return Some((i, TradingHit::Line));
            }
        }
        None
    }

    /// The price under `y`, snapped to the tick size.
    pub(crate) fn snapped_price(&self, y: f64) -> Option<f64> {
        let p = snap_to_tick(self.d_price(y), self.tick_size());
        let log = self.price.mode() == crate::price_scale::PriceScaleMode::Logarithmic;
        (p.is_finite() && (!log || p > 0.0)).then_some(p)
    }

    /// Layout of the trade markers on the visible bars (empty while drawings are hidden).
    pub fn trade_marker_layout(&self) -> Vec<MarkerGeom> {
        let st = &self.trading;
        let mut out = Vec::new();
        let Some((from, to)) = self.time.visible_range() else {
            return out;
        };
        if self.drawings_hidden() || st.markers.is_empty() {
            return out;
        }
        let spacing = self.time.bar_spacing();
        let size = (spacing * 0.8).clamp(MARKER_SIZE.0, MARKER_SIZE.1);
        let arrow_h = size * 0.8;
        let with_text = spacing >= MARKER_TEXT_MIN_SPACING;
        let step = if with_text {
            arrow_h + 2.0 * MARKER_LINE_HEIGHT + 4.0
        } else {
            arrow_h + 2.0
        };
        // (bar, side) -> markers stacked so far; (side, level) -> right edge of the last text.
        let mut stack: std::collections::HashMap<(usize, bool), usize> = Default::default();
        let mut right: std::collections::HashMap<(bool, usize), f64> = Default::default();
        for (k, m) in st.markers.iter().enumerate() {
            let Some(fi) = self.marker_index(m.time) else {
                continue;
            };
            if fi < from as f64 || fi > to as f64 {
                continue;
            }
            let bi = fi as usize;
            let bar = &self.bars[bi];
            let up = m.side == TradeSide::Buy;
            let level = stack.entry((bi, up)).or_insert(0);
            let lvl = *level;
            *level += 1;
            let x = self.layout.pane.x + self.time.index_to_x(fi);
            let offset = MARKER_GAP + lvl as f64 * step;
            let anchor = if up { bar.low } else { bar.high };
            let anchor = if anchor.is_finite() { anchor } else { m.price };
            let tip_y = if up {
                self.d_y(anchor) + offset
            } else {
                self.d_y(anchor) - offset
            };
            let text_y = if up {
                tip_y + arrow_h + 2.0 + MARKER_LINE_HEIGHT / 2.0
            } else {
                tip_y - arrow_h - 2.0 - MARKER_LINE_HEIGHT * 1.5
            };
            let qty = if m.qty.is_finite() && m.qty > 0.0 {
                format!("{}{}", if up { "+" } else { "-" }, format_qty(m.qty))
            } else {
                String::new()
            };
            let text = with_text
                .then(|| {
                    let w = text_width(&m.label, MARKER_FONT_SIZE)
                        .max(text_width(&qty, MARKER_FONT_SIZE));
                    let last = right.entry((up, lvl)).or_insert(f64::NEG_INFINITY);
                    if x - w / 2.0 < *last + MARKER_TEXT_GAP {
                        return None;
                    }
                    *last = x + w / 2.0;
                    Some((m.label.clone(), qty))
                })
                .flatten();
            out.push(MarkerGeom {
                index: k,
                x,
                tip_y,
                up,
                size,
                color: self.side_color(m.side),
                text,
                text_y,
            });
        }
        out
    }

    /// Entry and exit points of the connecting lines, and whether the trade was profitable.
    pub(crate) fn marker_connectors(&self) -> Vec<Connector> {
        let st = &self.trading;
        if !st.connectors || self.drawings_hidden() {
            return Vec::new();
        }
        let point = |i: usize| {
            let m = &st.markers[i];
            Some((self.d_x(m.time)?, self.d_y(m.price)))
        };
        st.pairs
            .iter()
            .filter_map(|&(a, b)| {
                let (ea, eb) = (&st.markers[a], &st.markers[b]);
                let dir = if ea.side == TradeSide::Buy { 1.0 } else { -1.0 };
                Some((point(a)?, point(b)?, (eb.price - ea.price) * dir >= 0.0))
            })
            .collect()
    }
}
