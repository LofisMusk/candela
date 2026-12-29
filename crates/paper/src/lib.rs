//! Deterministic, event-sourced paper trading engine.
//!
//! See `crates/paper/AGENTS.md` for the status. The crate is pure logic: no
//! I/O, no clock, no threads, no floats in the ledger. It compiles to
//! `wasm32-unknown-unknown`.
//!
//! # Model
//!
//! * [`Engine`] = one account. Commands ([`Engine::place_order`],
//!   [`Engine::cancel_order`], [`Engine::deposit`], ...) and market data
//!   ([`Engine::on_bar`], [`Engine::on_tick`], [`Engine::on_price`]) emit
//!   [`EventRecord`]s. Each event is applied to the [`Account`] ledger and
//!   queued for the host ([`Engine::take_events`]). The ledger is exactly
//!   `fold(Account::apply, events)`: [`Account::from_events`] and
//!   [`Engine::restore`] rebuild it from a persisted log.
//! * Money is [`rust_decimal::Decimal`]. `f64` prices from bars and ticks are
//!   converted once, at the boundary, and rounded to the symbol's tick size
//!   ([`SymbolSpec`], registered with [`Engine::register_symbol`]).
//! * Positions are netted per symbol (signed quantity, average price).
//!   Realized P&L and commission go to the cash balance; equity = balance +
//!   unrealized P&L at the last price seen for each symbol (the "mark").
//!
//! # Fill assumptions (deterministic)
//!
//! * Orders are only filled by market data that arrives **after** they were
//!   placed. A market order fills at the next tick price or the next bar's open.
//! * A tick (or [`Engine::on_price`]) is a single price point. A bar is the path
//!   `open -> nearer extreme -> other extreme -> close`: the extreme closer to the
//!   open is assumed to be visited first; on a tie the high comes first
//!   ([`intrabar_path`]). The open is a jump (gap) from the previous price; the
//!   rest are continuous moves.
//! * At a jump, every executable order fills at the jump price: limits at that
//!   (better) price, stops at that (worse) price. During a continuous move,
//!   orders are hit in the order the price reaches them: limits fill at their
//!   limit, stops at their stop. Several orders at the same price execute in
//!   id order.
//! * A stop-limit becomes a resting limit when its stop is hit and can fill in
//!   the same bar if the path reaches the limit afterwards.
//! * Slippage ([`Slippage`]) applies to market and stop fills, never to
//!   limit fills.
//! * Bracket legs are created when the entry fills and may fill later along
//!   the same bar's path. All events of a bar carry the bar's open time.
//! * Optional partial fills ([`AccountConfig::volume_limit`]): an order fills at
//!   most `fraction * volume` of each bar or tick, at most once per bar or tick;
//!   the rest waits for the next data.
//!
//! # Margin and liquidation
//!
//! * Margin used = sum of `|qty| * mark * multiplier / leverage`. A fill that
//!   increases or flips a position is rejected (the order is cancelled with
//!   [`CancelReason::InsufficientMargin`]) if, right after it, equity would be
//!   below the margin used. Pending orders reserve no margin.
//! * The same check runs when an order is placed, for a fill of all of it at its
//!   limit or stop price, or at the mark for a market order: an order that could
//!   not fill now is refused with [`Error::InsufficientMargin`] instead of being
//!   accepted and cancelled later. Reduce-only orders, and symbols without a mark
//!   yet, are not checked there; [`Engine::check_margin_on_place`] turns it off
//!   for backtests that fill at their own prices.
//! * Maintenance margin = margin used x [`AccountConfig::maintenance_margin`].
//!   When equity is **at or below** it, the account is liquidated: a
//!   [`Event::Liquidated`] event, every open order cancelled, every position
//!   closed (commission charged as for a market order).
//! * Within a bar the engine solves for the exact price at which equity meets
//!   the maintenance margin (other symbols at their marks), rounded to the
//!   tick against the trader, and liquidates there if the path crosses it.
//!   Orders resting at the same price execute first. If the price gaps through
//!   it, liquidation happens at the gap price and the balance can go negative
//!   (kept as is; the host may reset the account).
//!
//! # Bar replay
//!
//! [`Practice`] is the account of a bar replay: an engine that is fed with the bars the
//! replay shows, plus the trades and results. Its rules are in the type's module
//! (`src/practice.rs`).
//!
//! # Limits
//!
//! Quantities and prices must be at most [`MAX_QUANTITY`] / [`MAX_PRICE`],
//! amounts at most [`MAX_AMOUNT`], which keeps every product far from
//! `Decimal`'s range (about 7.9e28).

#![forbid(unsafe_code)]

mod account;
mod config;
mod engine;
mod error;
mod event;
pub mod import;
mod order;
mod position;
mod practice;
mod price;

use rust_decimal::Decimal;

pub use account::{Account, AccountStats, AccountSummary, PositionView};
pub use config::{AccountConfig, CommissionModel, Slippage};
pub use engine::{Engine, intrabar_path};
pub use error::{Error, ReplayError};
pub use event::{CancelReason, Event, EventRecord, Fill};
pub use order::{
    Bracket, BracketLeg, FillId, Order, OrderId, OrderKind, OrderModify, OrderRequest, Side,
    SymbolSpec, TimeInForce,
};
pub use position::Position;
pub use practice::{
    ClosedBar, LastPrice, Practice, PracticeError, PracticeFill, PracticeReport, PracticeTrade,
};
pub use price::{TickRounding, price_from_f64, round_to_tick};

/// Largest accepted order quantity or multiplier (1e12).
pub const MAX_QUANTITY: Decimal = Decimal::from_parts(0xD4A5_1000, 0xE8, 0, false, 0);
/// Largest accepted price (1e12).
pub const MAX_PRICE: Decimal = MAX_QUANTITY;
/// Largest accepted balance, deposit or commission value (1e15).
pub const MAX_AMOUNT: Decimal = Decimal::from_parts(0xA4C6_8000, 0x3_8D7E, 0, false, 0);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits() {
        assert_eq!(MAX_QUANTITY, Decimal::from(1_000_000_000_000_i64));
        assert_eq!(MAX_AMOUNT, Decimal::from(1_000_000_000_000_000_i64));
    }
}
