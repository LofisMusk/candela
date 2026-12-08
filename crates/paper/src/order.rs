//! Orders, order requests and symbol specs.

use std::fmt;

use candela_model::{Symbol, TimestampMs};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

/// Engine-assigned order id, unique within one account and never reused
/// (not even after a reset).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OrderId(pub u64);

impl fmt::Display for OrderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// Engine-assigned fill id, unique within one account and never reused. The
/// journal references fills by `(account, fill id)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FillId(pub u64);

/// Order direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Buy (long, or cover a short).
    Buy,
    /// Sell (short, or close a long).
    Sell,
}

impl Side {
    /// `+1` for buy, `-1` for sell.
    pub fn sign(self) -> Decimal {
        match self {
            Side::Buy => Decimal::ONE,
            Side::Sell => Decimal::NEGATIVE_ONE,
        }
    }

    /// The other side.
    pub fn opposite(self) -> Side {
        match self {
            Side::Buy => Side::Sell,
            Side::Sell => Side::Buy,
        }
    }
}

/// Order type and its prices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OrderKind {
    /// Fill at the next price the engine sees.
    Market,
    /// Fill at `limit_price` or better.
    Limit {
        /// Limit price.
        limit_price: Decimal,
    },
    /// Becomes a market order once the price trades through `stop_price`.
    Stop {
        /// Trigger price.
        stop_price: Decimal,
    },
    /// Becomes a limit order at `limit_price` once the price trades through `stop_price`.
    StopLimit {
        /// Trigger price.
        stop_price: Decimal,
        /// Limit price after the trigger.
        limit_price: Decimal,
    },
}

impl OrderKind {
    /// The limit price, if the type has one.
    pub fn limit_price(&self) -> Option<Decimal> {
        match *self {
            OrderKind::Limit { limit_price } | OrderKind::StopLimit { limit_price, .. } => {
                Some(limit_price)
            }
            _ => None,
        }
    }

    /// The stop price, if the type has one.
    pub fn stop_price(&self) -> Option<Decimal> {
        match *self {
            OrderKind::Stop { stop_price } | OrderKind::StopLimit { stop_price, .. } => {
                Some(stop_price)
            }
            _ => None,
        }
    }
}

/// How long an order stays active.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeInForce {
    /// Good till cancelled.
    #[default]
    Gtc,
    /// Cancelled when the host calls [`crate::Engine::expire_day_orders`] at
    /// the end of the symbol's session (the engine does not know sessions).
    Day,
}

/// Take-profit / stop-loss prices attached to an entry order.
///
/// When the entry fills, the engine places a reduce-only limit (take profit)
/// and a reduce-only stop (stop loss) on the other side for the filled
/// quantity, linked as an OCO pair. Further partial fills of the entry grow
/// both legs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bracket {
    /// Take-profit limit price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take_profit: Option<Decimal>,
    /// Stop-loss stop price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_loss: Option<Decimal>,
}

/// Which bracket leg an order is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BracketLeg {
    /// Take-profit limit.
    TakeProfit,
    /// Stop-loss stop.
    StopLoss,
}

/// A request to place an order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderRequest {
    /// Symbol to trade.
    pub symbol: Symbol,
    /// Direction.
    pub side: Side,
    /// Quantity in units (shares, coins or contracts), `> 0`.
    pub quantity: Decimal,
    /// Type and prices. Prices are rounded to the symbol's tick size.
    pub kind: OrderKind,
    /// Time in force.
    #[serde(default)]
    pub time_in_force: TimeInForce,
    /// Only ever reduce the position: fills are clipped to the opposite
    /// position size, and the order is cancelled when the position is flat.
    #[serde(default)]
    pub reduce_only: bool,
    /// Optional take-profit / stop-loss.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bracket: Option<Bracket>,
    /// Free-form label (e.g. a Pine strategy order id), copied to bracket legs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}

impl OrderRequest {
    fn new(symbol: Symbol, side: Side, quantity: Decimal, kind: OrderKind) -> Self {
        Self {
            symbol,
            side,
            quantity,
            kind,
            time_in_force: TimeInForce::Gtc,
            reduce_only: false,
            bracket: None,
            tag: None,
        }
    }

    /// A GTC market order.
    pub fn market(symbol: Symbol, side: Side, quantity: Decimal) -> Self {
        Self::new(symbol, side, quantity, OrderKind::Market)
    }

    /// A GTC limit order.
    pub fn limit(symbol: Symbol, side: Side, quantity: Decimal, limit_price: Decimal) -> Self {
        Self::new(symbol, side, quantity, OrderKind::Limit { limit_price })
    }

    /// A GTC stop order.
    pub fn stop(symbol: Symbol, side: Side, quantity: Decimal, stop_price: Decimal) -> Self {
        Self::new(symbol, side, quantity, OrderKind::Stop { stop_price })
    }

