//! A practice account for a bar replay: an [`Engine`] that lives as long as the replay and
//! is fed with its bars.
//!
//! * [`Practice::advance`] takes the bars that have **closed** by the replay clock, in any
//!   timeframe and as often as the host likes: bars the account has already seen are
//!   skipped. The first bars of a symbol are its history: they give the last price and
//!   fill nothing.
//! * Orders need a last price of their symbol and fill from the next bar on, with the
//!   rules of the engine.
//! * After a change to a larger timeframe the next bar may have opened before the last
//!   price, so part of it lies before the orders. Only the rest of it counts: from the
//!   last price to the close, with an extreme only if it goes beyond everything seen
//!   since the bar opened, since only then it must have come later. (Without the smaller
//!   bars back to its open the extremes are left out.)
//! * A day order expires at the end of the trading day of the first bar after it.
//! * The largest drawdown is measured on the equity at the close of each bar.
//! * A trade is a position from flat to flat; a fill that turns it round ends one trade and
//!   starts the next, and its commission is split by quantity.

use std::collections::{BTreeMap, VecDeque};

use candela_model::{Bar, Symbol, TimestampMs};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::account::key;
use crate::order::{OrderId, OrderModify, OrderRequest, Side, SymbolSpec, TimeInForce};
use crate::{AccountConfig, Engine, Error, Event, EventRecord, Fill};

/// How many bars per symbol are kept to tell which part of a larger bar is new.
const SEEN_BARS: usize = 5000;

/// Why a practice account refused something.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PracticeError {
    /// The replay has not shown a price of this symbol, or shows another symbol now.
    #[error("no replayed price for {0} yet")]
    NoPrice(String),
    /// The settings are fixed once an order was placed.
    #[error("the settings cannot change after the first order")]
    Used,
    /// The engine refused it.
    #[error(transparent)]
    Engine(#[from] Error),
}

/// A bar that had closed by the replay clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClosedBar {
    /// The bar.
    pub bar: Bar,
    /// When it closed.
    pub closed_at: TimestampMs,
    /// When the trading day it opened in ends (day orders).
    pub day_end: TimestampMs,
}

/// The last replayed price.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastPrice {
    /// Symbol.
    pub symbol: Symbol,
    /// Close of the last bar.
    pub price: Decimal,
    /// When that bar closed.
    pub time: TimestampMs,
}

/// A fill with its place in the event log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PracticeFill {
    /// Sequence number of the event.
    pub seq: u64,
    /// Open time of the bar it happened in, UTC ms.
    pub time: TimestampMs,
    /// The fill.
    pub fill: Fill,
}

/// A position from flat to flat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PracticeTrade {
    /// Symbol.
    pub symbol: Symbol,
    /// `Buy` = long, `Sell` = short.
    pub side: Side,
    /// Everything that was opened.
    pub quantity: Decimal,
    /// Time of the first fill.
    pub entry_time: TimestampMs,
    /// Average price of the opening fills.
    pub entry_price: Decimal,
    /// Time of the fill that closed it; `None` while it is open.
    pub exit_time: Option<TimestampMs>,
    /// Average price of the closing fills so far.
    pub exit_price: Option<Decimal>,
    /// Commission of all its fills.
    pub commission: Decimal,
    /// P&L after commission; while open with the open part at the last price.
    pub profit: Decimal,
    /// Whether a liquidation closed it.
    pub liquidated: bool,
}

/// How the replay went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PracticeReport {
    /// Account currency.
    pub currency: String,
    /// Balance at the start.
    pub starting_balance: Decimal,
    /// Equity now.
    pub equity: Decimal,
    /// Equity minus starting balance: closed and open trades, after commission.
    pub net_profit: Decimal,
    /// Net profit in percent of the starting balance (`None` if that was zero).
    pub net_profit_percent: Option<Decimal>,
    /// Unrealized part of the net profit.
    pub open_profit: Decimal,
    /// Commission paid.
    pub commission: Decimal,
    /// Closed trades.
    pub closed_trades: u32,
    /// Closed trades with a profit after commission.
    pub winning_trades: u32,
    /// Winning trades in percent of the closed ones; `None` without any.
    pub win_rate: Option<Decimal>,
    /// Profits of the winning trades / losses of the losing ones; `None` without a loss.
    pub profit_factor: Option<Decimal>,
    /// Largest fall of the equity from an earlier high, at bar closes.
    pub max_drawdown: Decimal,
    /// The largest such fall in percent of its high.
    pub max_drawdown_percent: Decimal,
    /// Every trade, oldest first; `exit_time` is `None` for one that is still open.
    pub trades: Vec<PracticeTrade>,
}

/// Quantity and value (quantity x price) of some fills.
#[derive(Debug, Clone, Copy, Default)]
struct Traded {
    quantity: Decimal,
    value: Decimal,
}

