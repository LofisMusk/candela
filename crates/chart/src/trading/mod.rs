//! Trading overlays: order and position lines for paper trading, and strategy trade
//! markers.
//!
//! **Lines** ([`TradingLine`]) are set by the host ([`Chart::set_trading_lines`]) from its
//! account state: positions, pending orders and their take-profit/stop-loss legs. Each is
//! drawn across the price pane (dashed for pending orders) with a compact label block at
//! the left (side/type, quantity, P&L for positions, a cancel button) and a price label on
//! the axis. The chart never talks to a server: user actions become
//! [`TradingLineEvent`]s, collected by [`Chart::take_trading_line_events`]:
//!
//! - dragging a draggable order/TP/SL line (or its label) moves it, snapped to the tick
//!   size ([`Chart::set_tick_size`]), and reports [`TradingLineEvent::Move`];
//! - the "×" of a cancellable label reports [`TradingLineEvent::Cancel`];
//! - dragging a draggable *position* (line or label) up or down previews a take-profit or
//!   stop-loss and reports [`TradingLineEvent::CreateBracket`] on release.
//!
//! The host confirms by calling [`Chart::set_trading_lines`] again; whatever it sets wins,
//! so a move it does not confirm snaps back on the next set.
//!
//! With [`Chart::set_confirm_line_moves`] (phones, where a slip of the finger moves a
//! line) a released move or bracket is not reported at once: the line waits at its new
//! price with a "✓" and a "×" in its label ([`Chart::pending_trading_line`]). "✓" reports
//! it, "×" (or `Esc`, or touching another line) puts it back. Preview lines never wait.
//!
//! Routing (see `input.rs`): an active drawing tool, a drawing being created or `Shift`
//! (measure) go to the drawings first; otherwise a trading line or label under the pointer
//! wins over drawings and panning. On touch, labels and cancel buttons react directly
//! (44 px targets) while the bare line needs a long press, so swipes across it still pan.
//!
//! **Markers** ([`TradeMarker`], from the strategy report's fills) are arrows below
//! (buy) or above (sell) their bar with the label and quantity, collapsed to bare arrows
//! when the bars get too narrow, plus optional thin lines from each entry to the exit that
//! closed it. They follow "hide all drawings".

mod geom;
mod interact;
mod paint;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;

use candela_model::TimestampMs;
use serde::{Deserialize, Serialize};

pub use geom::{
    AxisLabelBlock, AxisLabelRow, CANCEL_HIT_TOUCH, LABEL_HEIGHT, LINE_HIT_MOUSE, LINE_HIT_TOUCH,
    MARKER_TEXT_MIN_SPACING, MarkerGeom, PREVIEW_ALPHA, TradingHit, TradingLineGeom, snap_to_tick,
};

use crate::chart::Chart;

/// What a trading line stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TradingLineKind {
    /// An open position at its average entry price (solid line).
    Position,
    /// A pending entry order (dashed).
    Order,
    /// A take-profit leg (dashed).
    TakeProfit,
    /// A stop-loss leg (dashed).
    StopLoss,
}

impl TradingLineKind {
    /// Pending orders are drawn dashed, positions solid.
    pub fn is_pending(self) -> bool {
        self != TradingLineKind::Position
    }
}

/// Buy or sell (a long or short position).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TradeSide {
    /// Buy, or a long position.
    Buy,
    /// Sell, or a short position.
    Sell,
}

/// Which bracket leg a drag from a position creates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BracketKind {
    /// Take profit (above a long, below a short).
    TakeProfit,
    /// Stop loss (below a long, above a short).
    StopLoss,
}

