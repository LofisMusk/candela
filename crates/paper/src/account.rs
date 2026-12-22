//! The ledger: account state as a fold over the event log.

use std::collections::BTreeMap;

use candela_model::{Symbol, TimestampMs};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::config::AccountConfig;
use crate::error::ReplayError;
use crate::event::{Event, EventRecord, Fill};
use crate::order::{Order, OrderId, SymbolSpec};
use crate::position::{Position, fill_effect};

/// Lifetime totals since opening or the last reset.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountStats {
    /// Sum of realized P&L (before commission).
    pub realized_pnl: Decimal,
    /// Sum of commissions.
    pub commission: Decimal,
    /// Deposits minus withdrawals.
    pub net_deposits: Decimal,
    /// Number of fills.
    pub fills: u64,
    /// Number of liquidations.
    pub liquidations: u64,
}

/// Ledger state of one paper account. Only changes through [`Account::apply`],
/// so `Account::from_events(log)` always reproduces the live state.
///
/// Market prices are not part of the ledger: valuation functions take the
/// current marks (last prices per symbol) as an argument.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    config: AccountConfig,
    /// Cash balance: deposits + realized P&L - commission.
    balance: Decimal,
    positions: BTreeMap<String, Position>,
    orders: BTreeMap<OrderId, Order>,
    specs: BTreeMap<String, SymbolSpec>,
    stats: AccountStats,
    next_order_id: u64,
    next_fill_id: u64,
    last_seq: u64,
    last_time: TimestampMs,
}

/// Valuation of an account at given marks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSummary {
    /// Account currency.
    pub currency: String,
    /// Cash balance.
    pub balance: Decimal,
    /// Sum of unrealized P&L.
    pub unrealized_pnl: Decimal,
    /// Balance + unrealized P&L.
    pub equity: Decimal,
    /// Initial margin of open positions at the marks (notional / leverage).
    pub margin_used: Decimal,
    /// Margin used x maintenance fraction; liquidation when equity is at or below it.
    pub maintenance_margin: Decimal,
    /// Equity - margin used.
    pub free_margin: Decimal,
    /// Equity / margin used (`2` = 200 %), `None` without positions.
    pub margin_level: Option<Decimal>,
    /// Lifetime totals.
    pub stats: AccountStats,
}

/// A position valued at a mark.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PositionView {
    /// The position.
    pub position: Position,
    /// Mark used (the last price, or the average price if none is known).
    pub mark_price: Decimal,
    /// Unrealized P&L at the mark.
    pub unrealized_pnl: Decimal,
    /// Absolute notional at the mark.
    pub notional: Decimal,
    /// Initial margin at the mark.
    pub margin: Decimal,
}

fn mark_of(k: &str, p: &Position, marks: &BTreeMap<String, Decimal>) -> Decimal {
    marks.get(k).copied().unwrap_or(p.average_price)
}

pub(crate) fn key(symbol: &Symbol) -> String {
    symbol.to_string()
}

impl Account {
    fn opened(config: AccountConfig, record: &EventRecord) -> Self {
        Self {
            balance: config.starting_balance,
            config,
            positions: BTreeMap::new(),
            orders: BTreeMap::new(),
            specs: BTreeMap::new(),
            stats: AccountStats::default(),
            next_order_id: 1,
            next_fill_id: 1,
            last_seq: record.seq,
            last_time: record.time,
        }
    }

    /// Rebuilds an account from its complete event log.
    pub fn from_events(events: &[EventRecord]) -> Result<Self, ReplayError> {
        let (first, rest) = events.split_first().ok_or(ReplayError::Empty)?;
        let Event::AccountOpened { config } = &first.event else {
            return Err(ReplayError::NotOpened);
        };
        if first.seq != 1 {
            return Err(ReplayError::OutOfSequence {
                expected: 1,
                got: first.seq,
            });
        }
        let mut account = Self::opened(config.clone(), first);
        for record in rest {
            account.apply(record)?;
        }
        Ok(account)
    }