impl Traded {
    fn add(&mut self, quantity: Decimal, price: Decimal) {
        self.quantity += quantity;
        self.value += quantity * price;
    }

    fn average(self) -> Option<Decimal> {
        self.value.checked_div(self.quantity)
    }
}

/// A trade while fills are added to it.
#[derive(Debug, Clone)]
struct TradeState {
    symbol: Symbol,
    side: Side,
    entry_time: TimestampMs,
    exit_time: Option<TimestampMs>,
    entered: Traded,
    exited: Traded,
    commission: Decimal,
    realized: Decimal,
    liquidated: bool,
}

impl TradeState {
    fn open(fill: &Fill, time: TimestampMs) -> Self {
        Self {
            symbol: fill.symbol.clone(),
            side: fill.side,
            entry_time: time,
            exit_time: None,
            entered: Traded::default(),
            exited: Traded::default(),
            commission: Decimal::ZERO,
            realized: Decimal::ZERO,
            liquidated: false,
        }
    }

    fn view(&self, unrealized: Decimal) -> PracticeTrade {
        PracticeTrade {
            symbol: self.symbol.clone(),
            side: self.side,
            quantity: self.entered.quantity,
            entry_time: self.entry_time,
            entry_price: self.entered.average().unwrap_or_default(),
            exit_time: self.exit_time,
            exit_price: self.exited.average(),
            commission: self.commission,
            profit: self.realized - self.commission + unrealized,
            liquidated: self.liquidated,
        }
    }
}

/// What the account has seen of a symbol.
#[derive(Debug, Clone, Default)]
struct Known {
    /// Close time of the last bar.
    until: TimestampMs,
    /// Close price of the last bar, as it came.
    close: f64,
    /// The latest bars, oldest first, with their close times.
    seen: VecDeque<(Bar, TimestampMs)>,
}

impl Known {
    fn push(&mut self, bar: Bar, closed_at: TimestampMs) {
        if self.seen.len() == SEEN_BARS {
            self.seen.pop_front();
        }
        self.seen.push_back((bar, closed_at));
        self.until = closed_at;
        self.close = bar.close;
    }

    /// What is new in `bar`, which opened before the last price.
    fn rest_of(&self, bar: &Bar) -> Bar {
        let mut rest = Bar {
            time: self.until,
            open: self.close,
            high: self.close.max(bar.close),
            low: self.close.min(bar.close),
            ..*bar
        };
        if self.seen.front().is_none_or(|(b, _)| b.time > bar.time) {
            return rest;
        }
        let (mut high, mut low) = (f64::MIN, f64::MAX);
        for (b, _) in self.seen.iter().filter(|(_, closed)| *closed > bar.time) {
            high = high.max(b.high);
            low = low.min(b.low);
            rest.volume -= b.volume;
        }
        rest.volume = rest.volume.max(0.0);
        if bar.high > high {
            rest.high = rest.high.max(bar.high);
        }
        if bar.low < low {
            rest.low = rest.low.min(bar.low);
        }
        rest
    }
}

/// The practice account of one replay (its rules are at the top of `src/practice.rs`).
#[derive(Debug, Clone)]
pub struct Practice {
    engine: Engine,
    /// Symbol of the latest bars.
    current: Option<Symbol>,
    known: BTreeMap<String, Known>,
    /// When the day orders expire; missing until the first bar after they were placed.
    expiries: BTreeMap<OrderId, TimestampMs>,
    events: Vec<EventRecord>,
    fills: Vec<PracticeFill>,
    trades: Vec<TradeState>,
    peak: Decimal,
    drawdown: Decimal,
    drawdown_percent: Decimal,
}

impl Practice {
    /// An account with `config`.
    pub fn new(config: AccountConfig) -> Result<Self, PracticeError> {
        let peak = config.starting_balance;
        let mut engine = Engine::new(config, 0)?;
        engine.take_events();
        Ok(Self {
            engine,
            current: None,
            known: BTreeMap::new(),
            expiries: BTreeMap::new(),
            events: Vec::new(),
            fills: Vec::new(),
            trades: Vec::new(),
            peak,
            drawdown: Decimal::ZERO,
            drawdown_percent: Decimal::ZERO,
        })
    }

    /// The account underneath.
    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// Whether an order was placed.
    pub fn used(&self) -> bool {
        self.engine.account().next_order_id() != OrderId(1)
    }

    /// Changes the settings, the starting balance included, before the first order.
    pub fn set_config(&mut self, config: AccountConfig) -> Result<(), PracticeError> {
        if self.used() {
            return Err(PracticeError::Used);
        }
        let balance = config.starting_balance;
        let time = self.now();
        self.engine.set_config(config, time)?;
        self.engine.reset(Some(balance), time)?;
        self.engine.take_events();
        self.peak = balance;
        Ok(())
    }

