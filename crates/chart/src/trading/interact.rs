//! Pointer handling for trading lines. `input.rs` routes a press on the price pane here
//! unless a drawing tool is engaged; see the module docs for the routing rules.

use super::geom::TradingHit;
use super::{BracketKind, Op, Pending, TradeSide, TradingLineEvent, TradingLineKind};
use crate::chart::Chart;
use crate::input::{Cursor, PointerEvent, PointerKind, TOUCH_SLOP};

/// How far (logical px) a mouse must move before a press becomes a drag.
const MOUSE_SLOP: f64 = 3.0;

fn slop(kind: PointerKind) -> f64 {
    if kind == PointerKind::Touch {
        TOUCH_SLOP
    } else {
        MOUSE_SLOP
    }
}

impl Chart {
    /// Starts the interaction for line `i` hit at `part`.
    fn trading_start(&mut self, i: usize, part: TradingHit, ev: &PointerEvent) {
        // Touching another line puts a move that waits for "✓" back; dragging the waiting
        // line again changes its new price.
        let l = &self.trading.lines[i];
        let again = part != TradingHit::Cancel
            && l.draggable
            && l.kind != TradingLineKind::Position
            && self
                .trading
                .pending
                .as_ref()
                .is_some_and(|p| p.id == l.id && p.bracket.is_none());
        if !again {
            self.trading.pending = None;
        }
        let (shown, _) = self.shown_price(l);
        let l = &self.trading.lines[i];
        self.trading.op = match part {
            TradingHit::Cancel => Op::CancelPress {
                id: l.id.clone(),
                touch: ev.kind == PointerKind::Touch,
            },
            _ if l.draggable && l.kind == TradingLineKind::Position => Op::Bracket {
                id: l.id.clone(),
                start_y: ev.y,
                price: l.price,
                kind: None,
                moved: false,
            },
            _ if l.draggable => Op::Drag {
                id: l.id.clone(),
                orig: shown,
                price: shown,
                start_y: ev.y,
                moved: false,
            },
            _ => Op::Swallow,
        };
        self.dirty = true;
    }

    /// Primary mouse/pen press on the price pane. Returns `true` if a trading line took it.
    pub(crate) fn trading_pointer_down(&mut self, ev: &PointerEvent) -> bool {
        if self.pending_press(ev, false) {
            return true;
        }
        let Some((i, part)) = self.hit_trading(ev.x, ev.y, false) else {
            return false;
        };
        self.trading_start(i, part, ev);
        true
    }

    /// Single touch on the price pane. Cancel buttons and labels react at once (returns
    /// `true`); a bare draggable line is remembered and dragged after a long press
    /// ([`Chart::trading_long_press`]), so a swipe across it still pans.
    pub(crate) fn trading_touch_down(&mut self, ev: &PointerEvent) -> bool {
        self.trading.touch_pending = None;
        if self.pending_press(ev, true) {
            return true;
        }
        match self.hit_trading(ev.x, ev.y, true) {
            Some((i, TradingHit::Line)) => {
                self.trading.touch_pending = Some(self.trading.lines[i].id.clone());
                false
            }
            Some((i, part)) => {
                self.trading_start(i, part, ev);
                true
            }
            None => false,
        }
    }

    /// A press on the "✓" or "×" of the move that waits for confirmation.
    fn pending_press(&mut self, ev: &PointerEvent, touch: bool) -> bool {
        let Some(confirm) = self.hit_pending(ev.x, ev.y, touch) else {
            return false;
        };
        self.trading.op = Op::PendingPress { confirm, touch };
        self.dirty = true;
        true
    }

    /// Whether a touch is waiting on a line (a long press drags it).
    pub(crate) fn trading_touch_pending(&self) -> bool {
        self.trading.touch_pending.is_some()
    }

    /// A long press on a remembered line starts dragging it.
    pub(crate) fn trading_long_press(&mut self, ev: &PointerEvent) -> bool {
        let Some(id) = self.trading.touch_pending.take() else {
            return false;
        };
        let Some(i) = self.trading.index_of(&id) else {
            return false;
        };
        self.trading_start(i, TradingHit::Line, ev);
        // The finger has not moved: the drag starts now, without a slop.
        match &mut self.trading.op {
            Op::Drag { moved, .. } | Op::Bracket { moved, .. } => *moved = true,
            _ => {}
        }
        true
    }

    /// The touch became a pan or a tap: forget the remembered line.
    pub(crate) fn trading_touch_cleared(&mut self) {
        self.trading.touch_pending = None;
    }