    /// Applies the next event. Never decides anything: all decisions (prices,
    /// quantities, commissions, P&L) are already in the event.
    pub fn apply(&mut self, record: &EventRecord) -> Result<(), ReplayError> {
        let expected = self.last_seq + 1;
        if record.seq != expected {
            return Err(ReplayError::OutOfSequence {
                expected,
                got: record.seq,
            });
        }
        match &record.event {
            Event::AccountOpened { .. } => return Err(ReplayError::AlreadyOpened),
            Event::ConfigChanged { config } => self.config = config.clone(),
            Event::AccountReset { starting_balance } => {
                self.config.starting_balance = *starting_balance;
                self.balance = *starting_balance;
                self.positions.clear();
                self.orders.clear();
                self.stats = AccountStats::default();
            }
            Event::BalanceAdjusted { amount, .. } => {
                self.balance += *amount;
                self.stats.net_deposits += *amount;
            }
            Event::SymbolRegistered { symbol, spec } => {
                self.specs.insert(key(symbol), *spec);
            }
            Event::OrderAccepted { order } => {
                if self.orders.contains_key(&order.id) {
                    return Err(ReplayError::DuplicateOrder(order.id));
                }
                self.next_order_id = self.next_order_id.max(order.id.0 + 1);
                self.orders.insert(order.id, order.clone());
            }
            Event::OrderModified {
                order_id,
                quantity,
                kind,
            } => {
                let order = self
                    .orders
                    .get_mut(order_id)
                    .ok_or(ReplayError::UnknownOrder(*order_id))?;
                order.quantity = *quantity;
                order.kind = *kind;
            }
            Event::OrderTriggered { order_id } => {
                self.orders
                    .get_mut(order_id)
                    .ok_or(ReplayError::UnknownOrder(*order_id))?
                    .triggered = true;
            }
            Event::OrderCancelled { order_id, .. } => {
                self.orders
                    .remove(order_id)
                    .ok_or(ReplayError::UnknownOrder(*order_id))?;
            }
            Event::Filled { fill } => self.apply_fill(fill, record.time)?,
            Event::Liquidated { .. } => self.stats.liquidations += 1,
        }
        self.last_seq = record.seq;
        self.last_time = record.time;
        Ok(())
    }

    fn apply_fill(&mut self, fill: &Fill, time: TimestampMs) -> Result<(), ReplayError> {
        let multiplier = self.spec(&fill.symbol).multiplier;
        if let Some(id) = fill.order_id {
            let order = self
                .orders
                .get_mut(&id)
                .ok_or(ReplayError::UnknownOrder(id))?;
            order.filled_quantity += fill.quantity;
            order.filled_notional += fill.quantity * fill.price * multiplier;
            order.commission += fill.commission;
            if order.remaining() <= Decimal::ZERO {
                self.orders.remove(&id);
            }
        }
        let k = key(&fill.symbol);
        let (qty, avg) = self
            .positions
            .get(&k)
            .map_or((Decimal::ZERO, Decimal::ZERO), |p| {
                (p.quantity, p.average_price)
            });
        let effect = fill_effect(qty, avg, fill.side, fill.quantity, fill.price, multiplier);
        if effect.quantity.is_zero() {
            self.positions.remove(&k);
        } else {
            let flipped =
                qty.is_zero() || qty.is_sign_positive() != effect.quantity.is_sign_positive();
            let opened_at = match self.positions.get(&k) {
                Some(p) if !flipped => p.opened_at,
                _ => time,
            };
            self.positions.insert(
                k,
                Position {
                    symbol: fill.symbol.clone(),
                    quantity: effect.quantity,
                    average_price: effect.average_price,
                    opened_at,
                },
            );
        }
        self.balance += fill.realized_pnl - fill.commission;
        self.stats.realized_pnl += fill.realized_pnl;
        self.stats.commission += fill.commission;
        self.stats.fills += 1;
        self.next_fill_id = self.next_fill_id.max(fill.id.0 + 1);
        Ok(())
    }

    /// Configuration.
    pub fn config(&self) -> &AccountConfig {
        &self.config
    }

    /// Cash balance (deposits + realized P&L - commission).
    pub fn balance(&self) -> Decimal {
        self.balance
    }

    /// Lifetime totals.
    pub fn stats(&self) -> &AccountStats {
        &self.stats
    }

