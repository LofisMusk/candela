//! Commands, matching and liquidation.

use std::collections::{BTreeMap, BTreeSet};

use candela_model::{Bar, Symbol, Tick, TimestampMs};
use rust_decimal::Decimal;

use crate::account::{Account, AccountSummary, PositionView, key};
use crate::config::{AccountConfig, Slippage};
use crate::error::Error;
use crate::event::{CancelReason, Event, EventRecord, Fill};
use crate::order::{
    BracketLeg, Order, OrderId, OrderKind, OrderModify, OrderRequest, Side, SymbolSpec, TimeInForce,
};
use crate::position::{FillEffect, fill_effect};
use crate::price::{TickRounding, price_from_f64, round_dp, round_to_tick, volume_from_f64};
use crate::{MAX_AMOUNT, MAX_PRICE, MAX_QUANTITY};

/// Upper bound of matching steps per price point / path segment. Matching
/// always terminates well before this; it only guards against bugs.
const MAX_STEPS: usize = 100_000;

/// Decimal places of computed liquidation prices for symbols without a tick size.
const LIQUIDATION_DP: u32 = 8;

/// Per data-event matching state.
struct PathCtx {
    /// Orders that already filled during this bar/tick (partial fills): they
    /// wait for the next data event.
    exhausted: BTreeSet<OrderId>,
    /// Volume of the data event, for [`AccountConfig::volume_limit`].
    volume: Option<Decimal>,
}

/// A paper trading account plus the market state needed to drive it.
///
/// Every command validates its input, then emits events; each event is
/// applied to the [`Account`] ledger and appended to the pending log
/// ([`Engine::take_events`]). The host persists the log; replaying it with
/// [`Engine::restore`] gives back the same ledger.
///
/// Market prices (marks) are not in the log: after a restore they are empty
/// until the next bar or tick, and positions are valued at their average price.
#[derive(Debug, Clone)]
pub struct Engine {
    account: Account,
    marks: BTreeMap<String, Decimal>,
    log: Vec<EventRecord>,
    /// Refuse orders that could not fill now (see [`Engine::check_margin_on_place`]).
    check_on_place: bool,
}

impl Engine {
    /// Opens a new account. The pending log starts with `account_opened`.
    pub fn new(config: AccountConfig, time: TimestampMs) -> Result<Self, Error> {
        config.validate()?;
        let record = EventRecord {
            seq: 1,
            time,
            event: Event::AccountOpened { config },
        };
        let account = Account::from_events(std::slice::from_ref(&record))?;
        Ok(Self {
            account,
            marks: BTreeMap::new(),
            log: vec![record],
            check_on_place: true,
        })
    }

    /// Rebuilds an engine from a complete, persisted event log. The pending
    /// log is empty.
    pub fn restore(events: &[EventRecord]) -> Result<Self, Error> {
        Ok(Self {
            account: Account::from_events(events)?,
            marks: BTreeMap::new(),
            log: Vec::new(),
            check_on_place: true,
        })
    }

    /// Whether `place_order` and `place_oco` refuse an order that could not fill
    /// at the mark for lack of margin ([`Error::InsufficientMargin`]); on by
    /// default. Off, such an order is accepted and cancelled when it fills, as a
    /// backtest that fills at its own prices wants (Pine's `strategy.*`). Not in
    /// the log.
    pub fn check_margin_on_place(&mut self, on: bool) {
        self.check_on_place = on;
    }

    /// The ledger.
    pub fn account(&self) -> &Account {
        &self.account
    }

    /// Last known price per symbol (`PROVIDER:TICKER` keys).
    pub fn marks(&self) -> &BTreeMap<String, Decimal> {
        &self.marks
    }

    /// Last known price of `symbol`.
    pub fn mark(&self, symbol: &Symbol) -> Option<Decimal> {
        self.marks.get(&key(symbol)).copied()
    }

    /// Account valuation at the current marks.
    pub fn summary(&self) -> AccountSummary {
        self.account.summary(&self.marks)
    }

    /// Positions valued at the current marks.
    pub fn positions(&self) -> Vec<PositionView> {
        self.account.position_views(&self.marks)
    }

    /// Events emitted since the last [`Engine::take_events`].
    pub fn pending_events(&self) -> &[EventRecord] {
        &self.log
    }

    /// Drains the pending events (to persist them).
    pub fn take_events(&mut self) -> Vec<EventRecord> {
        std::mem::take(&mut self.log)
    }

    // ----- account commands -------------------------------------------------

    /// Replaces the configuration. Takes effect for the next fills and price
    /// updates; `starting_balance` is used by the next reset.
    pub fn set_config(&mut self, config: AccountConfig, time: TimestampMs) -> Result<(), Error> {
        config.validate()?;
        self.emit(time, Event::ConfigChanged { config })
    }

