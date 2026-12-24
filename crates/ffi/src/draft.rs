//! The order ticket's draft on the chart, the same rules as the web app's
//! `apps/web/src/paper/draft.ts`: while a ticket is open, its entry (limit or stop),
//! take profit and stop loss are faint preview trading lines that can be dragged to
//! set the ticket's prices. A market ticket shows its entry at the last price like a
//! position: dragging out of it turns on a take profit or stop loss there. The "×" of
//! a draft take profit or stop loss turns it off. Nothing reaches the server until
//! the ticket is sent.

use candela_chart::{TradeSide as S, TradingLine, TradingLineKind as K};

use crate::chart::TradeLineAction;
use crate::paper::{OrderType, TradeSide};

const DRAFT: &str = "draft:";
const ENTRY: &str = "draft:entry";

/// What the open order ticket shows, as numbers (`None` = empty, invalid or off).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TicketDraft {
    /// `PROVIDER:TICKER`; lines show only on a chart of this symbol.
    pub symbol: String,
    /// Buy or sell.
    pub side: TradeSide,
    /// Order type.
    pub order_type: OrderType,
    /// Quantity (0 when empty).
    pub quantity: f64,
    /// Limit price (limit and stop-limit).
    pub limit: Option<f64>,
    /// Stop price (stop and stop-limit).
    pub stop: Option<f64>,
    /// Take profit, when it is on.
    pub take_profit: Option<f64>,
    /// Stop loss, when it is on.
    pub stop_loss: Option<f64>,
    /// Last price: the market entry and the reference for its P&L.
    pub last: Option<f64>,
}

/// A price of the ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DraftField {
    /// Limit price.
    Limit,
    /// Stop price.
    Stop,
    /// Take profit.
    TakeProfit,
    /// Stop loss.
    StopLoss,
}

/// A change the chart asks the open ticket for.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DraftEdit {
    /// Which price.
    pub field: DraftField,
    /// The new price; `None` turns a take profit or stop loss off.
    pub price: Option<f64>,
}

fn id(field: DraftField) -> &'static str {
    match field {
        DraftField::Limit => "draft:limit",
        DraftField::Stop => "draft:stop",
        DraftField::TakeProfit => "draft:tp",
        DraftField::StopLoss => "draft:sl",
    }
}

fn field_of(line: &str) -> Option<DraftField> {
    [
        DraftField::Limit,
        DraftField::Stop,
        DraftField::TakeProfit,
        DraftField::StopLoss,
    ]
    .into_iter()
    .find(|f| id(*f) == line)
}

fn valid(v: Option<f64>) -> Option<f64> {
    v.filter(|p| p.is_finite() && *p > 0.0)
}

/// Whether a trading line belongs to the ticket's draft.
#[uniffi::export]
pub fn is_draft_line(id: String) -> bool {
    id.starts_with(DRAFT)
}

/// The price the draft would fill around: limit, stop, or the last trade.
pub(crate) fn entry_price(d: &TicketDraft) -> Option<f64> {
    match d.order_type {
        OrderType::Limit | OrderType::StopLimit => valid(d.limit),
        OrderType::Stop => valid(d.stop),
        OrderType::Market => valid(d.last),
    }
}

/// The draft's preview lines on a chart of `symbol`.
pub(crate) fn draft_lines(d: &TicketDraft, symbol: &str) -> Vec<TradingLine> {
    if d.symbol != symbol {
        return Vec::new();
    }
    let qty = if d.quantity.is_finite() && d.quantity > 0.0 {
        d.quantity
    } else {
        0.0
    };
    let (side, exit, name) = match d.side {
        TradeSide::Buy => (S::Buy, S::Sell, "BUY"),
        TradeSide::Sell => (S::Sell, S::Buy, "SELL"),
    };
    let line = |id: &str, kind, side, price, label: Option<String>| TradingLine {
        id: id.to_owned(),
        kind,
        side,
        price,
        qty,
        label,
        pnl: None,
        draggable: true,
        cancellable: false,
        preview: true,
        pnl_from: None,
    };
    let mut lines = Vec::new();
    let mut entry = |field: DraftField, price: Option<f64>, kind: &str| {
        if let Some(p) = valid(price) {
            lines.push(line(
                id(field),
                K::Order,
                side,
                p,
                Some(format!("{name} {kind}")),
            ));
        }
    };
    match d.order_type {
        OrderType::Limit => entry(DraftField::Limit, d.limit, "LMT"),
        OrderType::Stop => entry(DraftField::Stop, d.stop, "STP"),
        OrderType::StopLimit => {
            entry(DraftField::Stop, d.stop, "STP");
            entry(DraftField::Limit, d.limit, "LMT");
        }
        OrderType::Market => {
            // Drawn like a position: dragging out of it previews a TP or SL.
            if let Some(p) = valid(d.last) {
                lines.push(line(
                    ENTRY,
                    K::Position,
                    side,
                    p,
                    Some(format!("{name} MKT")),
                ));
            }
        }
    }
    let from = entry_price(d).filter(|_| qty > 0.0);
    for (field, kind, price) in [
        (DraftField::TakeProfit, K::TakeProfit, d.take_profit),
        (DraftField::StopLoss, K::StopLoss, d.stop_loss),
    ] {
        if let Some(p) = valid(price) {
            let mut l = line(id(field), kind, exit, p, None);
            l.cancellable = true;
            l.pnl_from = from;
            lines.push(l);
        }
    }
    lines
}

