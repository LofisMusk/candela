//! Error types.

use rust_decimal::Decimal;

use crate::order::OrderId;

/// Errors returned by engine commands.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// The account configuration is invalid.
    #[error("invalid account configuration: {0}")]
    InvalidConfig(String),
    /// A quantity is zero, negative or above [`crate::MAX_QUANTITY`].
    #[error("invalid quantity {0}")]
    InvalidQuantity(Decimal),
    /// A price is not finite, not positive or above [`crate::MAX_PRICE`].
    #[error("invalid price {0}")]
    InvalidPrice(String),
    /// A bar's OHLC values are inconsistent (e.g. `low > open`).
    #[error("invalid bar: {0}")]
    InvalidBar(String),
    /// A deposit or withdrawal amount is zero, negative or above [`crate::MAX_AMOUNT`].
    #[error("invalid amount {0}")]
    InvalidAmount(Decimal),
    /// No open order with this id.
    #[error("unknown order {0}")]
    UnknownOrder(OrderId),
    /// The modification does not apply to this order.
    #[error("invalid modification: {0}")]
    InvalidModify(String),
    /// Take-profit or stop-loss prices are on the wrong side.
    #[error("invalid bracket: {0}")]
    InvalidBracket(String),
    /// A reduce-only order needs an open position on the other side.
    #[error("reduce-only order without an opposite position")]
    ReduceOnlyWithoutPosition,
    /// A withdrawal exceeds the free margin.
    #[error("insufficient funds")]
    InsufficientFunds,

    /// The order could not fill now: equity would not cover the initial margin.
    #[error(
        "not enough margin: the order needs {:.2} of margin, the account would have {:.2} of equity",
        needed,
        equity
    )]
    InsufficientMargin {
        /// Initial margin of the positions after the fill.
        needed: Decimal,
        /// Equity after the fill (commission paid).
        equity: Decimal,
    },
    /// The symbol spec cannot change while the symbol has a position or open orders.
    #[error("symbol {0} has an open position or open orders")]
    SymbolInUse(String),
    /// Applying an event to the ledger failed (corrupt or foreign event log).
    #[error(transparent)]
    Replay(#[from] ReplayError),
}

/// Errors raised while folding an event log into an [`crate::Account`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReplayError {
    /// The log is empty.
    #[error("event log is empty")]
    Empty,
    /// The first event is not `account_opened`.
    #[error("event log does not start with account_opened")]
    NotOpened,
    /// `account_opened` appears after the first event.
    #[error("account_opened after the first event")]
    AlreadyOpened,
    /// Sequence numbers are not consecutive.
    #[error("event out of sequence: expected {expected}, got {got}")]
    OutOfSequence {
        /// Expected sequence number.
        expected: u64,
        /// Sequence number found.
        got: u64,
    },
    /// The event refers to an order that is not open.
    #[error("event refers to unknown order {0}")]
    UnknownOrder(OrderId),
    /// An order id is accepted twice.
    #[error("order {0} accepted twice")]
    DuplicateOrder(OrderId),
}