    /// Drops all positions and orders and sets the balance to
    /// `starting_balance` (or the configured one).
    pub fn reset(
        &mut self,
        starting_balance: Option<Decimal>,
        time: TimestampMs,
    ) -> Result<(), Error> {
        let starting_balance = starting_balance.unwrap_or(self.account.config().starting_balance);
        if starting_balance.is_sign_negative() || starting_balance > MAX_AMOUNT {
            return Err(Error::InvalidAmount(starting_balance));
        }
        self.emit(time, Event::AccountReset { starting_balance })
    }

    /// Adds `amount` to the balance.
    pub fn deposit(
        &mut self,
        amount: Decimal,
        note: Option<String>,
        time: TimestampMs,
    ) -> Result<(), Error> {
        check_amount(amount)?;
        self.emit(time, Event::BalanceAdjusted { amount, note })
    }

    /// Removes `amount` from the balance; it must not exceed the balance nor
    /// the free margin (unrealized profit cannot be withdrawn).
    pub fn withdraw(
        &mut self,
        amount: Decimal,
        note: Option<String>,
        time: TimestampMs,
    ) -> Result<(), Error> {
        check_amount(amount)?;
        if amount > self.account.balance() || amount > self.summary().free_margin {
            return Err(Error::InsufficientFunds);
        }
        self.emit(
            time,
            Event::BalanceAdjusted {
                amount: -amount,
                note,
            },
        )
    }

    /// Sets tick size and multiplier of `symbol`. Not allowed while the
    /// symbol has a position or open orders.
    pub fn register_symbol(
        &mut self,
        symbol: Symbol,
        spec: SymbolSpec,
        time: TimestampMs,
    ) -> Result<(), Error> {
        if spec
            .tick_size
            .is_some_and(|t| t <= Decimal::ZERO || t > MAX_PRICE)
            || spec.multiplier <= Decimal::ZERO
            || spec.multiplier > MAX_QUANTITY
        {
            return Err(Error::InvalidConfig(format!("invalid spec for {symbol}")));
        }
        if self.account.position(&symbol).is_some()
            || self.account.orders().any(|o| o.symbol == symbol)
        {
            return Err(Error::SymbolInUse(symbol.to_string()));
        }
        self.emit(time, Event::SymbolRegistered { symbol, spec })
    }

    // ----- order commands ---------------------------------------------------

    /// Places an order. It rests until a bar or tick makes it executable
    /// (market orders fill at the next price the engine sees).
    pub fn place_order(
        &mut self,
        request: OrderRequest,
        time: TimestampMs,
    ) -> Result<OrderId, Error> {
        let id = self.account.next_order_id();
        let order = self.build_order(request, id, None, time)?;
        self.check_margin(&order)?;
        self.emit(time, Event::OrderAccepted { order })?;
        Ok(id)
    }

    /// Places two orders as an OCO pair: a fill of one reduces the other by
    /// the filled quantity (cancelling it when nothing is left).
    pub fn place_oco(
        &mut self,
        first: OrderRequest,
        second: OrderRequest,
        time: TimestampMs,
    ) -> Result<(OrderId, OrderId), Error> {
        let a = self.account.next_order_id();
        let b = OrderId(a.0 + 1);
        let first = self.build_order(first, a, Some(a), time)?;
        let second = self.build_order(second, b, Some(a), time)?;
        self.check_margin(&first)?;
        self.check_margin(&second)?;
        self.emit(time, Event::OrderAccepted { order: first })?;
        self.emit(time, Event::OrderAccepted { order: second })?;
        Ok((a, b))
    }

    /// Cancels an open order. Bracket legs that already exist stay active.
    pub fn cancel_order(&mut self, id: OrderId, time: TimestampMs) -> Result<(), Error> {
        if self.account.order(id).is_none() {
            return Err(Error::UnknownOrder(id));
        }
        self.cancel(id, CancelReason::User, time)
    }