/// What a chart action on a draft line asks the ticket to change (`None`: not a
/// draft line, or nothing to change).
#[uniffi::export]
pub fn draft_edit(action: TradeLineAction) -> Option<DraftEdit> {
    match action {
        TradeLineAction::CreateBracket {
            id,
            take_profit,
            price,
        } => (id == ENTRY).then_some(DraftEdit {
            field: if take_profit {
                DraftField::TakeProfit
            } else {
                DraftField::StopLoss
            },
            price: Some(price),
        }),
        TradeLineAction::Move { id, price } => field_of(&id).map(|field| DraftEdit {
            field,
            price: Some(price),
        }),
        // "×" exists only on the take profit and stop loss.
        TradeLineAction::Cancel { id } => field_of(&id)
            .filter(|f| matches!(f, DraftField::TakeProfit | DraftField::StopLoss))
            .map(|field| DraftEdit { field, price: None }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(order_type: OrderType) -> TicketDraft {
        TicketDraft {
            symbol: "BINANCE:ETHUSDT".into(),
            side: TradeSide::Buy,
            order_type,
            quantity: 2.0,
            limit: Some(1500.0),
            stop: Some(1600.0),
            take_profit: Some(1550.0),
            stop_loss: Some(1480.0),
            last: Some(1544.0),
        }
    }

    #[test]
    fn a_limit_draft_shows_entry_and_exits_with_pnl_from_the_entry() {
        let lines = draft_lines(&draft(OrderType::Limit), "BINANCE:ETHUSDT");
        let ids: Vec<_> = lines.iter().map(|l| l.id.as_str()).collect();
        assert_eq!(ids, ["draft:limit", "draft:tp", "draft:sl"]);
        assert!(lines.iter().all(|l| l.preview && l.draggable));
        assert_eq!(lines[0].label.as_deref(), Some("BUY LMT"));
        assert!(!lines[0].cancellable, "the entry has no ×");
        assert_eq!(lines[1].side, S::Sell, "a buy exits by selling");
        assert_eq!(lines[1].pnl_from, Some(1500.0));
        assert_eq!(lines[1].pnl_at(1550.0), Some(100.0));
        assert_eq!(lines[2].pnl_at(1480.0), Some(-40.0));
        assert!(draft_lines(&draft(OrderType::Limit), "BINANCE:BTCUSDT").is_empty());
    }

    #[test]
    fn market_entries_are_positions_at_the_last_price() {
        let mut d = draft(OrderType::Market);
        d.take_profit = None;
        d.stop_loss = None;
        let lines = draft_lines(&d, "BINANCE:ETHUSDT");
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].kind, K::Position);
        assert_eq!(lines[0].price, 1544.0);
        assert_eq!(lines[0].label.as_deref(), Some("BUY MKT"));
        let sl = draft_edit(TradeLineAction::CreateBracket {
            id: ENTRY.into(),
            take_profit: false,
            price: 1530.0,
        });
        assert_eq!(
            sl,
            Some(DraftEdit {
                field: DraftField::StopLoss,
                price: Some(1530.0)
            })
        );
        d.last = None;
        assert!(
            draft_lines(&d, "BINANCE:ETHUSDT").is_empty(),
            "no price yet"
        );
    }

    #[test]
    fn stop_limits_have_two_entries_and_no_quantity_means_no_pnl() {
        let mut d = draft(OrderType::StopLimit);
        d.quantity = 0.0;
        let lines = draft_lines(&d, "BINANCE:ETHUSDT");
        assert_eq!(lines[0].id, "draft:stop");
        assert_eq!(lines[1].id, "draft:limit");
        assert_eq!(lines[2].pnl_from, None);
    }

    #[test]
    fn edits_from_line_actions() {
        let mv = |id: &str| {
            draft_edit(TradeLineAction::Move {
                id: id.into(),
                price: 7.0,
            })
        };
        assert_eq!(mv("draft:limit").map(|e| e.field), Some(DraftField::Limit));
        assert_eq!(
            mv("draft:tp").map(|e| e.field),
            Some(DraftField::TakeProfit)
        );
        assert_eq!(mv("ord:5"), None, "not a draft line");
        let cancel = |id: &str| draft_edit(TradeLineAction::Cancel { id: id.into() });
        assert_eq!(
            cancel("draft:sl"),
            Some(DraftEdit {
                field: DraftField::StopLoss,
                price: None
            })
        );
        assert_eq!(cancel("draft:limit"), None);
        assert!(is_draft_line("draft:tp".into()) && !is_draft_line("pos:X".into()));
        // a bracket dragged out of a real position is not the ticket's
        let real = draft_edit(TradeLineAction::CreateBracket {
            id: "pos:X".into(),
            take_profit: true,
            price: 1.0,
        });
        assert_eq!(real, None);
    }
}