    /// The last price, of the symbol the replay shows.
    pub fn last(&self) -> Option<LastPrice> {
        let symbol = self.current.as_ref()?;
        Some(LastPrice {
            symbol: symbol.clone(),
            price: self.engine.mark(symbol)?,
            time: self.known.get(&key(symbol))?.until,
        })
    }

    /// When the last bar of `symbol` that the account has seen closed.
    pub fn seen_until(&self, symbol: &Symbol) -> Option<TimestampMs> {
        self.known.get(&key(symbol)).map(|k| k.until)
    }

    fn now(&self) -> TimestampMs {
        self.last().map_or(0, |l| l.time)
    }

    /// Goes through the bars of `symbol` that the account has not seen; `bars` are in order.
    /// A bar with impossible prices is left out, and the first such error is returned once
    /// the others are done.
    pub fn advance(
        &mut self,
        symbol: &Symbol,
        spec: SymbolSpec,
        bars: &[ClosedBar],
    ) -> Result<(), PracticeError> {
        let Some(last) = bars.last() else {
            return Ok(());
        };
        self.current = Some(symbol.clone());
        let account = self.engine.account();
        let in_use =
            account.position(symbol).is_some() || account.orders().any(|o| o.symbol == *symbol);
        if !in_use && account.spec(symbol) != spec {
            let time = self.now();
            self.engine.register_symbol(symbol.clone(), spec, time)?;
        }

        let k = key(symbol);
        let Some(known) = self.known.get_mut(&k) else {
            let mut known = Known::default();
            for b in &bars[bars.len().saturating_sub(SEEN_BARS)..] {
                known.push(b.bar, b.closed_at);
            }
            self.known.insert(k, known);
            let price = crate::price_from_f64(last.bar.close, spec.tick_size)?;
            self.engine.on_price(symbol, last.closed_at, price, None)?;
            self.engine.take_events();
            return Ok(());
        };
        if bars[0].bar.time > known.until {
            // The replay went further than these bars reach back.
            known.seen.clear();
        }
        let until = known.until;
        let mut result = Ok(());
        for b in bars.iter().filter(|b| b.closed_at > until) {
            let done = self.step(symbol, &k, b);
            result = result.and(done);
        }
        result
    }

    fn step(&mut self, symbol: &Symbol, k: &str, next: &ClosedBar) -> Result<(), PracticeError> {
        let known = self.known.entry(k.to_owned()).or_default();
        let bar = if next.bar.time < known.until {
            known.rest_of(&next.bar)
        } else {
            next.bar
        };
        known.push(bar, next.closed_at);

        let day_orders: Vec<OrderId> = self
            .engine
            .account()
            .orders()
            .filter(|o| o.time_in_force == TimeInForce::Day && o.symbol == *symbol)
            .map(|o| o.id)
            .collect();
        for id in day_orders {
            let end = *self
                .expiries
                .entry(id)
                .or_insert(next.day_end.max(next.closed_at));
            if end <= bar.time {
                self.engine.expire_order(id, end)?;
            }
        }
        let done = self.engine.on_bar(symbol, &bar);
        self.collect();
        self.measure();
        Ok(done?)
    }

    /// Files the new events.
    fn collect(&mut self) {
        for record in self.engine.take_events() {
            if let Event::Filled { fill } = &record.event {
                self.book(fill, record.time);
                self.fills.push(PracticeFill {
                    seq: record.seq,
                    time: record.time,
                    fill: fill.clone(),
                });
            }
            self.events.push(record);
        }
    }

    /// The trade in `symbol` that is open.
    fn open_trade(&mut self, symbol: &Symbol) -> Option<&mut TradeState> {
        self.trades
            .iter_mut()
            .rfind(|t| t.exit_time.is_none() && t.symbol == *symbol)
    }

    /// Adds a fill to the trades.
    fn book(&mut self, fill: &Fill, time: TimestampMs) {
        let signed = fill.side.sign() * fill.quantity;
        let before = fill.position_after - signed;
        let closed = if before * signed < Decimal::ZERO {
            fill.quantity.min(before.abs())
        } else {
            Decimal::ZERO
        };
        let opened = fill.quantity - closed;
        // Multiplied first, so that a fill that only opens or only closes stays exact.
        let closing_commission = if opened.is_zero() {
            fill.commission
        } else {
            (fill.commission * closed)
                .checked_div(fill.quantity)
                .unwrap_or_default()
        };
        if !closed.is_zero()
            && let Some(t) = self.open_trade(&fill.symbol)
        {
            t.exited.add(closed, fill.price);
            t.commission += closing_commission;
            t.realized += fill.realized_pnl;
            t.liquidated |= fill.liquidation;
            if closed == before.abs() {
                t.exit_time = Some(time);
            }
        }
        if !opened.is_zero() {
            if self.open_trade(&fill.symbol).is_none() {
                self.trades.push(TradeState::open(fill, time));
            }
            if let Some(t) = self.open_trade(&fill.symbol) {
                t.entered.add(opened, fill.price);
                t.commission += fill.commission - closing_commission;
            }
        }
    }