    /// Changes quantity and/or prices of an open order.
    pub fn modify_order(
        &mut self,
        id: OrderId,
        modify: OrderModify,
        time: TimestampMs,
    ) -> Result<(), Error> {
        let order = self
            .account
            .order(id)
            .cloned()
            .ok_or(Error::UnknownOrder(id))?;
        let spec = self.account.spec(&order.symbol);
        let quantity = match modify.quantity {
            Some(q) => {
                check_quantity(q)?;
                if q <= order.filled_quantity {
                    return Err(Error::InvalidModify(format!(
                        "quantity {q} does not exceed the filled quantity {}",
                        order.filled_quantity
                    )));
                }
                q
            }
            None => order.quantity,
        };
        let limit = modify
            .limit_price
            .map(|p| normalize_price(p, &spec))
            .transpose()?;
        let stop = modify
            .stop_price
            .map(|p| normalize_price(p, &spec))
            .transpose()?;
        let kind = match order.kind {
            OrderKind::Market => {
                if limit.is_some() || stop.is_some() {
                    return Err(Error::InvalidModify("market orders have no price".into()));
                }
                OrderKind::Market
            }
            OrderKind::Limit { limit_price } => {
                if stop.is_some() {
                    return Err(Error::InvalidModify(
                        "limit orders have no stop price".into(),
                    ));
                }
                OrderKind::Limit {
                    limit_price: limit.unwrap_or(limit_price),
                }
            }
            OrderKind::Stop { stop_price } => {
                if limit.is_some() {
                    return Err(Error::InvalidModify(
                        "stop orders have no limit price".into(),
                    ));
                }
                OrderKind::Stop {
                    stop_price: stop.unwrap_or(stop_price),
                }
            }
            OrderKind::StopLimit {
                stop_price,
                limit_price,
            } => {
                if stop.is_some() && order.triggered {
                    return Err(Error::InvalidModify(
                        "the stop has already triggered".into(),
                    ));
                }
                OrderKind::StopLimit {
                    stop_price: stop.unwrap_or(stop_price),
                    limit_price: limit.unwrap_or(limit_price),
                }
            }
        };
        if quantity == order.quantity && kind == order.kind {
            return Ok(());
        }
        self.emit(
            time,
            Event::OrderModified {
                order_id: id,
                quantity,
                kind,
            },
        )
    }

    /// Cancels the day orders of `symbol` (all symbols if `None`). The host
    /// calls this at the end of the symbol's session.
    pub fn expire_day_orders(
        &mut self,
        symbol: Option<&Symbol>,
        time: TimestampMs,
    ) -> Result<(), Error> {
        let ids: Vec<OrderId> = self
            .account
            .orders()
            .filter(|o| {
                o.time_in_force == TimeInForce::Day && symbol.is_none_or(|s| *s == o.symbol)
            })
            .map(|o| o.id)
            .collect();
        for id in ids {
            self.cancel(id, CancelReason::Expired, time)?;
        }
        Ok(())
    }

    /// Expires one open day order (cancel reason `expired`). For hosts that
    /// track each day order's own session end instead of expiring every day
    /// order of a symbol at once with [`Engine::expire_day_orders`] (an order
    /// placed after the close stays valid for the next session).
    pub fn expire_order(&mut self, id: OrderId, time: TimestampMs) -> Result<(), Error> {
        let order = self.account.order(id).ok_or(Error::UnknownOrder(id))?;
        if order.time_in_force != TimeInForce::Day {
            return Err(Error::InvalidModify(format!(
                "order {id} is not a day order"
            )));
        }
        self.cancel(id, CancelReason::Expired, time)
    }

    /// Places a reduce-only market order that closes the whole position in
    /// `symbol`. Returns `None` when flat.
    pub fn close_position(
        &mut self,
        symbol: &Symbol,
        time: TimestampMs,
    ) -> Result<Option<OrderId>, Error> {
        let qty = self.account.position_quantity(symbol);
        if qty.is_zero() {
            return Ok(None);
        }
        let side = if qty.is_sign_positive() {
            Side::Sell
        } else {
            Side::Buy
        };
        let request = OrderRequest::market(symbol.clone(), side, qty.abs()).reduce_only();
        self.place_order(request, time).map(Some)
    }

    // ----- market data ------------------------------------------------------

    /// Feeds a bar. Prices are converted to `Decimal` and rounded to the
    /// symbol's tick size; then the intrabar path open -> nearer extreme ->
    /// other extreme -> close is walked (see the crate docs). All events get
    /// `bar.time`.
    pub fn on_bar(&mut self, symbol: &Symbol, bar: &Bar) -> Result<(), Error> {
        let tick = self.account.spec(symbol).tick_size;
        let o = price_from_f64(bar.open, tick)?;
        let h = price_from_f64(bar.high, tick)?;
        let l = price_from_f64(bar.low, tick)?;
        let c = price_from_f64(bar.close, tick)?;
        if l > o.min(c) || h < o.max(c) {
            return Err(Error::InvalidBar(format!("o={o} h={h} l={l} c={c}")));
        }
        let points = intrabar_path(o, h, l, c);
        self.process_path(symbol, bar.time, &points, Some(volume_from_f64(bar.volume)))
    }

