//! The event log: everything that changes an account is an event.

use candela_model::{Symbol, TimestampMs};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::config::AccountConfig;
use crate::order::{FillId, Order, OrderId, OrderKind, Side, SymbolSpec};

/// One entry of an account's event log. `seq` starts at 1 and has no gaps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventRecord {
    /// Sequence number within the account.
    pub seq: u64,
    /// Event time, UTC ms (the command time, or the bar/tick time for fills).
    pub time: TimestampMs,
    /// The event.
    pub event: Event,
}

/// Why an order was cancelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CancelReason {
    /// Cancelled by the user.
    User,
    /// Another order of its OCO group filled.
    Oco,
    /// A day order expired.
    Expired,
    /// A fill would have left equity below the used margin.
    InsufficientMargin,
    /// A fill would have opened a short position and shorts are disabled.
    ShortingDisabled,
    /// A reduce-only order whose position is flat.
    PositionClosed,
    /// The account was liquidated.
    Liquidation,
}

/// An execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fill {
    /// Fill id (referenced by journal entries).
    pub id: FillId,
    /// The order, or `None` for liquidation fills.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_id: Option<OrderId>,
    /// Symbol.
    pub symbol: Symbol,
    /// Direction.
    pub side: Side,
    /// Quantity filled.
    pub quantity: Decimal,
    /// Execution price (after slippage).
    pub price: Decimal,
    /// Commission charged by this fill.
    pub commission: Decimal,
    /// P&L realized by this fill (before commission).
    pub realized_pnl: Decimal,
    /// Signed position quantity after the fill.
    pub position_after: Decimal,
    /// Whether this fill closed a position during a liquidation.
    #[serde(default)]
    pub liquidation: bool,
    /// Whether this fill was read from another platform's trading history
    /// ([`crate::import`]) instead of being executed here.
    #[serde(default, skip_serializing_if = "is_false")]
    pub imported: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Something that happened to an account. The ledger is `fold(apply, events)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// First event of every log.
    AccountOpened {
        /// Initial configuration.
        config: AccountConfig,
    },
    /// The configuration changed (`starting_balance` only matters for resets).
    ConfigChanged {
        /// New configuration.
        config: AccountConfig,
    },
    /// Positions and orders were dropped and the balance set to `starting_balance`.
    AccountReset {
        /// New balance.
        starting_balance: Decimal,
    },
    /// Deposit (positive) or withdrawal (negative).
    BalanceAdjusted {
        /// Signed amount.
        amount: Decimal,
        /// Optional note.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    /// Tick size and multiplier for a symbol.
    SymbolRegistered {
        /// Symbol.
        symbol: Symbol,
        /// Spec.
        spec: SymbolSpec,
    },
    /// An order was accepted (user order or bracket leg).
    OrderAccepted {
        /// The order as accepted.
        order: Order,
    },
    /// An open order changed quantity and/or prices.
    OrderModified {
        /// Order.
        order_id: OrderId,
        /// New total quantity.
        quantity: Decimal,
        /// New type and prices.
        kind: OrderKind,
    },
    /// A stop-limit's stop was hit; it now rests as a limit.
    OrderTriggered {
        /// Order.
        order_id: OrderId,
    },
    /// An open order was removed without (further) fills.
    OrderCancelled {
        /// Order.
        order_id: OrderId,
        /// Reason.
        reason: CancelReason,
    },
    /// An execution.
    Filled {
        /// The fill.
        fill: Fill,
    },
    /// Equity fell to or below the maintenance margin. Followed by cancels of
    /// every open order and liquidation fills of every position.
    Liquidated {
        /// Symbol whose price triggered the liquidation.
        symbol: Symbol,
        /// That symbol's price at liquidation.
        price: Decimal,
        /// Equity at that price, before closing.
        equity: Decimal,
        /// Margin used at that price.
        margin_used: Decimal,
        /// Maintenance margin at that price.
        maintenance_margin: Decimal,
    },
}