    /// A GTC stop-limit order.
    pub fn stop_limit(
        symbol: Symbol,
        side: Side,
        quantity: Decimal,
        stop_price: Decimal,
        limit_price: Decimal,
    ) -> Self {
        Self::new(
            symbol,
            side,
            quantity,
            OrderKind::StopLimit {
                stop_price,
                limit_price,
            },
        )
    }

    /// Attaches take-profit and/or stop-loss prices.
    pub fn with_bracket(
        mut self,
        take_profit: Option<Decimal>,
        stop_loss: Option<Decimal>,
    ) -> Self {
        self.bracket = Some(Bracket {
            take_profit,
            stop_loss,
        });
        self
    }

    /// Marks the order reduce-only.
    pub fn reduce_only(mut self) -> Self {
        self.reduce_only = true;
        self
    }

    /// Sets time in force to [`TimeInForce::Day`].
    pub fn day(mut self) -> Self {
        self.time_in_force = TimeInForce::Day;
        self
    }

    /// Sets the tag.
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tag = Some(tag.into());
        self
    }
}

/// Changes to an open order. `None` keeps the current value.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderModify {
    /// New total quantity (must exceed the filled quantity).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantity: Option<Decimal>,
    /// New limit price (limit and stop-limit orders).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_price: Option<Decimal>,
    /// New stop price (stop orders and untriggered stop-limit orders).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_price: Option<Decimal>,
}

/// An open order as held by the engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    /// Order id.
    pub id: OrderId,
    /// Symbol.
    pub symbol: Symbol,
    /// Direction.
    pub side: Side,
    /// Total quantity.
    pub quantity: Decimal,
    /// Quantity filled so far.
    pub filled_quantity: Decimal,
    /// Sum of `quantity * price * multiplier` over fills so far.
    pub filled_notional: Decimal,
    /// Commission charged so far.
    pub commission: Decimal,
    /// Type and prices.
    pub kind: OrderKind,
    /// Whether a stop-limit's stop has been hit (it now rests as a limit).
    pub triggered: bool,
    /// Time in force.
    pub time_in_force: TimeInForce,
    /// Reduce-only flag.
    pub reduce_only: bool,
    /// Bracket to attach on fills (entry orders only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bracket: Option<Bracket>,
    /// Label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// For bracket legs: the entry order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<OrderId>,
    /// For bracket legs: which leg.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leg: Option<BracketLeg>,
    /// OCO group (the id of the group's first order, or of the bracket's entry).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oco_group: Option<OrderId>,
    /// Time the order was accepted.
    pub created_at: TimestampMs,
}

impl Order {
    /// Quantity still to fill.
    pub fn remaining(&self) -> Decimal {
        self.quantity - self.filled_quantity
    }

    /// Price at which the order becomes executable while the price moves
    /// towards it, or `None` for market orders.
    pub(crate) fn trigger_level(&self) -> Option<Decimal> {
        match self.kind {
            OrderKind::Market => None,
            OrderKind::Limit { limit_price } => Some(limit_price),
            OrderKind::Stop { stop_price } => Some(stop_price),
            OrderKind::StopLimit {
                stop_price,
                limit_price,
            } => Some(if self.triggered {
                limit_price
            } else {
                stop_price
            }),
        }
    }

    /// Whether the order acts (fills or triggers) at `price`.
    pub(crate) fn actionable_at(&self, price: Decimal) -> bool {
        let limit = |l: Decimal| match self.side {
            Side::Buy => price <= l,
            Side::Sell => price >= l,
        };
        let stop = |s: Decimal| match self.side {
            Side::Buy => price >= s,
            Side::Sell => price <= s,
        };
        match self.kind {
            OrderKind::Market => true,
            OrderKind::Limit { limit_price } => limit(limit_price),
            OrderKind::Stop { stop_price } => stop(stop_price),
            OrderKind::StopLimit {
                stop_price,
                limit_price,
            } => {
                if self.triggered {
                    limit(limit_price)
                } else {
                    stop(stop_price)
                }
            }
        }
    }
}

/// Per-symbol trading parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolSpec {
    /// Minimum price increment. Data and order prices are rounded to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick_size: Option<Decimal>,
    /// Contract multiplier (value of one unit per point), e.g. `50` for ES futures.
    #[serde(default = "multiplier_one")]
    pub multiplier: Decimal,
}

fn multiplier_one() -> Decimal {
    Decimal::ONE
}

impl Default for SymbolSpec {
    fn default() -> Self {
        Self {
            tick_size: None,
            multiplier: Decimal::ONE,
        }
    }
}

impl SymbolSpec {
    /// A spec with a tick size and multiplier 1.
    pub fn with_tick(tick_size: Decimal) -> Self {
        Self {
            tick_size: Some(tick_size),
            multiplier: Decimal::ONE,
        }
    }
}
