//! Journal entries written on the order ticket.
//!
//! `POST /paper/accounts/{id}/orders` may carry a `journal` note. The server
//! creates the entry with the order (account, symbol, side) and remembers the
//! order's id in `order_ids`; bracket legs the order creates later join it, and
//! every fill of those orders is appended to `fill_ids` as it happens, whether or
//! not an app is open. So the entry follows the trade on every device.

use candela_paper::{Event, EventRecord, Order, Side};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{MAX_NOTES_CHARS, MAX_TITLE_CHARS};
use crate::error::{ApiError, ApiResult, FieldError};

/// A journal note for a new order: the server makes a journal entry of it and
/// adds the order's fills (and its take profit's and stop loss's) to the entry.
#[derive(Debug, Clone, Default, Deserialize, Serialize, ToSchema)]
#[schema(as = PaperOrderJournal)]
pub struct OrderNote {
    /// 1–200 characters. Default: side, quantity and ticker, e.g. `Buy 0.5 BTCUSDT`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Markdown, up to 50 000 characters.
    #[serde(default)]
    pub notes: String,
}

/// Checks a note before the order is placed, so a bad note places nothing.
pub(crate) fn check(note: &OrderNote) -> ApiResult<()> {
    let mut errors = Vec::new();
    if let Some(title) = &note.title {
        let n = title.trim().chars().count();
        if n == 0 || n > MAX_TITLE_CHARS {
            errors.push(FieldError {
                field: "journal.title",
                message: format!("must be 1–{MAX_TITLE_CHARS} characters"),
            });
        }
    }
    if note.notes.chars().count() > MAX_NOTES_CHARS {
        errors.push(FieldError {
            field: "journal.notes",
            message: format!("at most {MAX_NOTES_CHARS} characters"),
        });
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(ApiError::Validation(errors))
    }
}

/// The title of an entry without one: `Buy 0.5 BTCUSDT`.
pub(crate) fn default_title(order: &Order) -> String {
    let side = match order.side {
        Side::Buy => "Buy",
        Side::Sell => "Sell",
    };
    let ticker = order.symbol.ticker();
    format!("{side} {} {ticker}", order.quantity.normalize())
}

/// The trade's direction: a buy opens or adds to a long, unless it only
/// reduces (then it covers a short), and the other way round for sells.
pub(crate) fn trade_side(order: &Order) -> &'static str {
    match (order.side, order.reduce_only) {
        (Side::Buy, false) | (Side::Sell, true) => "long",
        (Side::Sell, false) | (Side::Buy, true) => "short",
    }
}

/// Creates the entry of a placed order.
pub(crate) async fn create(
    db: &PgPool,
    user: Uuid,
    account: Uuid,
    order: &Order,
    note: OrderNote,
) -> ApiResult<Uuid> {
    let title = note
        .title
        .map(|t| t.trim().to_owned())
        .unwrap_or_else(|| default_title(order));
    let order_id = i64::try_from(order.id.0).map_err(ApiError::internal)?;
    let id = sqlx::query_scalar!(
        "INSERT INTO journal_entries (user_id, account_id, symbol, side, title, notes, order_ids)
         VALUES ($1, $2, $3, $4, $5, $6, ARRAY[$7::bigint])
         RETURNING id",
        user,
        account,
        order.symbol.to_string(),
        trade_side(order),
        title,
        note.notes,
        order_id,
    )
    .fetch_one(db)
    .await?;
    Ok(id)
}

/// What committed events of `account` add to journal entries: a bracket leg of
/// a journaled order joins its entry, a fill of a journaled order is appended.
/// Ids already there are not added again.
pub(crate) async fn follow(db: &PgPool, account: Uuid, events: &[EventRecord]) -> ApiResult<()> {
    for record in events {
        match &record.event {
            Event::OrderAccepted { order } => {
                let Some(parent) = order.parent else { continue };
                let (leg, parent) = (id(order.id.0)?, id(parent.0)?);
                sqlx::query!(
                    "UPDATE journal_entries SET order_ids = array_append(order_ids, $3)
                     WHERE account_id = $1 AND $2 = ANY(order_ids) AND NOT $3 = ANY(order_ids)",
                    account,
                    parent,
                    leg,
                )
                .execute(db)
                .await?;
            }
            Event::Filled { fill } => {
                let Some(order) = fill.order_id else { continue };
                let (order, fill) = (id(order.0)?, id(fill.id.0)?);
                sqlx::query!(
                    "UPDATE journal_entries
                     SET fill_ids = array_append(fill_ids, $3), updated_at = now()
                     WHERE account_id = $1 AND $2 = ANY(order_ids) AND NOT $3 = ANY(fill_ids)
                       AND cardinality(fill_ids) < $4",
                    account,
                    order,
                    fill,
                    super::MAX_FILLS as i32,
                )
                .execute(db)
                .await?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn id(v: u64) -> ApiResult<i64> {
    i64::try_from(v).map_err(ApiError::internal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_paper::{AccountConfig, Engine, OrderRequest};
    use rust_decimal::Decimal;
    use rust_decimal_macros::dec;

    fn order(side: Side, qty: Decimal, reduce_only: bool) -> Order {
        let sym = "BINANCE:BTCUSDT".parse().unwrap();
        let mut e = Engine::new(AccountConfig::new("USD", dec!(1000)), 0).unwrap();
        let id = e
            .place_order(OrderRequest::market(sym, side, qty), 1)
            .unwrap();
        let mut order = e.account().order(id).unwrap().clone();
        order.reduce_only = reduce_only;
        order
    }

    #[test]
    fn titles_and_sides_follow_the_order() {
        let buy = order(Side::Buy, dec!(0.50), false);
        assert_eq!(default_title(&buy), "Buy 0.5 BTCUSDT");
        assert_eq!(trade_side(&buy), "long");
        assert_eq!(trade_side(&order(Side::Sell, dec!(1), false)), "short");
        assert_eq!(trade_side(&order(Side::Sell, dec!(1), true)), "long");
        assert_eq!(trade_side(&order(Side::Buy, dec!(1), true)), "short");
    }

    #[test]
    fn notes_are_checked_before_the_order() {
        assert!(check(&OrderNote::default()).is_ok());
        let blank = OrderNote {
            title: Some("  ".into()),
            notes: String::new(),
        };
        assert!(check(&blank).is_err());
        let long = OrderNote {
            title: None,
            notes: "x".repeat(MAX_NOTES_CHARS + 1),
        };
        assert!(check(&long).is_err());
    }
}