/// A position or order line set by the host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradingLine {
    /// Host id, echoed back in events (an order id, or a position key).
    pub id: String,
    /// Position, order or bracket leg.
    pub kind: TradingLineKind,
    /// Side of the order, or direction of the position.
    pub side: TradeSide,
    /// Price of the line (average price of a position).
    pub price: f64,
    /// Quantity shown in the label.
    pub qty: f64,
    /// Replaces the default type text (`BUY`, `SELL`, `LONG`, `SHORT`, `TP`, `SL`), e.g.
    /// `BUY LMT`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Unrealised P&L in the account currency (positions).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pnl: Option<f64>,
    /// Orders and legs: the line can be dragged to a new price. Positions: dragging them
    /// creates a take-profit or stop-loss (the position itself never moves).
    #[serde(default)]
    pub draggable: bool,
    /// The label shows a "×" (cancel an order, close a position).
    #[serde(default)]
    pub cancellable: bool,
    /// A line the host has not placed yet (e.g. the order ticket's draft entry, take
    /// profit and stop loss): drawn fainter, otherwise it behaves like any other line.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub preview: bool,
    /// Reference (entry) price for a P&L computed by the chart from the line's shown
    /// price, also while it is dragged: `(price - pnl_from) * qty`, negated for a buy
    /// line (a buy closes a short). Ignored when `pnl` is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pnl_from: Option<f64>,
}

impl TradingLine {
    /// The P&L shown in the label when the line is drawn at `price`: `pnl` if set, else
    /// the one computed from `pnl_from`.
    pub fn pnl_at(&self, price: f64) -> Option<f64> {
        if let Some(p) = self.pnl {
            return Some(p);
        }
        let from = self.pnl_from?;
        let dir = match self.side {
            TradeSide::Sell => 1.0,
            TradeSide::Buy => -1.0,
        };
        Some((price - from) * self.qty * dir)
    }
}

/// A user action on a trading line, for the host to carry out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TradingLineEvent {
    /// The line was dragged to `price` (snapped to the tick size).
    Move {
        /// Line id.
        id: String,
        /// New price.
        price: f64,
    },
    /// The "×" was clicked.
    Cancel {
        /// Line id.
        id: String,
    },
    /// A take-profit or stop-loss was dragged out of position `id`.
    CreateBracket {
        /// Position line id.
        id: String,
        /// Which leg.
        kind: BracketKind,
        /// Its price (snapped to the tick size).
        price: f64,
    },
}

/// Whether a fill opened or closed exposure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MarkerKind {
    /// An entry.
    Entry,
    /// An exit.
    Exit,
}

/// A strategy fill drawn on its bar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeMarker {
    /// Bar time of the fill (UTC ms).
    pub time: TimestampMs,
    /// Fill price (used by the connecting lines).
    pub price: f64,
    /// Buy (arrow below the bar) or sell (arrow above).
    pub side: TradeSide,
    /// Entry or exit.
    pub kind: MarkerKind,
    /// Text next to the arrow (the order id or comment).
    #[serde(default)]
    pub label: String,
    /// Filled quantity (shown with a sign; `0` hides it).
    #[serde(default)]
    pub qty: f64,
}

/// A move or bracket the user released but has not confirmed yet
/// ([`Chart::set_confirm_line_moves`]).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Pending {
    /// The moved line, or the position the bracket comes from.
    pub(crate) id: String,
    /// The new price.
    pub(crate) price: f64,
    /// `Some` for a bracket dragged out of a position.
    pub(crate) bracket: Option<BracketKind>,
}

/// The pointer interaction in progress.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) enum Op {
    #[default]
    Idle,
    /// Pressed a cancel button; fires if released over it.
    CancelPress { id: String, touch: bool },
    /// Moving a line; `price` is the snapped preview.
    Drag {
        id: String,
        orig: f64,
        price: f64,
        start_y: f64,
        moved: bool,
    },
    /// Dragging a bracket out of a position.
    Bracket {
        id: String,
        start_y: f64,
        price: f64,
        kind: Option<BracketKind>,
        moved: bool,
    },
    /// Pressed the "✓" (`confirm`) or "×" of the pending line; acts if released over it.
    PendingPress { confirm: bool, touch: bool },
    /// A press on a passive label: nothing happens, but the chart does not pan.
    Swallow,
}