    /// Open positions, ordered by symbol.
    pub fn positions(&self) -> impl Iterator<Item = &Position> {
        self.positions.values()
    }

    /// The position in `symbol`, if any.
    pub fn position(&self, symbol: &Symbol) -> Option<&Position> {
        self.positions.get(&key(symbol))
    }

    /// Signed position quantity in `symbol` (zero when flat).
    pub fn position_quantity(&self, symbol: &Symbol) -> Decimal {
        self.position(symbol).map_or(Decimal::ZERO, |p| p.quantity)
    }

    /// Open orders, ordered by id.
    pub fn orders(&self) -> impl Iterator<Item = &Order> {
        self.orders.values()
    }

    /// An open order.
    pub fn order(&self, id: OrderId) -> Option<&Order> {
        self.orders.get(&id)
    }

    /// The spec of `symbol` (default: no tick size, multiplier 1).
    pub fn spec(&self, symbol: &Symbol) -> SymbolSpec {
        self.specs.get(&key(symbol)).copied().unwrap_or_default()
    }

    /// Whether a spec was registered for `symbol`.
    pub(crate) fn knows(&self, symbol: &Symbol) -> bool {
        self.specs.contains_key(&key(symbol))
    }

    /// Sequence number of the last applied event.
    pub fn last_seq(&self) -> u64 {
        self.last_seq
    }

    /// Time of the last applied event.
    pub fn last_time(&self) -> TimestampMs {
        self.last_time
    }

    pub(crate) fn next_order_id(&self) -> OrderId {
        OrderId(self.next_order_id)
    }

    pub(crate) fn next_fill_id(&self) -> crate::FillId {
        crate::FillId(self.next_fill_id)
    }

    pub(crate) fn specs_key(&self, k: &str) -> SymbolSpec {
        self.specs.get(k).copied().unwrap_or_default()
    }

    /// Positions valued at `marks` (missing marks fall back to the average price).
    pub fn position_views(&self, marks: &BTreeMap<String, Decimal>) -> Vec<PositionView> {
        self.positions
            .iter()
            .map(|(k, p)| {
                let mark = mark_of(k, p, marks);
                let m = self.specs_key(k).multiplier;
                let notional = p.notional(mark, m);
                PositionView {
                    position: p.clone(),
                    mark_price: mark,
                    unrealized_pnl: p.unrealized_pnl(mark, m),
                    notional,
                    margin: notional / self.config.leverage,
                }
            })
            .collect()
    }

    /// Unrealized P&L and absolute notional of all positions except `skip`.
    pub(crate) fn exposure(
        &self,
        marks: &BTreeMap<String, Decimal>,
        skip: Option<&str>,
    ) -> (Decimal, Decimal) {
        let mut upnl = Decimal::ZERO;
        let mut notional = Decimal::ZERO;
        for (k, p) in &self.positions {
            if Some(k.as_str()) == skip {
                continue;
            }
            let mark = mark_of(k, p, marks);
            let m = self.specs_key(k).multiplier;
            upnl += p.unrealized_pnl(mark, m);
            notional += p.notional(mark, m);
        }
        (upnl, notional)
    }

    /// Valuation at `marks`.
    pub fn summary(&self, marks: &BTreeMap<String, Decimal>) -> AccountSummary {
        let (upnl, notional) = self.exposure(marks, None);
        let equity = self.balance + upnl;
        let margin_used = notional / self.config.leverage;
        AccountSummary {
            currency: self.config.currency.clone(),
            balance: self.balance,
            unrealized_pnl: upnl,
            equity,
            margin_used,
            maintenance_margin: margin_used * self.config.maintenance_margin,
            free_margin: equity - margin_used,
            margin_level: (!margin_used.is_zero()).then(|| equity / margin_used),
            stats: self.stats.clone(),
        }
    }

    /// Whether the account must be liquidated at `marks`: it has positions and
    /// equity is at or below the maintenance margin.
    pub fn should_liquidate(&self, marks: &BTreeMap<String, Decimal>) -> bool {
        if self.positions.is_empty() {
            return false;
        }
        let s = self.summary(marks);
        s.equity <= s.maintenance_margin
    }
}