    /// Pointer moved during a trading interaction.
    pub(crate) fn trading_pointer_move(&mut self, ev: &PointerEvent) {
        let s = slop(ev.kind);
        let (target, is_bracket) = match &self.trading.op {
            Op::Drag {
                orig,
                start_y,
                moved,
                ..
            } => {
                if !*moved && (ev.y - start_y).abs() < s {
                    return;
                }
                (self.d_y(*orig) + (ev.y - start_y), false)
            }
            Op::Bracket { start_y, moved, .. } => {
                if !*moved && (ev.y - start_y).abs() < s {
                    return;
                }
                (ev.y, true)
            }
            _ => return,
        };
        let Some(price) = self.snapped_price(target) else {
            return;
        };
        let bracket_kind = if is_bracket {
            let Op::Bracket { id, .. } = &self.trading.op else {
                return;
            };
            self.trading
                .index_of(id)
                .map(|i| &self.trading.lines[i])
                .and_then(|pos| {
                    let above = price > pos.price;
                    if price == pos.price {
                        None
                    } else if above == (pos.side == TradeSide::Buy) {
                        Some(BracketKind::TakeProfit)
                    } else {
                        Some(BracketKind::StopLoss)
                    }
                })
        } else {
            None
        };
        match &mut self.trading.op {
            Op::Drag {
                price: p, moved, ..
            } => {
                *p = price;
                *moved = true;
            }
            Op::Bracket {
                price: p,
                kind,
                moved,
                ..
            } => {
                *p = price;
                *kind = bracket_kind;
                *moved = true;
            }
            _ => {}
        }
        self.dirty = true;
    }

    /// Pointer released: reports the move, cancel or bracket.
    pub(crate) fn trading_pointer_up(&mut self, ev: &PointerEvent) {
        match std::mem::take(&mut self.trading.op) {
            Op::CancelPress { id, touch } => {
                if let Some((i, TradingHit::Cancel)) = self.hit_trading(ev.x, ev.y, touch)
                    && self.trading.lines[i].id == id
                {
                    self.trading.events.push(TradingLineEvent::Cancel { id });
                }
            }
            Op::PendingPress { confirm, touch } => {
                if self.hit_pending(ev.x, ev.y, touch) == Some(confirm) {
                    if confirm {
                        self.confirm_pending_trading_line();
                    } else {
                        self.revert_pending_trading_line();
                    }
                }
            }
            Op::Drag {
                id,
                orig,
                price,
                moved: true,
                ..
            } if price != orig && self.waits_for_confirm(&id) => {
                // Back at the host's price: nothing waits any more.
                let home = self
                    .trading
                    .index_of(&id)
                    .map(|i| self.trading.lines[i].price);
                self.trading.pending = (home.is_some() && home != Some(price)).then_some(Pending {
                    id,
                    price,
                    bracket: None,
                });
            }
            Op::Bracket {
                id,
                price,
                kind: Some(kind),
                moved: true,
                ..
            } if self.trading.index_of(&id).is_some() && self.waits_for_confirm(&id) => {
                self.trading.pending = Some(Pending {
                    id,
                    price,
                    bracket: Some(kind),
                });
            }
            Op::Drag {
                id,
                orig,
                price,
                moved: true,
                ..
            } if price != orig => {
                // Shown at the new price until the host sets the lines again.
                if let Some(i) = self.trading.index_of(&id) {
                    self.trading.lines[i].price = price;
                    self.trading
                        .events
                        .push(TradingLineEvent::Move { id, price });
                }
            }
            Op::Bracket {
                id,
                price,
                kind: Some(kind),
                moved: true,
                ..
            } if self.trading.index_of(&id).is_some() => {
                self.trading
                    .events
                    .push(TradingLineEvent::CreateBracket { id, kind, price });
            }
            _ => {}
        }
        self.relayout();
    }

    /// Whether a move of line `id` waits for "✓" (preview lines never do).
    fn waits_for_confirm(&self, id: &str) -> bool {
        self.trading.confirm
            && self
                .trading
                .index_of(id)
                .is_some_and(|i| !self.trading.lines[i].preview)
    }

    /// The contact was cancelled by the system: nothing is reported.
    pub(crate) fn trading_pointer_cancel(&mut self) {
        self.trading.op = Op::Idle;
        self.trading.touch_pending = None;
        self.dirty = true;
    }

    /// Cursor while a trading interaction is in progress.
    pub(crate) fn trading_op_cursor(&self) -> Option<Cursor> {
        match self.trading.op {
            Op::Drag { .. } | Op::Bracket { .. } => Some(Cursor::NsResize),
            Op::CancelPress { .. } | Op::PendingPress { .. } => Some(Cursor::Pointer),
            Op::Idle | Op::Swallow => None,
        }
    }

    /// Cursor over a trading line: `pointer` on a cancel button, `ns-resize` on a
    /// draggable line or its label, `default` on a passive label.
    pub(crate) fn trading_cursor(&self, x: f64, y: f64) -> Option<Cursor> {
        if self.hit_pending(x, y, false).is_some() {
            return Some(Cursor::Pointer);
        }
        let (i, part) = self.hit_trading(x, y, false)?;
        Some(match part {
            TradingHit::Cancel => Cursor::Pointer,
            _ if self.trading.lines[i].draggable => Cursor::NsResize,
            _ => Cursor::Default,
        })
    }
}