    /// Feeds a trade tick (`size` is the volume for the partial-fill model).
    pub fn on_tick(&mut self, symbol: &Symbol, tick: &Tick) -> Result<(), Error> {
        let spec_tick = self.account.spec(symbol).tick_size;
        let price = price_from_f64(tick.price, spec_tick)?;
        self.process_path(
            symbol,
            tick.time,
            &[price],
            Some(volume_from_f64(tick.size)),
        )
    }

    /// Feeds a single price, e.g. a quote mid or a bar close for
    /// fill-on-close backtests. Without `volume` the partial-fill model is off.
    pub fn on_price(
        &mut self,
        symbol: &Symbol,
        time: TimestampMs,
        price: Decimal,
        volume: Option<Decimal>,
    ) -> Result<(), Error> {
        let tick = self.account.spec(symbol).tick_size;
        let price = match tick {
            Some(t) => round_to_tick(price, t, TickRounding::Nearest),
            None => price,
        };
        self.process_path(symbol, time, &[price], volume)
    }

    // ----- internals --------------------------------------------------------

    pub(crate) fn emit(&mut self, time: TimestampMs, event: Event) -> Result<(), Error> {
        let record = EventRecord {
            seq: self.account.last_seq() + 1,
            time,
            event,
        };
        self.account.apply(&record)?;
        self.log.push(record);
        Ok(())
    }

    fn cancel(
        &mut self,
        order_id: OrderId,
        reason: CancelReason,
        time: TimestampMs,
    ) -> Result<(), Error> {
        self.emit(time, Event::OrderCancelled { order_id, reason })
    }

    fn build_order(
        &self,
        request: OrderRequest,
        id: OrderId,
        oco_group: Option<OrderId>,
        time: TimestampMs,
    ) -> Result<Order, Error> {
        check_quantity(request.quantity)?;
        let spec = self.account.spec(&request.symbol);
        let p = |v: Decimal| normalize_price(v, &spec);
        let kind = match request.kind {
            OrderKind::Market => OrderKind::Market,
            OrderKind::Limit { limit_price } => OrderKind::Limit {
                limit_price: p(limit_price)?,
            },
            OrderKind::Stop { stop_price } => OrderKind::Stop {
                stop_price: p(stop_price)?,
            },
            OrderKind::StopLimit {
                stop_price,
                limit_price,
            } => OrderKind::StopLimit {
                stop_price: p(stop_price)?,
                limit_price: p(limit_price)?,
            },
        };
        let bracket = match request.bracket {
            Some(b) if b.take_profit.is_some() || b.stop_loss.is_some() => {
                if request.reduce_only {
                    return Err(Error::InvalidBracket(
                        "reduce-only orders cannot carry a bracket".into(),
                    ));
                }
                let tp = b.take_profit.map(p).transpose()?;
                let sl = b.stop_loss.map(p).transpose()?;
                // A take profit must be on the profitable side of the entry
                // reference price, a stop loss on the losing side.
                let reference = kind.limit_price().or(kind.stop_price());
                let sign = request.side.sign();
                let above = |x: Decimal, y: Decimal| (x - y) * sign > Decimal::ZERO;
                if let (Some(tp), Some(sl)) = (tp, sl)
                    && !above(tp, sl)
                {
                    return Err(Error::InvalidBracket(format!(
                        "take profit {tp} vs stop loss {sl}"
                    )));
                }
                if let Some(r) = reference {
                    if tp.is_some_and(|tp| !above(tp, r)) {
                        return Err(Error::InvalidBracket(format!(
                            "take profit on the wrong side of {r}"
                        )));
                    }
                    if sl.is_some_and(|sl| !above(r, sl)) {
                        return Err(Error::InvalidBracket(format!(
                            "stop loss on the wrong side of {r}"
                        )));
                    }
                }
                Some(crate::Bracket {
                    take_profit: tp,
                    stop_loss: sl,
                })
            }
            _ => None,
        };
        if request.reduce_only
            && self.account.position_quantity(&request.symbol) * request.side.sign()
                >= Decimal::ZERO
        {
            return Err(Error::ReduceOnlyWithoutPosition);
        }
        Ok(Order {
            id,
            symbol: request.symbol,
            side: request.side,
            quantity: request.quantity,
            filled_quantity: Decimal::ZERO,
            filled_notional: Decimal::ZERO,
            commission: Decimal::ZERO,
            kind,
            triggered: false,
            time_in_force: request.time_in_force,
            reduce_only: request.reduce_only,
            bracket,
            tag: request.tag,
            parent: None,
            leg: None,
            oco_group,
            created_at: time,
        })
    }