/// Trading overlay state kept by a chart.
#[derive(Debug, Clone)]
pub(crate) struct TradingState {
    pub(crate) lines: Vec<TradingLine>,
    pub(crate) op: Op,
    pub(crate) events: Vec<TradingLineEvent>,
    /// Touch down on a bare line: a long press starts a drag.
    pub(crate) touch_pending: Option<String>,
    /// Tick size set by the host.
    pub(crate) tick_size: Option<f64>,
    /// `syminfo.mintick` from the script context, if one was set.
    pub(crate) context_tick: Option<f64>,
    /// Markers sorted by time.
    pub(crate) markers: Vec<TradeMarker>,
    /// Entry/exit marker index pairs for the connecting lines.
    pub(crate) pairs: Vec<(usize, usize)>,
    pub(crate) connectors: bool,
    /// Released moves wait for "✓" ([`Chart::set_confirm_line_moves`]).
    pub(crate) confirm: bool,
    /// The move waiting for "✓".
    pub(crate) pending: Option<Pending>,
}

impl Default for TradingState {
    fn default() -> Self {
        Self {
            lines: Vec::new(),
            op: Op::Idle,
            events: Vec::new(),
            touch_pending: None,
            tick_size: None,
            context_tick: None,
            markers: Vec::new(),
            pairs: Vec::new(),
            connectors: true,
            confirm: false,
            pending: None,
        }
    }
}

impl TradingState {
    pub(crate) fn index_of(&self, id: &str) -> Option<usize> {
        self.lines.iter().position(|l| l.id == id)
    }
}

/// Pairs entries with the exits that closed them, first in first out. A fill on the side
/// opposite to the open lots closes them (oldest first) up to its quantity; any rest opens
/// a new lot (a reversal). A fill without a quantity closes one whole lot, or opens a lot
/// of one unit. An exit with nothing open is ignored. `markers` must be sorted by time.
pub(crate) fn pair_markers(markers: &[TradeMarker]) -> Vec<(usize, usize)> {
    const EPS: f64 = 1e-12;
    let mut open: VecDeque<(usize, f64)> = VecDeque::new();
    let mut open_side = TradeSide::Buy;
    let mut pairs = Vec::new();
    for (i, m) in markers.iter().enumerate() {
        let qty = (m.qty.is_finite() && m.qty > 0.0).then_some(m.qty);
        if !open.is_empty() && open_side != m.side {
            let mut rest = qty;
            while let Some(front) = open.front_mut() {
                pairs.push((front.0, i));
                let Some(r) = rest else {
                    open.pop_front();
                    break;
                };
                let take = front.1.min(r);
                front.1 -= take;
                if front.1 <= EPS {
                    open.pop_front();
                }
                rest = Some(r - take);
                if r - take <= EPS {
                    break;
                }
            }
            match rest {
                Some(r) if r > EPS && open.is_empty() => {
                    open_side = m.side;
                    open.push_back((i, r));
                }
                _ => {}
            }
        } else if open.is_empty() && m.kind == MarkerKind::Exit {
            continue;
        } else {
            open_side = m.side;
            open.push_back((i, qty.unwrap_or(1.0)));
        }
    }
    pairs
}

impl Chart {
    /// Replaces the trading lines. Lines whose price is not finite are ignored. A drag in
    /// progress continues on the line with the same id (and ends if it is gone).
    pub fn set_trading_lines(&mut self, lines: Vec<TradingLine>) {
        let st = &mut self.trading;
        st.lines = lines.into_iter().filter(|l| l.price.is_finite()).collect();
        if let Some(id) = st.touch_pending.as_deref()
            && st.index_of(id).is_none()
        {
            st.touch_pending = None;
        }
        if let Some(p) = &st.pending
            && st.index_of(&p.id).is_none()
        {
            st.pending = None;
        }
        let gone = match &st.op {
            Op::CancelPress { id, .. } | Op::Drag { id, .. } | Op::Bracket { id, .. } => {
                st.index_of(id).is_none()
            }
            Op::PendingPress { .. } => st.pending.is_none(),
            Op::Idle | Op::Swallow => false,
        };
        if gone {
            st.op = Op::Swallow;
        }
        self.relayout();
    }

    /// The trading lines as last set (a moved line keeps its new price until the next set).
    pub fn trading_lines(&self) -> &[TradingLine] {
        &self.trading.lines
    }

    /// User actions since the last call (take semantics), oldest first.
    pub fn take_trading_line_events(&mut self) -> Vec<TradingLineEvent> {
        std::mem::take(&mut self.trading.events)
    }