    fn measure(&mut self) {
        let equity = self.engine.summary().equity;
        self.peak = self.peak.max(equity);
        let fall = self.peak - equity;
        self.drawdown = self.drawdown.max(fall);
        if let Some(percent) = (fall * Decimal::ONE_HUNDRED).checked_div(self.peak) {
            self.drawdown_percent = self.drawdown_percent.max(percent);
        }
    }

    // ----- orders -----------------------------------------------------------

    /// Places an order in the symbol the replay shows. It can fill from the next bar on.
    pub fn place_order(&mut self, request: OrderRequest) -> Result<OrderId, PracticeError> {
        let time = match self.last() {
            Some(l) if l.symbol == request.symbol => l.time,
            _ => return Err(PracticeError::NoPrice(request.symbol.to_string())),
        };
        let id = self.engine.place_order(request, time)?;
        self.collect();
        Ok(id)
    }

    /// Changes an open order.
    pub fn modify_order(&mut self, id: OrderId, modify: OrderModify) -> Result<(), PracticeError> {
        self.engine.modify_order(id, modify, self.now())?;
        self.collect();
        Ok(())
    }

    /// Cancels an open order.
    pub fn cancel_order(&mut self, id: OrderId) -> Result<(), PracticeError> {
        self.engine.cancel_order(id, self.now())?;
        self.collect();
        Ok(())
    }

    /// Closes the position in `symbol` with a market order, which fills at the next bar;
    /// `None` when there is no position.
    pub fn close_position(&mut self, symbol: &Symbol) -> Result<Option<OrderId>, PracticeError> {
        let id = self.engine.close_position(symbol, self.now())?;
        self.collect();
        Ok(id)
    }

    /// Cancels every order and closes every position at the last price, for when the replay
    /// goes where they cannot be followed. Slippage and commission are charged as usual.
    pub fn flatten(&mut self) -> Result<(), PracticeError> {
        let time = self.now();
        let orders: Vec<OrderId> = self.engine.account().orders().map(|o| o.id).collect();
        for id in orders {
            self.engine.cancel_order(id, time)?;
        }
        for v in self.engine.positions() {
            let symbol = &v.position.symbol;
            self.engine.close_position(symbol, time)?;
            self.engine.on_price(symbol, time, v.mark_price, None)?;
        }
        self.collect();
        self.measure();
        Ok(())
    }

    // ----- queries ----------------------------------------------------------

    /// Every fill, oldest first.
    pub fn fills(&self) -> &[PracticeFill] {
        &self.fills
    }

    /// Drains the events since the last call (to tell the user about cancelled orders).
    pub fn take_events(&mut self) -> Vec<EventRecord> {
        std::mem::take(&mut self.events)
    }

    /// Results so far.
    pub fn report(&self) -> PracticeReport {
        let summary = self.engine.summary();
        let start = self.engine.account().config().starting_balance;
        let positions = self.engine.positions();
        let trades: Vec<PracticeTrade> = self
            .trades
            .iter()
            .map(|t| {
                let open = positions
                    .iter()
                    .find(|p| t.exit_time.is_none() && p.position.symbol == t.symbol);
                t.view(open.map_or(Decimal::ZERO, |p| p.unrealized_pnl))
            })
            .collect();
        let (mut closed, mut winning) = (0_u32, 0_u32);
        let (mut gains, mut losses) = (Decimal::ZERO, Decimal::ZERO);
        for t in trades.iter().filter(|t| t.exit_time.is_some()) {
            closed += 1;
            if t.profit > Decimal::ZERO {
                winning += 1;
                gains += t.profit;
            } else {
                losses -= t.profit;
            }
        }
        let net_profit = summary.equity - start;
        PracticeReport {
            currency: summary.currency,
            starting_balance: start,
            equity: summary.equity,
            net_profit,
            net_profit_percent: (net_profit * Decimal::ONE_HUNDRED).checked_div(start),
            open_profit: summary.unrealized_pnl,
            commission: summary.stats.commission,
            closed_trades: closed,
            winning_trades: winning,
            win_rate: (Decimal::from(winning) * Decimal::ONE_HUNDRED)
                .checked_div(Decimal::from(closed)),
            profit_factor: gains.checked_div(losses),
            max_drawdown: self.drawdown,
            max_drawdown_percent: self.drawdown_percent,
            trades,
        }
    }
}