    /// Walks `points`: the first one is a jump (gap) from the previous price,
    /// the rest are continuous moves. Orders and the liquidation price are hit
    /// in the order the price reaches them.
    fn process_path(
        &mut self,
        symbol: &Symbol,
        time: TimestampMs,
        points: &[Decimal],
        volume: Option<Decimal>,
    ) -> Result<(), Error> {
        if let Some(bad) = points
            .iter()
            .find(|p| **p <= Decimal::ZERO || **p > MAX_PRICE)
        {
            return Err(Error::InvalidPrice(bad.to_string()));
        }
        let Some((&first, rest)) = points.split_first() else {
            return Ok(());
        };
        let k = key(symbol);
        let mut ctx = PathCtx {
            exhausted: BTreeSet::new(),
            volume,
        };
        let mut cur = first;
        self.marks.insert(k.clone(), cur);
        self.settle(symbol, time, cur, &mut ctx, false)?;
        for &next in rest {
            let mut steps = 0;
            while let Some((level, forced)) = self.next_level(symbol, cur, next, &ctx) {
                cur = level;
                self.marks.insert(k.clone(), cur);
                self.settle(symbol, time, cur, &mut ctx, forced)?;
                steps += 1;
                if steps >= MAX_STEPS {
                    break;
                }
            }
            cur = next;
            self.marks.insert(k.clone(), cur);
            self.settle(symbol, time, cur, &mut ctx, false)?;
        }
        Ok(())
    }

    /// The nearest price strictly after `cur`, up to and including `next`,
    /// where an order of `symbol` becomes executable or the account hits its
    /// liquidation price. The flag tells whether the liquidation price is at
    /// that level.
    fn next_level(
        &self,
        symbol: &Symbol,
        cur: Decimal,
        next: Decimal,
        ctx: &PathCtx,
    ) -> Option<(Decimal, bool)> {
        if next == cur {
            return None;
        }
        let up = next > cur;
        let closer = |a: Decimal, b: Decimal| if up { a < b } else { a > b };
        let mut best: Option<Decimal> = None;
        for o in self.account.orders() {
            if o.symbol != *symbol || ctx.exhausted.contains(&o.id) {
                continue;
            }
            if o.actionable_at(cur) || !o.actionable_at(next) {
                continue;
            }
            if let Some(level) = o.trigger_level()
                && best.is_none_or(|b| closer(level, b))
            {
                best = Some(level);
            }
        }
        let liq = self.liquidation_level(symbol, cur, next);
        match (best, liq) {
            (None, None) => None,
            (Some(b), None) => Some((b, false)),
            (None, Some(l)) => Some((l, true)),
            (Some(b), Some(l)) => {
                if closer(l, b) || l == b {
                    Some((l, true))
                } else {
                    Some((b, false))
                }
            }
        }
    }

    /// The price of `symbol` between `cur` (exclusive) and `next` (inclusive)
    /// at which equity reaches the maintenance margin, other marks fixed.
    ///
    /// Equity and maintenance are linear in the price `p`:
    /// `equity(p) = balance + upnl_others + q*m*(p - avg)` and
    /// `maint(p) = r * (notional_others + |q|*m*p)` with `r = maintenance / leverage`,
    /// so `p* = (r*notional_others - balance - upnl_others + q*m*avg) / (q*m - r*|q|*m)`,
    /// rounded to the tick against the trader.
    fn liquidation_level(&self, symbol: &Symbol, cur: Decimal, next: Decimal) -> Option<Decimal> {
        let pos = self.account.position(symbol)?;
        let k = key(symbol);
        let cfg = self.account.config();
        let spec = self.account.spec(symbol);
        let m = spec.multiplier;
        let q = pos.quantity;
        let long = q.is_sign_positive();
        if (long && next >= cur) || (!long && next <= cur) {
            return None;
        }
        let (upnl_others, notional_others) = self.account.exposure(&self.marks, Some(&k));
        let r = cfg.maintenance_margin.checked_div(cfg.leverage)?;
        let a = self.account.balance() + upnl_others - q * m * pos.average_price;
        let b = q * m;
        let c = r * notional_others;
        let d = r * q.abs() * m;
        let p = (c - a).checked_div(b - d)?;
        let mode = if long {
            TickRounding::Down
        } else {
            TickRounding::Up
        };
        let p = match spec.tick_size {
            Some(t) => round_to_tick(p, t, mode),
            None => round_dp(p, LIQUIDATION_DP, mode),
        };
        let inside = if long {
            p < cur && p >= next
        } else {
            p > cur && p <= next
        };
        inside.then_some(p)
    }