    /// The instrument's tick size; dragged lines snap to it. `None` falls back to
    /// `syminfo.mintick` from [`Chart::set_script_context`], then to the price precision.
    pub fn set_tick_size(&mut self, tick: Option<f64>) {
        self.trading.tick_size = tick.filter(|t| t.is_finite() && *t > 0.0);
    }

    /// The tick size used for snapping.
    pub fn tick_size(&self) -> f64 {
        let st = &self.trading;
        st.tick_size.or(st.context_tick).unwrap_or_else(|| {
            let decimals = self.price_precision.unwrap_or_else(|| {
                crate::ticks::auto_decimals(self.source.last().map_or(1.0, |b| b.close))
            });
            10f64.powi(-(decimals.min(12) as i32))
        })
    }

    /// The trading line (id) under (x, y), e.g. for a context menu.
    pub fn trading_line_at(&self, x: f64, y: f64) -> Option<&str> {
        let (i, _) = self.hit_trading(x, y, false)?;
        Some(self.trading.lines[i].id.as_str())
    }

    /// Ends a line drag or bracket preview without reporting it (what `Esc` does), else
    /// puts a move that waits for "✓" back. Returns whether there was one.
    pub fn cancel_trading_interaction(&mut self) -> bool {
        let active = !matches!(self.trading.op, Op::Idle | Op::Swallow);
        if active {
            self.trading.op = Op::Swallow;
            self.dirty = true;
            return true;
        }
        self.revert_pending_trading_line()
    }

    /// Released moves and brackets wait in place with a "✓" and a "×" until the user
    /// confirms them, instead of being reported at once (off by default). Turning it off
    /// puts a waiting one back.
    pub fn set_confirm_line_moves(&mut self, on: bool) {
        self.trading.confirm = on;
        if !on {
            self.revert_pending_trading_line();
        }
    }

    /// Whether released moves wait for "✓".
    pub fn confirm_line_moves(&self) -> bool {
        self.trading.confirm
    }

    /// The line (or the position of a bracket) whose move waits for "✓", and its new price.
    pub fn pending_trading_line(&self) -> Option<(&str, f64)> {
        self.trading
            .pending
            .as_ref()
            .map(|p| (p.id.as_str(), p.price))
    }

    /// Reports the waiting move, as "✓" does. Returns whether there was one.
    pub fn confirm_pending_trading_line(&mut self) -> bool {
        let Some(p) = self.trading.pending.take() else {
            return false;
        };
        let Some(i) = self.trading.index_of(&p.id) else {
            return false;
        };
        let event = match p.bracket {
            Some(kind) => TradingLineEvent::CreateBracket {
                id: p.id,
                kind,
                price: p.price,
            },
            None => {
                // Shown at the new price until the host sets the lines again.
                self.trading.lines[i].price = p.price;
                TradingLineEvent::Move {
                    id: p.id,
                    price: p.price,
                }
            }
        };
        self.trading.events.push(event);
        self.relayout();
        true
    }

    /// Puts the waiting move back, as "×" does. Returns whether there was one.
    pub fn revert_pending_trading_line(&mut self) -> bool {
        let had = self.trading.pending.take().is_some();
        if had {
            self.relayout();
        }
        had
    }

    /// Replaces the strategy trade markers (sorted by time; non-finite prices ignored).
    pub fn set_trade_markers(&mut self, mut markers: Vec<TradeMarker>) {
        markers.retain(|m| m.price.is_finite());
        markers.sort_by_key(|m| m.time);
        self.trading.pairs = pair_markers(&markers);
        self.trading.markers = markers;
        self.dirty = true;
    }

    /// Removes all trade markers.
    pub fn clear_trade_markers(&mut self) {
        self.set_trade_markers(Vec::new());
    }

    /// The trade markers, sorted by time.
    pub fn trade_markers(&self) -> &[TradeMarker] {
        &self.trading.markers
    }

    /// Shows or hides the thin lines from each entry marker to its exit (on by default).
    pub fn set_trade_marker_connectors(&mut self, on: bool) {
        self.trading.connectors = on;
        self.dirty = true;
    }

    /// Whether the connecting lines are shown.
    pub fn trade_marker_connectors(&self) -> bool {
        self.trading.connectors
    }
}