    /// Executes everything that is executable at `price`, then checks for
    /// liquidation. `forced`: `price` is the computed liquidation price, so
    /// liquidate unless an order at the same price changed the position.
    fn settle(
        &mut self,
        symbol: &Symbol,
        time: TimestampMs,
        price: Decimal,
        ctx: &mut PathCtx,
        forced: bool,
    ) -> Result<(), Error> {
        let before = self.account.position_quantity(symbol);
        for _ in 0..MAX_STEPS {
            let next = self
                .account
                .orders()
                .find(|o| {
                    o.symbol == *symbol && !ctx.exhausted.contains(&o.id) && o.actionable_at(price)
                })
                .map(|o| o.id);
            let Some(id) = next else {
                break;
            };
            self.execute(id, time, price, ctx)?;
        }
        let unchanged = self.account.position_quantity(symbol) == before && !before.is_zero();
        if (forced && unchanged) || self.account.should_liquidate(&self.marks) {
            self.liquidate(symbol, time, price)?;
        }
        Ok(())
    }

    /// The post-fill check: when a fill that grows or flips the position (to
    /// `effect`, from `pos_qty`, paying `commission`, with `price` as the mark)
    /// would leave the equity below the initial margin, the margin it needs and
    /// the equity it would have. `None` when it fits or reduces the position.
    fn margin_shortfall(
        &self,
        symbol: &Symbol,
        pos_qty: Decimal,
        effect: &FillEffect,
        commission: Decimal,
        price: Decimal,
    ) -> Option<(Decimal, Decimal)> {
        let flips = !pos_qty.is_zero()
            && !effect.quantity.is_zero()
            && pos_qty.is_sign_positive() != effect.quantity.is_sign_positive();
        if effect.quantity.abs() <= pos_qty.abs() && !flips {
            return None;
        }
        let m = self.account.spec(symbol).multiplier;
        let (upnl_others, notional_others) = self.account.exposure(&self.marks, Some(&key(symbol)));
        let equity = self.account.balance() + effect.realized_pnl - commission
            + upnl_others
            + effect.quantity * (price - effect.average_price) * m;
        let margin =
            (notional_others + effect.quantity.abs() * price * m) / self.account.config().leverage;
        (equity < margin).then_some((margin, equity))
    }

    /// Refuses an order that could not fill now: all of it, at its limit or stop
    /// price, or at the last trade for a market order, would fail the post-fill
    /// margin check and be cancelled. Reduce-only orders and symbols without a
    /// price yet pass; the check at the fill still applies to everything.
    fn check_margin(&self, order: &Order) -> Result<(), Error> {
        if !self.check_on_place || order.reduce_only {
            return Ok(());
        }
        let Some(price) = order
            .kind
            .limit_price()
            .or(order.kind.stop_price())
            .or_else(|| self.mark(&order.symbol))
        else {
            return Ok(());
        };
        let m = self.account.spec(&order.symbol).multiplier;
        let (pos_qty, pos_avg) = self
            .account
            .position(&order.symbol)
            .map_or((Decimal::ZERO, Decimal::ZERO), |p| {
                (p.quantity, p.average_price)
            });
        let effect = fill_effect(pos_qty, pos_avg, order.side, order.quantity, price, m);
        let commission = self
            .account
            .config()
            .commission
            .order_total(order.quantity, order.quantity * price * m);
        match self.margin_shortfall(&order.symbol, pos_qty, &effect, commission, price) {
            Some((needed, equity)) => Err(Error::InsufficientMargin { needed, equity }),
            None => Ok(()),
        }
    }

    fn slipped(&self, price: Decimal, side: Side, spec: &SymbolSpec) -> Decimal {
        let out = match self.account.config().slippage {
            Slippage::None => price,
            Slippage::Ticks { ticks } => match spec.tick_size {
                Some(t) => price + side.sign() * t * Decimal::from(ticks),
                None => price,
            },
            Slippage::Percent { percent } => {
                let raw = price * (Decimal::ONE + side.sign() * percent / Decimal::ONE_HUNDRED);
                match (spec.tick_size, side) {
                    (Some(t), Side::Buy) => round_to_tick(raw, t, TickRounding::Up),
                    (Some(t), Side::Sell) => round_to_tick(raw, t, TickRounding::Down),
                    (None, _) => raw,
                }
            }
        };
        if out > Decimal::ZERO { out } else { price }
    }

    /// Executes order `id` at market price `price` (it is known to be actionable).
    fn execute(
        &mut self,
        id: OrderId,
        time: TimestampMs,
        price: Decimal,
        ctx: &mut PathCtx,
    ) -> Result<(), Error> {
        let Some(order) = self.account.order(id).cloned() else {
            return Ok(());
        };
        if matches!(order.kind, OrderKind::StopLimit { .. }) && !order.triggered {
            return self.emit(time, Event::OrderTriggered { order_id: id });
        }
        let cfg = self.account.config().clone();
        let spec = self.account.spec(&order.symbol);
        let m = spec.multiplier;
        let fill_price = match order.kind {
            OrderKind::Market | OrderKind::Stop { .. } => self.slipped(price, order.side, &spec),
            // Limit fills happen at the limit, or at a better gap price.
            OrderKind::Limit { .. } | OrderKind::StopLimit { .. } => price,
        };
        let pos = self.account.position(&order.symbol);
        let (pos_qty, pos_avg) = pos.map_or((Decimal::ZERO, Decimal::ZERO), |p| {
            (p.quantity, p.average_price)
        });

        let mut qty = order.remaining();
        if let (Some(fraction), Some(volume)) = (cfg.volume_limit, ctx.volume) {
            qty = qty.min(fraction * volume);
        }
        if order.reduce_only {
            let closable = if pos_qty * order.side.sign() < Decimal::ZERO {
                pos_qty.abs()
            } else {
                Decimal::ZERO
            };
            if closable.is_zero() {
                return self.cancel(id, CancelReason::PositionClosed, time);
            }
            qty = qty.min(closable);
        }
        if qty <= Decimal::ZERO {
            ctx.exhausted.insert(id);
            return Ok(());
        }

        let effect = fill_effect(pos_qty, pos_avg, order.side, qty, fill_price, m);
        if !cfg.allow_short && effect.quantity < Decimal::ZERO {
            return self.cancel(id, CancelReason::ShortingDisabled, time);
        }
        let commission = cfg.commission.order_total(
            order.filled_quantity + qty,
            order.filled_notional + qty * fill_price * m,
        ) - order.commission;

        if self
            .margin_shortfall(&order.symbol, pos_qty, &effect, commission, price)
            .is_some()
        {
            return self.cancel(id, CancelReason::InsufficientMargin, time);
        }

        let fill = Fill {
            id: self.account.next_fill_id(),
            order_id: Some(id),
            symbol: order.symbol.clone(),
            side: order.side,
            quantity: qty,
            price: fill_price,
            commission,
            realized_pnl: effect.realized_pnl,
            position_after: effect.quantity,
            liquidation: false,
            imported: false,
        };
        self.emit(time, Event::Filled { fill })?;
        if self.account.order(id).is_some() {
            ctx.exhausted.insert(id);
        }
        self.reduce_oco_siblings(&order, qty, time)?;
        self.attach_bracket(&order, qty, time)?;
        self.cancel_stale_reduce_only(&order.symbol, time)
    }

    /// OCO: every other order of the group loses `qty` of its remaining quantity.
    fn reduce_oco_siblings(
        &mut self,
        order: &Order,
        qty: Decimal,
        time: TimestampMs,
    ) -> Result<(), Error> {
        let Some(group) = order.oco_group else {
            return Ok(());
        };
        let siblings: Vec<(OrderId, Decimal, Decimal, OrderKind)> = self
            .account
            .orders()
            .filter(|o| o.oco_group == Some(group) && o.id != order.id)
            .map(|o| (o.id, o.quantity, o.filled_quantity, o.kind))
            .collect();
        for (id, quantity, filled, kind) in siblings {
            if quantity - filled - qty <= Decimal::ZERO {
                self.cancel(id, CancelReason::Oco, time)?;
            } else {
                self.emit(
                    time,
                    Event::OrderModified {
                        order_id: id,
                        quantity: quantity - qty,
                        kind,
                    },
                )?;
            }
        }
        Ok(())
    }

    /// Creates or grows the take-profit / stop-loss legs of an entry that
    /// just filled `qty`.
    fn attach_bracket(
        &mut self,
        entry: &Order,
        qty: Decimal,
        time: TimestampMs,
    ) -> Result<(), Error> {
        let Some(bracket) = entry.bracket else {
            return Ok(());
        };
        let legs = [
            (BracketLeg::TakeProfit, bracket.take_profit),
            (BracketLeg::StopLoss, bracket.stop_loss),
        ];
        for (leg, price) in legs {
            let Some(price) = price else {
                continue;
            };
            let existing = self
                .account
                .orders()
                .find(|o| o.parent == Some(entry.id) && o.leg == Some(leg))
                .map(|o| (o.id, o.quantity, o.kind));
            if let Some((order_id, quantity, kind)) = existing {
                self.emit(
                    time,
                    Event::OrderModified {
                        order_id,
                        quantity: quantity + qty,
                        kind,
                    },
                )?;
                continue;
            }
            let id = self.account.next_order_id();
            let group = self
                .account
                .orders()
                .find(|o| o.parent == Some(entry.id))
                .and_then(|o| o.oco_group)
                .unwrap_or(id);
            let kind = match leg {
                BracketLeg::TakeProfit => OrderKind::Limit { limit_price: price },
                BracketLeg::StopLoss => OrderKind::Stop { stop_price: price },
            };
            let order = Order {
                id,
                symbol: entry.symbol.clone(),
                side: entry.side.opposite(),
                quantity: qty,
                filled_quantity: Decimal::ZERO,
                filled_notional: Decimal::ZERO,
                commission: Decimal::ZERO,
                kind,
                triggered: false,
                time_in_force: TimeInForce::Gtc,
                reduce_only: true,
                bracket: None,
                tag: entry.tag.clone(),
                parent: Some(entry.id),
                leg: Some(leg),
                oco_group: Some(group),
                created_at: time,
            };
            self.emit(time, Event::OrderAccepted { order })?;
        }
        Ok(())
    }

    /// Cancels reduce-only orders of `symbol` that can no longer reduce
    /// (position flat or on the same side).
    fn cancel_stale_reduce_only(
        &mut self,
        symbol: &Symbol,
        time: TimestampMs,
    ) -> Result<(), Error> {
        let pos = self.account.position_quantity(symbol);
        let stale: Vec<OrderId> = self
            .account
            .orders()
            .filter(|o| {
                o.reduce_only && o.symbol == *symbol && pos * o.side.sign() >= Decimal::ZERO
            })
            .map(|o| o.id)
            .collect();
        for id in stale {
            self.cancel(id, CancelReason::PositionClosed, time)?;
        }
        Ok(())
    }

    /// Cancels every order and closes every position: `symbol` at `price`,
    /// the others at their marks. Commission is charged as for a market order.
    fn liquidate(
        &mut self,
        symbol: &Symbol,
        time: TimestampMs,
        price: Decimal,
    ) -> Result<(), Error> {
        let s = self.summary();
        self.emit(
            time,
            Event::Liquidated {
                symbol: symbol.clone(),
                price,
                equity: s.equity,
                margin_used: s.margin_used,
                maintenance_margin: s.maintenance_margin,
            },
        )?;
        let ids: Vec<OrderId> = self.account.orders().map(|o| o.id).collect();
        for id in ids {
            self.cancel(id, CancelReason::Liquidation, time)?;
        }
        let positions: Vec<_> = self.account.positions().cloned().collect();
        for p in positions {
            let k = key(&p.symbol);
            let mark = if k == key(symbol) {
                price
            } else {
                self.marks.get(&k).copied().unwrap_or(p.average_price)
            };
            let m = self.account.spec(&p.symbol).multiplier;
            let side = if p.quantity.is_sign_positive() {
                Side::Sell
            } else {
                Side::Buy
            };
            let qty = p.quantity.abs();
            let effect = fill_effect(p.quantity, p.average_price, side, qty, mark, m);
            let commission = self
                .account
                .config()
                .commission
                .order_total(qty, qty * mark * m);
            let fill = Fill {
                id: self.account.next_fill_id(),
                order_id: None,
                symbol: p.symbol.clone(),
                side,
                quantity: qty,
                price: mark,
                commission,
                realized_pnl: effect.realized_pnl,
                position_after: effect.quantity,
                liquidation: true,
                imported: false,
            };
            self.emit(time, Event::Filled { fill })?;
        }
        Ok(())
    }
}

/// The intrabar path of a bar: open, then the extreme nearer to the open,
/// then the other extreme, then close. Ties go to the high first.
pub fn intrabar_path(open: Decimal, high: Decimal, low: Decimal, close: Decimal) -> [Decimal; 4] {
    if high - open <= open - low {
        [open, high, low, close]
    } else {
        [open, low, high, close]
    }
}

fn check_quantity(q: Decimal) -> Result<(), Error> {
    if q <= Decimal::ZERO || q > MAX_QUANTITY {
        return Err(Error::InvalidQuantity(q));
    }
    Ok(())
}

fn check_amount(a: Decimal) -> Result<(), Error> {
    if a <= Decimal::ZERO || a > MAX_AMOUNT {
        return Err(Error::InvalidAmount(a));
    }
    Ok(())
}

fn normalize_price(p: Decimal, spec: &SymbolSpec) -> Result<Decimal, Error> {
    if p <= Decimal::ZERO || p > MAX_PRICE {
        return Err(Error::InvalidPrice(p.to_string()));
    }
    let p = match spec.tick_size {
        Some(t) => round_to_tick(p, t, TickRounding::Nearest),
        None => p,
    };
    if p <= Decimal::ZERO {
        return Err(Error::InvalidPrice(p.to_string()));
    }
    Ok(p)
}
