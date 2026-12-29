//! The broker emulator behind `strategy.*`.
//!
//! **Per bar** ([`Broker::begin_bar`] before the script, [`Broker::end_bar`]
//! after it):
//!
//! 1. Orders placed on earlier bars are walked along the bar's intrabar path
//!    `open -> nearer extreme -> other extreme -> close` (the paper engine's
//!    [`intrabar_path`]). The open is a jump from the previous close: every
//!    executable order fills at the open (market orders always do). The rest
//!    are continuous moves: limit and stop orders fill at their price, in the
//!    order the price reaches them; orders at the same price execute in
//!    creation order. Exits of a trade opened during the walk are live for the
//!    rest of the path, so an entry and its exit can fill on the same bar.
//! 2. The script runs and places, modifies or cancels orders.
//! 3. With `process_orders_on_close`, orders are tried once more at the close
//!    (as a jump to the close price).
//! 4. Equity is recorded at the close.
//!
//! **Execution.** Every fill is executed by the paper engine as a market order
//! at the price chosen here (no engine slippage; strategy slippage is added
//! here to market and stop fills). The engine applies commission, checks
//! margin (rejecting the fill when equity would fall below the margin used)
//! and liquidates the account when equity falls to the maintenance margin,
//! checked at every path point and fill. The broker keeps Pine's trade list
//! (per-entry trades, closed by id or first-in first-out) next to the
//! engine's netted position; both always hold the same signed quantity.

use std::collections::{BTreeMap, BTreeSet};

use candela_model::{Bar, Symbol};
use candela_paper::{
    AccountConfig, CommissionModel, Engine, Event, Fill, OrderRequest, Side, SymbolSpec,
    intrabar_path, price_from_f64,
};
use rust_decimal::Decimal;
use rust_decimal::prelude::{FromPrimitive, ToPrimitive};

use super::report::{BarRecord, OrderFill, ReportInput, StrategyReport, TradeReport, build};
use super::risk::{Breach, LossLimit, RiskRules};
use super::{CommissionType, QtyType, StratCmd, StratFn, StratVar, StrategyProps, TradeField};
use crate::hostfns::Tz;
use crate::output::HostContext;
use crate::types::Value;

/// Guard against endless matching loops (never reached in practice).
const MAX_STEPS: usize = 10_000;

type Res<T> = Result<T, String>;

fn dec(x: f64) -> Res<Decimal> {
    if !x.is_finite() {
        return Err(format!("invalid number {x}"));
    }
    Decimal::from_f64(x).ok_or_else(|| format!("number out of range: {x}"))
}

fn f(d: Decimal) -> f64 {
    d.to_f64().unwrap_or(f64::NAN)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Oca {
    None,
    Cancel,
    Reduce,
}

#[derive(Clone, Debug, PartialEq)]
enum PKind {
    /// `strategy.entry`
    Entry,
    /// `strategy.order`
    Order,
    /// `strategy.close(id)`
    Close {
        qty: Option<f64>,
        percent: Option<f64>,
    },
    /// `strategy.close_all()`
    CloseAll,
}

/// A pending `strategy.entry/order/close/close_all` order.
#[derive(Clone, Debug)]
struct Pending {
    seq: u64,
    id: String,
    kind: PKind,
    long: bool,
    qty: Decimal,
    limit: Option<f64>,
    stop: Option<f64>,
    /// A stop-limit whose stop was hit: it now rests as a limit.
    triggered: bool,
    oca: Option<(String, Oca)>,
    comment: String,
}

/// A `strategy.exit` order. It applies to every open trade of `from_entry`
/// (all trades when empty) and fills at most once per trade.
#[derive(Clone, Debug)]
struct ExitOrder {
    seq: u64,
    id: String,
    from_entry: String,
    qty: Option<f64>,
    qty_percent: Option<f64>,
    profit: Option<f64>,
    limit: Option<f64>,
    loss: Option<f64>,
    stop: Option<f64>,
    trail_price: Option<f64>,
    trail_points: Option<f64>,
    trail_offset: Option<f64>,
    comment: String,
    comment_profit: String,
    comment_loss: String,
    comment_trailing: String,
    /// Trades (uids) this exit already closed (part of).
    done: BTreeSet<u64>,
    /// Activated trailing stops: trade uid -> best price since activation.
    trail: BTreeMap<u64, f64>,
}

impl ExitOrder {
    fn has_legs(&self) -> bool {
        self.profit.is_some()
            || self.limit.is_some()
            || self.loss.is_some()
            || self.stop.is_some()
            || (self.trail_offset.is_some()
                && (self.trail_price.is_some() || self.trail_points.is_some()))
    }

    fn applies_to(&self, t: &OpenTrade) -> bool {
        (self.from_entry.is_empty() || self.from_entry == t.entry_id) && !self.done.contains(&t.uid)
    }
}

#[derive(Clone, Debug)]
struct OpenTrade {
    uid: u64,
    entry_id: String,
    entry_comment: String,
    entry_bar: i64,
    entry_time: i64,
    entry_price: Decimal,
    qty: Decimal,
    long: bool,
    /// Entry commission of the quantity still open.
    commission: Decimal,
    /// Highest / lowest price seen since the entry fill.
    hi: f64,
    lo: f64,
}

#[derive(Clone, Debug)]
struct ClosedTrade {
    trade: OpenTrade,
    exit_id: String,
    exit_comment: String,
    exit_bar: i64,
    exit_time: i64,
    exit_price: Decimal,
    exit_commission: Decimal,
    profit: Decimal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Leg {
    Profit,
    Loss,
    Trail,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Pending(u64),
    Exit { seq: u64, uid: u64, leg: Leg },
}

#[derive(Clone, Copy, Debug)]
enum Trig {
    Market,
    Limit(f64),
    Stop(f64),
    StopLimit {
        stop: f64,
        limit: f64,
    },
    Trail {
        activation: f64,
        offset: f64,
        best: Option<f64>,
    },
}

/// An order (or exit leg) that may execute at the current price.
#[derive(Clone, Copy, Debug)]
struct Cand {
    key: Key,
    seq: u64,
    buy: bool,
    trig: Trig,
    qty: Decimal,
}

/// Which open trades a closing fill reduces.
#[derive(Clone, Copy)]
enum Pick<'a> {
    /// All trades, oldest first.
    Fifo,
    /// Trades of one entry id, oldest first.
    Entry(&'a str),
    /// One trade.
    Uid(u64),
}

#[derive(Clone, Copy, Debug, Default)]
struct CurveStats {
    peak: f64,
    trough: f64,
    max_dd: f64,
    max_dd_pct: f64,
    max_ru: f64,
    max_ru_pct: f64,
}

impl CurveStats {
    fn new(initial: f64) -> Self {
        Self {
            peak: initial,
            trough: initial,
            ..Self::default()
        }
    }

    fn push(&mut self, equity: f64) {
        self.peak = self.peak.max(equity);
        self.trough = self.trough.min(equity);
        let dd = self.peak - equity;
        let ru = equity - self.trough;
        self.max_dd = self.max_dd.max(dd);
        self.max_ru = self.max_ru.max(ru);
        if self.peak > 0.0 {
            self.max_dd_pct = self.max_dd_pct.max(dd / self.peak * 100.0);
        }
        if self.trough > 0.0 {
            self.max_ru_pct = self.max_ru_pct.max(ru / self.trough * 100.0);
        }
    }
}

/// The strategy state of one script run. Cloned for unconfirmed bars.
#[derive(Clone, Debug)]
pub(crate) struct Broker {
    props: StrategyProps,
    currency: String,
    symbol: Symbol,
    tick: Decimal,
    mintick: f64,
    point_value: Decimal,
    qty_step: Decimal,
    fill_limit_ticks: f64,
    engine: Option<Engine>,
    /// Direction the engine's leverage is configured for.
    engine_long: bool,
    seq: u64,
    uid: u64,
    pending: Vec<Pending>,
    exits: Vec<ExitOrder>,
    open: Vec<OpenTrade>,
    closed: Vec<ClosedTrade>,
    fills: Vec<OrderFill>,
    bars: Vec<BarRecord>,
    bar: Bar,
    index: i64,
    /// `strategy.risk.allow_entry_in`: `None` = both directions.
    allow: Option<bool>,
    /// `strategy.risk.max_position_size`.
    max_position: Option<Decimal>,
    /// The `strategy.risk.*` rules that stop trading.
    risk: RiskRules,
    /// Exchange timezone (trading days of the intraday rules).
    tz: Tz,
    max_long: Decimal,
    max_short: Decimal,
    curve: CurveStats,
    /// The bar being walked: where its path stopped (the last update's
    /// close) and its extremes so far. Realtime ticks (`calc_on_every_tick`)
    /// walk only the path since the previous tick.
    live: Option<LiveBar>,
}

/// Progress of the bar's path across realtime ticks.
#[derive(Clone, Copy, Debug)]
struct LiveBar {
    time: i64,
    last: f64,
    high: f64,
    low: f64,
}

impl Broker {
    pub(crate) fn new(props: StrategyProps, host: &HostContext) -> Broker {
        let si = &host.syminfo;
        let tick = dec(si.mintick)
            .ok()
            .filter(|t| *t > Decimal::ZERO)
            .unwrap_or(Decimal::new(1, 2));
        let point_value = dec(si.pointvalue)
            .ok()
            .filter(|p| *p > Decimal::ZERO)
            .unwrap_or(Decimal::ONE);
        let whole = matches!(
            si.kind.as_str(),
            "stock" | "fund" | "dr" | "index" | "futures"
        );
        let qty_step = props
            .qty_step
            .and_then(|s| dec(s).ok())
            .filter(|s| *s > Decimal::ZERO)
            .unwrap_or(if whole {
                Decimal::ONE
            } else {
                Decimal::new(1, 8)
            });
        let currency = if props.currency.is_empty() || props.currency == "NONE" {
            si.currency.clone()
        } else {
            props.currency.clone()
        };
        let symbol = Symbol::new(
            "STRATEGY",
            if si.ticker.is_empty() {
                "SYMBOL"
            } else {
                &si.ticker
            },
        )
        .or_else(|_| Symbol::new("STRATEGY", "SYMBOL"))
        .unwrap_or_else(|_| unreachable!("constant symbol is valid"));
        let curve = CurveStats::new(props.initial_capital);
        Broker {
            fill_limit_ticks: f64::from(props.backtest_fill_limits_assumption),
            currency,
            symbol,
            mintick: f(tick),
            tick,
            point_value,
            qty_step,
            engine: None,
            engine_long: true,
            seq: 0,
            uid: 0,
            pending: Vec::new(),
            exits: Vec::new(),
            open: Vec::new(),
            closed: Vec::new(),
            fills: Vec::new(),
            bars: Vec::new(),
            bar: Bar {
                time: 0,
                open: 0.0,
                high: 0.0,
                low: 0.0,
                close: 0.0,
                volume: 0.0,
            },
            index: 0,
            allow: None,
            max_position: None,
            risk: RiskRules::new(props.initial_capital),
            tz: Tz::or_utc(&si.timezone),
            max_long: Decimal::ZERO,
            max_short: Decimal::ZERO,
            curve,
            props,
            live: None,
        }
    }

    /// Effective settings.
    pub(crate) fn props(&self) -> &StrategyProps {
        &self.props
    }

    // ----- engine ---------------------------------------------------------

    fn config(&self, long: bool) -> Res<AccountConfig> {
        let p = &self.props;
        let mut c = AccountConfig::new(
            if self.currency.is_empty() {
                "USD"
            } else {
                &self.currency
            },
            dec(p.initial_capital)?,
        );
        let v = dec(p.commission_value)?;
        c.commission = match p.commission_type {
            CommissionType::Percent => CommissionModel::percent(v),
            CommissionType::CashPerContract => CommissionModel::per_unit(v),
            CommissionType::CashPerOrder => CommissionModel::per_order(v),
        };
        let margin = if long { p.margin_long } else { p.margin_short };
        c.leverage = if margin <= 0.1 {
            Decimal::from(1000)
        } else if margin >= 100.0 {
            Decimal::ONE
        } else {
            (Decimal::ONE_HUNDRED / dec(margin)?).round_dp(8)
        };
        Ok(c)
    }

    fn engine(&mut self) -> Res<&mut Engine> {
        self.engine
            .as_mut()
            .ok_or_else(|| "strategy: no bar has been processed yet".to_owned())
    }

    fn init_engine(&mut self, time: i64) -> Res<()> {
        if self.engine.is_some() {
            return Ok(());
        }
        let config = self.config(true)?;
        let mut engine =
            Engine::new(config, time).map_err(|e| format!("strategy settings: {e}"))?;
        // The broker fills at its own price, after placing: the margin is checked then.
        engine.check_margin_on_place(false);
        engine
            .register_symbol(
                self.symbol.clone(),
                SymbolSpec {
                    tick_size: Some(self.tick),
                    multiplier: self.point_value,
                },
                time,
            )
            .map_err(|e| format!("strategy settings: {e}"))?;
        engine.take_events();
        self.engine = Some(engine);
        self.engine_long = true;
        Ok(())
    }

    fn price(&self, p: f64) -> Res<Decimal> {
        price_from_f64(p, Some(self.tick)).map_err(|e| format!("strategy: {e}"))
    }

    /// Rounds a price to the tick grid (as the engine does).
    fn round(&self, p: f64) -> Res<f64> {
        Ok(f(self.price(p)?))
    }

    fn position(&self) -> Decimal {
        self.open
            .iter()
            .map(|t| if t.long { t.qty } else { -t.qty })
            .sum()
    }

    /// Executes one fill through the engine. Returns the fill (`None` if the
    /// engine rejected it, e.g. for insufficient margin) and any liquidation
    /// fills that followed.
    fn engine_fill(
        &mut self,
        buy: bool,
        qty: Decimal,
        price: Decimal,
    ) -> Res<(Option<Fill>, Vec<Fill>)> {
        let after = self.position() + if buy { qty } else { -qty };
        if !after.is_zero() && after.is_sign_positive() != self.engine_long {
            let long = after.is_sign_positive();
            let cfg = self.config(long)?;
            let time = self.bar.time;
            self.engine()?
                .set_config(cfg, time)
                .map_err(|e| format!("strategy: {e}"))?;
            self.engine_long = long;
        }
        let side = if buy { Side::Buy } else { Side::Sell };
        let time = self.bar.time;
        let symbol = self.symbol.clone();
        let engine = self.engine()?;
        let id = engine
            .place_order(OrderRequest::market(symbol.clone(), side, qty), time)
            .map_err(|e| format!("strategy: {e}"))?;
        engine
            .on_price(&symbol, time, price, None)
            .map_err(|e| format!("strategy: {e}"))?;
        let mut ours = None;
        let mut liquidation = Vec::new();
        for r in engine.take_events() {
            if let Event::Filled { fill } = r.event {
                if fill.order_id == Some(id) {
                    ours = Some(fill);
                } else if fill.liquidation {
                    liquidation.push(fill);
                }
            }
        }
        if ours.is_none() {
            // Rejected: make sure nothing of it is left in the engine.
            let engine = self.engine()?;
            if engine.account().order(id).is_some() {
                engine
                    .cancel_order(id, time)
                    .map_err(|e| format!("strategy: {e}"))?;
                engine.take_events();
            }
        }
        Ok((ours, liquidation))
    }

    /// Sets the engine's mark (and lets it liquidate).
    fn mark(&mut self, p: f64) -> Res<()> {
        let price = self.price(p)?;
        let time = self.bar.time;
        let symbol = self.symbol.clone();
        let engine = self.engine()?;
        engine
            .on_price(&symbol, time, price, None)
            .map_err(|e| format!("strategy: {e}"))?;
        let liq: Vec<Fill> = engine
            .take_events()
            .into_iter()
            .filter_map(|r| match r.event {
                Event::Filled { fill } if fill.liquidation => Some(fill),
                _ => None,
            })
            .collect();
        self.apply_liquidation(liq);
        Ok(())
    }

    fn apply_liquidation(&mut self, fills: Vec<Fill>) {
        for fill in fills {
            self.close_trades(
                Pick::Fifo,
                fill.quantity,
                fill.price,
                fill.commission,
                "Margin call",
                "",
            );
            self.record_fill(&fill, "Margin call", "");
        }
    }

    fn record_fill(&mut self, fill: &Fill, id: &str, comment: &str) {
        let pos = self.position();
        debug_assert_eq!(
            self.engine
                .as_ref()
                .map(|e| e.account().position_quantity(&self.symbol)),
            Some(pos),
            "trade list and paper engine disagree about the position"
        );
        if pos > Decimal::ZERO {
            self.max_long = self.max_long.max(pos);
        } else {
            self.max_short = self.max_short.max(-pos);
        }
        self.fills.push(OrderFill {
            bar_index: self.index,
            time: self.bar.time,
            price: f(fill.price),
            side: match fill.side {
                Side::Buy => "buy",
                Side::Sell => "sell",
            }
            .to_owned(),
            id: id.to_owned(),
            comment: comment.to_owned(),
            qty: f(fill.quantity),
            position_after: f(pos),
        });
    }

    // ----- trade book -----------------------------------------------------

    /// Closes `qty` of the trades selected by `pick` at `price`; `commission`
    /// is the exit commission of that quantity.
    fn close_trades(
        &mut self,
        pick: Pick<'_>,
        qty: Decimal,
        price: Decimal,
        commission: Decimal,
        exit_id: &str,
        comment: &str,
    ) {
        let mut left = qty;
        for t in self.open.iter_mut() {
            if left <= Decimal::ZERO {
                break;
            }
            let hit = match pick {
                Pick::Fifo => true,
                Pick::Entry(id) => t.entry_id == id,
                Pick::Uid(uid) => t.uid == uid,
            };
            if !hit || t.qty <= Decimal::ZERO {
                continue;
            }
            let take = left.min(t.qty);
            let entry_comm = if take == t.qty {
                t.commission
            } else {
                t.commission * take / t.qty
            };
            let exit_comm = if take == qty {
                commission
            } else {
                commission * take / qty
            };
            let sign = if t.long { Decimal::ONE } else { -Decimal::ONE };
            let profit =
                (price - t.entry_price) * take * self.point_value * sign - entry_comm - exit_comm;
            let px = f(price);
            let mut part = t.clone();
            part.qty = take;
            part.commission = entry_comm;
            part.hi = part.hi.max(px);
            part.lo = part.lo.min(px);
            self.closed.push(ClosedTrade {
                trade: part,
                exit_id: exit_id.to_owned(),
                exit_comment: comment.to_owned(),
                exit_bar: self.index,
                exit_time: self.bar.time,
                exit_price: price,
                exit_commission: exit_comm,
                profit,
            });
            t.qty -= take;
            t.commission -= entry_comm;
            left -= take;
        }
        self.open.retain(|t| t.qty > Decimal::ZERO);
    }

    fn open_trade(
        &mut self,
        id: &str,
        comment: &str,
        long: bool,
        qty: Decimal,
        fill: &Fill,
        commission: Decimal,
    ) {
        self.uid += 1;
        let px = f(fill.price);
        self.open.push(OpenTrade {
            uid: self.uid,
            entry_id: id.to_owned(),
            entry_comment: comment.to_owned(),
            entry_bar: self.index,
            entry_time: self.bar.time,
            entry_price: fill.price,
            qty,
            long,
            commission,
            hi: px,
            lo: px,
        });
    }

    // ----- candidates -----------------------------------------------------

    fn candidates(&self) -> Res<Vec<Cand>> {
        let mut out = Vec::new();
        let pos = self.position();
        for p in &self.pending {
            let buy = match p.kind {
                PKind::Entry | PKind::Order => p.long,
                // Closing a short buys.
                PKind::Close { .. } => self
                    .open
                    .iter()
                    .find(|t| t.entry_id == p.id)
                    .is_some_and(|t| !t.long),
                PKind::CloseAll => pos < Decimal::ZERO,
            };
            let trig = match (p.limit, p.stop) {
                (None, None) => Trig::Market,
                (Some(l), None) => Trig::Limit(l),
                (None, Some(s)) => Trig::Stop(s),
                (Some(l), Some(_)) if p.triggered => Trig::Limit(l),
                (Some(limit), Some(stop)) => Trig::StopLimit { stop, limit },
            };
            out.push(Cand {
                key: Key::Pending(p.seq),
                seq: p.seq,
                buy,
                trig,
                qty: p.qty,
            });
        }
        for t in &self.open {
            let mut free = t.qty;
            for x in &self.exits {
                if !x.applies_to(t) || !x.has_legs() {
                    continue;
                }
                let want = match (x.qty, x.qty_percent) {
                    (Some(q), _) => dec(q)?,
                    (None, Some(pct)) => self.floor_qty(t.qty * dec(pct)? / Decimal::ONE_HUNDRED),
                    (None, None) => t.qty,
                };
                let q = want.min(free);
                if q <= Decimal::ZERO {
                    continue;
                }
                free -= q;
                let entry = f(t.entry_price);
                let dir = if t.long { 1.0 } else { -1.0 };
                let ticks = |n: f64| n * self.mintick * dir;
                let tp = match (x.limit, x.profit) {
                    (Some(l), _) => Some(l),
                    (None, Some(p)) => Some(self.round(entry + ticks(p))?),
                    _ => None,
                };
                let sl = match (x.stop, x.loss) {
                    (Some(s), _) => Some(s),
                    (None, Some(l)) => Some(self.round(entry - ticks(l))?),
                    _ => None,
                };
                let buy = !t.long;
                let mut leg = |leg: Leg, trig: Trig| {
                    out.push(Cand {
                        key: Key::Exit {
                            seq: x.seq,
                            uid: t.uid,
                            leg,
                        },
                        seq: x.seq,
                        buy,
                        trig,
                        qty: q,
                    })
                };
                if let Some(l) = tp {
                    leg(Leg::Profit, Trig::Limit(l));
                }
                if let Some(s) = sl {
                    leg(Leg::Loss, Trig::Stop(s));
                }
                if let Some(off) = x.trail_offset {
                    let activation = match (x.trail_price, x.trail_points) {
                        (Some(p), _) => Some(p),
                        (None, Some(pts)) => Some(self.round(entry + ticks(pts))?),
                        _ => None,
                    };
                    if let Some(activation) = activation {
                        leg(
                            Leg::Trail,
                            Trig::Trail {
                                activation,
                                offset: off.max(0.0) * self.mintick,
                                best: x.trail.get(&t.uid).copied(),
                            },
                        );
                    }
                }
            }
        }
        out.sort_by_key(|c| c.seq);
        Ok(out)
    }

    fn fla(&self) -> f64 {
        self.fill_limit_ticks * self.mintick
    }

    /// The order fills at price `p` (a jump or a level on the path).
    fn executable(&self, c: &Cand, p: f64) -> bool {
        let fla = self.fla();
        match c.trig {
            Trig::Market => true,
            Trig::Limit(l) => {
                if c.buy {
                    p <= l - fla
                } else {
                    p >= l + fla
                }
            }
            Trig::Stop(s) => {
                if c.buy {
                    p >= s
                } else {
                    p <= s
                }
            }
            Trig::StopLimit { stop, limit } => {
                if c.buy {
                    p >= stop && p <= limit - fla
                } else {
                    p <= stop && p >= limit + fla
                }
            }
            Trig::Trail {
                offset,
                best: Some(b),
                ..
            } => {
                if c.buy {
                    p >= b + offset
                } else {
                    p <= b - offset
                }
            }
            Trig::Trail { best: None, .. } => false,
        }
    }

    /// Something happens to the order at `p`: it fills, a stop-limit's stop
    /// triggers or a trailing stop activates.
    fn event_at(&self, c: &Cand, p: f64) -> bool {
        match c.trig {
            Trig::StopLimit { stop, .. } => {
                if c.buy {
                    p >= stop
                } else {
                    p <= stop
                }
            }
            Trig::Trail {
                activation,
                best: None,
                ..
            } => {
                // The exit of a long trade sells: it activates when the price rises.
                if c.buy {
                    p <= activation
                } else {
                    p >= activation
                }
            }
            _ => self.executable(c, p),
        }
    }

    /// The price at which [`Self::event_at`] starts to hold.
    fn level(&self, c: &Cand) -> Option<f64> {
        let fla = self.fla();
        match c.trig {
            Trig::Market => None,
            Trig::Limit(l) => Some(if c.buy { l - fla } else { l + fla }),
            Trig::Stop(s) => Some(s),
            Trig::StopLimit { stop, .. } => Some(stop),
            Trig::Trail {
                activation,
                best: None,
                ..
            } => Some(activation),
            Trig::Trail {
                offset,
                best: Some(b),
                ..
            } => Some(if c.buy { b + offset } else { b - offset }),
        }
    }

    /// The nearest event level strictly after `cur`, up to `next`.
    fn next_level(&self, cur: f64, next: f64) -> Res<Option<f64>> {
        if next == cur {
            return Ok(None);
        }
        let up = next > cur;
        let mut best = self.risk_level(cur, next)?;
        for c in self.candidates()? {
            if self.event_at(&c, cur) || !self.event_at(&c, next) {
                continue;
            }
            let Some(lv) = self.level(&c) else { continue };
            let inside = if up {
                lv > cur && lv <= next
            } else {
                lv < cur && lv >= next
            };
            if inside && best.is_none_or(|b| if up { lv < b } else { lv > b }) {
                best = Some(lv);
            }
        }
        Ok(best)
    }

    // ----- the walk -------------------------------------------------------

    fn walk(&mut self, path: [f64; 4]) -> Res<()> {
        self.visit(path[0], false)?;
        self.walk_on(path[0], &path[1..])
    }

    /// Continues a walk at `start` (already visited) through `rest`.
    fn walk_on(&mut self, start: f64, rest: &[f64]) -> Res<()> {
        let mut cur = start;
        for &next in rest {
            for _ in 0..MAX_STEPS {
                let Some(level) = self.next_level(cur, next)? else {
                    break;
                };
                cur = level;
                self.visit(cur, true)?;
            }
            cur = next;
            self.visit(cur, true)?;
        }
        Ok(())
    }

    /// The price is at `p`: update excursions, mark, execute what executes.
    fn visit(&mut self, p: f64, continuous: bool) -> Res<()> {
        for t in &mut self.open {
            t.hi = t.hi.max(p);
            t.lo = t.lo.min(p);
        }
        let longs: BTreeMap<u64, bool> = self.open.iter().map(|t| (t.uid, t.long)).collect();
        for x in &mut self.exits {
            for (uid, best) in x.trail.iter_mut() {
                match longs.get(uid) {
                    Some(true) => *best = best.max(p),
                    Some(false) => *best = best.min(p),
                    None => {}
                }
            }
        }
        if !self.open.is_empty() {
            self.mark(p)?;
        }
        self.check_risk(p)?;
        self.settle(p, continuous)
    }

    /// Applies the `strategy.risk.*` rules with the price at `p`.
    fn check_risk(&mut self, p: f64) -> Res<()> {
        if !self.risk.active() {
            return Ok(());
        }
        let equity = self.equity();
        match self.risk.breached(equity) {
            Some(b) => self.stop_trading(b, p),
            None => Ok(()),
        }
    }

    /// Cancels every order, closes the position at `p` (a market order) and
    /// refuses new orders for as long as the broken rule says.
    fn stop_trading(&mut self, breach: Breach, p: f64) -> Res<()> {
        self.risk.block(breach.block);
        self.pending.clear();
        self.exits.clear();
        let pos = self.position();
        if pos.is_zero() {
            return Ok(());
        }
        let buy = pos < Decimal::ZERO;
        let order = Cand {
            key: Key::Pending(0),
            seq: 0,
            buy,
            trig: Trig::Market,
            qty: pos.abs(),
        };
        let price = self.fill_price(&order, p, false)?;
        let (fill, liquidation) = self.engine_fill(buy, pos.abs(), price)?;
        if let Some(fill) = fill {
            self.close_trades(
                Pick::Fifo,
                fill.quantity,
                fill.price,
                fill.commission,
                breach.reason,
                "",
            );
            self.record_fill(&fill, breach.reason, "");
        }
        self.apply_liquidation(liquidation);
        Ok(())
    }

    /// The tick-rounded price between `cur` and `next` at which a loss rule
    /// closes the position (equity is linear in the price along the way).
    fn risk_level(&self, cur: f64, next: f64) -> Res<Option<f64>> {
        let q = f(self.position() * self.point_value);
        let Some(stop) = self.risk.stop_equity() else {
            return Ok(None);
        };
        // Only a move against the position loses money.
        if q == 0.0 || (next - cur) * q >= 0.0 {
            return Ok(None);
        }
        let level = cur + (stop - self.equity()) / q;
        let ticks = level / self.mintick;
        let ticks = if q > 0.0 {
            (ticks + 1e-6).floor()
        } else {
            (ticks - 1e-6).ceil()
        };
        let level = self.round((ticks * self.mintick).max(self.mintick))?;
        let inside = if q > 0.0 {
            level < cur && level >= next
        } else {
            level > cur && level <= next
        };
        Ok(inside.then_some(level))
    }

    fn settle(&mut self, p: f64, continuous: bool) -> Res<()> {
        for _ in 0..MAX_STEPS {
            let cands = self.candidates()?;
            // Triggers first: stop-limits whose stop is hit, trailing stops that activate.
            let mut changed = false;
            for c in &cands {
                match (c.key, c.trig) {
                    (Key::Pending(seq), Trig::StopLimit { .. }) if self.event_at(c, p) => {
                        if let Some(o) = self.pending.iter_mut().find(|o| o.seq == seq) {
                            o.triggered = true;
                            changed = true;
                        }
                    }
                    (Key::Exit { seq, uid, .. }, Trig::Trail { best: None, .. })
                        if self.event_at(c, p) =>
                    {
                        if let Some(x) = self.exits.iter_mut().find(|x| x.seq == seq) {
                            x.trail.insert(uid, p);
                            changed = true;
                        }
                    }
                    _ => {}
                }
            }
            if changed {
                continue;
            }
            let Some(c) = cands.into_iter().find(|c| self.executable(c, p)) else {
                return Ok(());
            };
            let hit = continuous && self.level(&c) == Some(p);
            self.execute(&c, p, hit)?;
            self.check_risk(p)?;
        }
        Ok(())
    }

    fn fill_price(&self, c: &Cand, p: f64, hit: bool) -> Res<Decimal> {
        let slipped = |price: f64| -> Res<Decimal> {
            let base = self.price(price)?;
            let slip = self.tick * Decimal::from(self.props.slippage);
            let out = if c.buy { base + slip } else { base - slip };
            Ok(out.max(self.tick))
        };
        match c.trig {
            Trig::Market => slipped(p),
            Trig::Limit(l) | Trig::StopLimit { limit: l, .. } => {
                let px = if hit && matches!(c.trig, Trig::Limit(_)) {
                    l
                } else if c.buy {
                    p.min(l)
                } else {
                    p.max(l)
                };
                self.price(px)
            }
            Trig::Stop(_) | Trig::Trail { .. } => {
                let px = match (hit, self.level(c)) {
                    (true, Some(lv)) => lv,
                    _ => p,
                };
                slipped(px)
            }
        }
    }

    fn execute(&mut self, c: &Cand, p: f64, hit: bool) -> Res<()> {
        let price = self.fill_price(c, p, hit)?;
        match c.key {
            Key::Pending(seq) => self.execute_pending(seq, c.buy, price),
            Key::Exit { seq, uid, leg } => self.execute_exit(seq, uid, leg, c.qty, c.buy, price),
        }
    }

    fn same_direction_entries(&self, long: bool) -> usize {
        self.open.iter().filter(|t| t.long == long).count()
    }

    fn clip_to_max(&self, long: bool, opening: Decimal) -> Decimal {
        let Some(max) = self.max_position else {
            return opening;
        };
        let pos = self.position();
        let held = if (pos > Decimal::ZERO) == long {
            pos.abs()
        } else {
            Decimal::ZERO
        };
        opening.min((max - held).max(Decimal::ZERO))
    }

    fn execute_pending(&mut self, seq: u64, buy: bool, price: Decimal) -> Res<()> {
        let Some(at) = self.pending.iter().position(|o| o.seq == seq) else {
            return Ok(());
        };
        let order = self.pending.remove(at);
        let pos = self.position();
        let opposite = |long: bool| !pos.is_zero() && (pos > Decimal::ZERO) != long;
        let (closing, opening, pick_id): (Decimal, Decimal, Option<String>) = match &order.kind {
            PKind::Entry => {
                let allowed = self.allow.is_none_or(|a| a == order.long);
                if !allowed {
                    if opposite(order.long) {
                        (pos.abs(), Decimal::ZERO, None)
                    } else {
                        return Ok(());
                    }
                } else if opposite(order.long) {
                    (pos.abs(), self.clip_to_max(order.long, order.qty), None)
                } else {
                    let limit = self.props.pyramiding.max(1) as usize;
                    if !pos.is_zero() && self.same_direction_entries(order.long) >= limit {
                        return Ok(());
                    }
                    (Decimal::ZERO, self.clip_to_max(order.long, order.qty), None)
                }
            }
            PKind::Order => {
                if opposite(order.long) {
                    let closing = order.qty.min(pos.abs());
                    let rest = self.clip_to_max(order.long, order.qty - closing);
                    (closing, rest, None)
                } else {
                    (Decimal::ZERO, self.clip_to_max(order.long, order.qty), None)
                }
            }
            PKind::Close { qty, percent } => {
                let total: Decimal = self
                    .open
                    .iter()
                    .filter(|t| t.entry_id == order.id)
                    .map(|t| t.qty)
                    .sum();
                let q = match (qty, percent) {
                    (Some(q), _) => dec(*q)?.min(total),
                    (None, Some(pct)) => self
                        .floor_qty(total * dec(*pct)? / Decimal::ONE_HUNDRED)
                        .min(total),
                    (None, None) => total,
                };
                (q, Decimal::ZERO, Some(order.id.clone()))
            }
            PKind::CloseAll => (pos.abs(), Decimal::ZERO, None),
        };
        let total = closing + opening;
        if total <= Decimal::ZERO {
            return Ok(());
        }
        let (fill, liquidation) = self.engine_fill(buy, total, price)?;
        let Some(fill) = fill else {
            self.apply_liquidation(liquidation);
            return Ok(());
        };
        let exit_id = match &order.kind {
            PKind::Close { .. } => format!("Close {}", order.id),
            PKind::CloseAll => "Close all".to_owned(),
            _ => order.id.clone(),
        };
        if closing > Decimal::ZERO {
            let comm = fill.commission * closing / total;
            let pick = match &pick_id {
                Some(id) => Pick::Entry(id),
                None => Pick::Fifo,
            };
            self.close_trades(pick, closing, fill.price, comm, &exit_id, &order.comment);
        }
        if opening > Decimal::ZERO {
            let comm = if closing.is_zero() {
                fill.commission
            } else {
                fill.commission * opening / total
            };
            self.open_trade(&order.id, &order.comment, buy, opening, &fill, comm);
        }
        let marker_id = if matches!(order.kind, PKind::Close { .. } | PKind::CloseAll) {
            exit_id
        } else {
            order.id.clone()
        };
        self.record_fill(&fill, &marker_id, &order.comment);
        self.risk.count_fill();
        if let Some((name, kind)) = &order.oca {
            self.apply_oca(name, *kind, total);
        }
        self.apply_liquidation(liquidation);
        Ok(())
    }

    fn apply_oca(&mut self, name: &str, kind: Oca, filled: Decimal) {
        match kind {
            Oca::None => {}
            Oca::Cancel => self
                .pending
                .retain(|o| o.oca.as_ref().is_none_or(|(n, _)| n != name)),
            Oca::Reduce => {
                for o in &mut self.pending {
                    if o.oca.as_ref().is_some_and(|(n, _)| n == name) {
                        o.qty -= filled;
                    }
                }
                self.pending.retain(|o| {
                    o.oca.as_ref().is_none_or(|(n, _)| n != name) || o.qty > Decimal::ZERO
                });
            }
        }
    }

    fn execute_exit(
        &mut self,
        seq: u64,
        uid: u64,
        leg: Leg,
        qty: Decimal,
        buy: bool,
        price: Decimal,
    ) -> Res<()> {
        let Some(x) = self.exits.iter_mut().find(|x| x.seq == seq) else {
            return Ok(());
        };
        x.done.insert(uid);
        x.trail.remove(&uid);
        let id = x.id.clone();
        let specific = match leg {
            Leg::Profit => &x.comment_profit,
            Leg::Loss => &x.comment_loss,
            Leg::Trail => &x.comment_trailing,
        };
        let comment = if specific.is_empty() {
            x.comment.clone()
        } else {
            specific.clone()
        };
        let (fill, liquidation) = self.engine_fill(buy, qty, price)?;
        if let Some(fill) = fill {
            self.close_trades(
                Pick::Uid(uid),
                fill.quantity,
                fill.price,
                fill.commission,
                &id,
                &comment,
            );
            self.record_fill(&fill, &id, &comment);
            self.risk.count_fill();
        }
        self.apply_liquidation(liquidation);
        Ok(())
    }

    fn floor_qty(&self, q: Decimal) -> Decimal {
        if self.qty_step <= Decimal::ZERO {
            return q;
        }
        (q / self.qty_step).floor() * self.qty_step
    }

    // ----- per bar --------------------------------------------------------

    /// Fills orders along this bar's path. The first update of a bar walks
    /// it from the open (orders placed on earlier bars); a later update of
    /// the same bar (a realtime tick with `calc_on_every_tick`, or the close
    /// after such ticks) walks on from the previous update's close through
    /// any new high or low to the new close, so orders placed on a tick fill
    /// from the next tick on.
    pub(crate) fn begin_bar(&mut self, bar: &Bar, index: i64) -> Res<()> {
        self.init_engine(bar.time)?;
        self.bar = *bar;
        self.index = index;
        let o = self.price(bar.open)?;
        let c = self.price(bar.close)?;
        let h = self.price(bar.high)?.max(o).max(c);
        let l = self.price(bar.low)?.min(o).min(c);
        if l <= Decimal::ZERO {
            return Err("strategy: prices must be positive".to_owned());
        }
        let day = self.tz.local(bar.time).date();
        let day = i64::from(chrono::Datelike::num_days_from_ce(&day));
        if let Some(breach) = self.risk.start_bar(day, self.equity()) {
            self.stop_trading(breach, f(o))?;
        }
        let path = intrabar_path(o, h, l, c).map(f);
        let (h, l, c) = (f(h), f(l), f(c));
        let live = self.live.filter(|v| v.time == bar.time);
        self.live = Some(LiveBar {
            time: bar.time,
            last: c,
            high: live.map_or(h, |v| v.high.max(h)),
            low: live.map_or(l, |v| v.low.min(l)),
        });
        let Some(v) = live else {
            return self.walk(path);
        };
        let mut rest = Vec::with_capacity(3);
        match (h > v.high, l < v.low) {
            (true, true) if h - v.last <= v.last - l => rest.extend([h, l]),
            (true, true) => rest.extend([l, h]),
            (true, false) => rest.push(h),
            (false, true) => rest.push(l),
            (false, false) => {}
        }
        rest.push(c);
        self.walk_on(v.last, &rest)
    }

    /// Tries orders at the close (`process_orders_on_close`), drops exits
    /// that can no longer apply and records the bar's equity.
    pub(crate) fn end_bar(&mut self) -> Res<()> {
        let close = self.round(self.bar.close)?;
        if self.props.process_orders_on_close {
            self.visit(close, false)?;
        }
        self.live = None;
        self.prune_exits();
        self.mark(close)?;
        let equity = self.equity();
        self.curve.push(equity);
        self.bars.push(BarRecord {
            bar_index: self.index,
            time: self.bar.time,
            close: self.bar.close,
            equity,
        });
        Ok(())
    }

    fn prune_exits(&mut self) {
        let open = &self.open;
        let pending = &self.pending;
        self.exits.retain(|x| {
            open.iter().any(|t| x.applies_to(t))
                || pending.iter().any(|o| {
                    matches!(o.kind, PKind::Entry | PKind::Order)
                        && (x.from_entry.is_empty() || x.from_entry == o.id)
                })
        });
        let uids: BTreeSet<u64> = self.open.iter().map(|t| t.uid).collect();
        for x in &mut self.exits {
            x.done.retain(|u| uids.contains(u));
            x.trail.retain(|u, _| uids.contains(u));
        }
    }

    // ----- script commands ------------------------------------------------

    fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    fn opt_price(&self, v: Option<&Value>) -> Res<Option<f64>> {
        match v.map(Value::f64) {
            Some(x) if !x.is_nan() => Ok(Some(self.round(x)?)),
            _ => Ok(None),
        }
    }

    /// The default order quantity for a fill at `fill_price`.
    fn default_qty(&self, fill_price: f64) -> Res<Decimal> {
        let p = &self.props;
        let v = dec(p.default_qty_value)?;
        let price = self.price(fill_price)? * self.point_value;
        if price <= Decimal::ZERO {
            return Ok(Decimal::ZERO);
        }
        Ok(match p.default_qty_type {
            QtyType::Fixed => v,
            QtyType::Cash => self.floor_qty(v / price),
            QtyType::PercentOfEquity => {
                let equity = dec(self.equity())?;
                self.floor_qty((equity * v / Decimal::ONE_HUNDRED / price).max(Decimal::ZERO))
            }
        })
    }

    /// Runs a `strategy.*` command from the script.
    pub(crate) fn command(&mut self, cmd: StratCmd, args: &[Value]) -> Res<()> {
        let arg = |i: usize| args.get(i);
        let text = |i: usize| match arg(i) {
            Some(Value::Str(s)) => s.to_string(),
            _ => String::new(),
        };
        let num = |i: usize| arg(i).map(Value::f64).filter(|x| !x.is_nan());
        let flag = |i: usize| arg(i).is_some_and(Value::truthy);
        let places_order = matches!(
            cmd,
            StratCmd::Entry
                | StratCmd::Order
                | StratCmd::Exit
                | StratCmd::Close
                | StratCmd::CloseAll
        );
        if places_order && self.risk.blocked() {
            return Ok(());
        }
        let loss_limit = |what: &str| -> Res<Option<LossLimit>> {
            let Some(v) = num(0).filter(|v| *v > 0.0) else {
                return Err(format!("the '{what}' value must be positive"));
            };
            match text(1).as_str() {
                "percent_of_equity" if v <= 100.0 => Ok(Some(LossLimit::Percent(v))),
                "percent_of_equity" => Err(format!(
                    "the '{what}' value is a percentage of equity and must be at most 100"
                )),
                "cash" => Ok(Some(LossLimit::Cash(v))),
                other => Err(format!(
                    "invalid type '{other}'; use strategy.percent_of_equity or strategy.cash"
                )),
            }
        };
        let count = |what: &str| -> Res<Option<u32>> {
            match num(0) {
                Some(n) if n >= 1.0 && n <= f64::from(u32::MAX) => Ok(Some(n as u32)),
                _ => Err(format!("the '{what}' count must be at least 1")),
            }
        };
        match cmd {
            StratCmd::MaxDrawdown => self.risk.max_drawdown = loss_limit("max_drawdown")?,
            StratCmd::MaxIntradayLoss => {
                self.risk.max_intraday_loss = loss_limit("max_intraday_loss")?
            }
            StratCmd::MaxIntradayFilledOrders => {
                self.risk.max_filled_orders = count("max_intraday_filled_orders")?
            }
            StratCmd::MaxConsLossDays => self.risk.max_loss_days = count("max_cons_loss_days")?,
            StratCmd::Entry | StratCmd::Order => {
                let id = text(0);
                let long = match text(1).as_str() {
                    "long" => true,
                    "short" => false,
                    other => return Err(format!("invalid direction '{other}'")),
                };
                let qty = match num(2) {
                    Some(q) if q > 0.0 => dec(q)?,
                    Some(q) => return Err(format!("the order quantity must be positive, got {q}")),
                    None => self.default_qty(self.bar.close)?,
                };
                if qty <= Decimal::ZERO {
                    return Ok(());
                }
                let limit = self.opt_price(arg(3))?;
                let stop = self.opt_price(arg(4))?;
                let oca_name = text(5);
                let oca = match text(6).as_str() {
                    "cancel" => Oca::Cancel,
                    "reduce" => Oca::Reduce,
                    _ => Oca::None,
                };
                let oca = (!oca_name.is_empty() && oca != Oca::None).then_some((oca_name, oca));
                let comment = text(7);
                let kind = if cmd == StratCmd::Entry {
                    PKind::Entry
                } else {
                    PKind::Order
                };
                if kind == PKind::Entry {
                    let pos = self.position();
                    let same = !pos.is_zero() && (pos > Decimal::ZERO) == long;
                    if same
                        && self.same_direction_entries(long)
                            >= self.props.pyramiding.max(1) as usize
                    {
                        return Ok(());
                    }
                }
                let existing = self
                    .pending
                    .iter_mut()
                    .find(|o| o.id == id && o.kind == kind);
                match existing {
                    Some(o) => {
                        if o.stop != stop || o.limit != limit {
                            o.triggered = false;
                        }
                        o.long = long;
                        o.qty = qty;
                        o.limit = limit;
                        o.stop = stop;
                        o.oca = oca;
                        o.comment = comment;
                    }
                    None => {
                        let seq = self.next_seq();
                        self.pending.push(Pending {
                            seq,
                            id,
                            kind,
                            long,
                            qty,
                            limit,
                            stop,
                            triggered: false,
                            oca,
                            comment,
                        });
                    }
                }
            }
            StratCmd::Exit => {
                let id = text(0);
                let qty = num(2).filter(|q| *q > 0.0);
                let qty_percent = num(3).filter(|q| *q > 0.0).map(|q| q.min(100.0));
                let mut x = ExitOrder {
                    seq: 0,
                    id,
                    from_entry: text(1),
                    qty,
                    qty_percent,
                    profit: num(4),
                    limit: self.opt_price(arg(5))?,
                    loss: num(6),
                    stop: self.opt_price(arg(7))?,
                    trail_price: self.opt_price(arg(8))?,
                    trail_points: num(9),
                    trail_offset: num(10),
                    comment: text(12),
                    comment_profit: text(13),
                    comment_loss: text(14),
                    comment_trailing: text(15),
                    done: BTreeSet::new(),
                    trail: BTreeMap::new(),
                };
                if !x.has_legs() {
                    return Ok(());
                }
                match self.exits.iter_mut().find(|e| e.id == x.id) {
                    Some(e) => {
                        x.seq = e.seq;
                        x.done = std::mem::take(&mut e.done);
                        x.trail = std::mem::take(&mut e.trail);
                        *e = x;
                    }
                    None => {
                        x.seq = self.next_seq();
                        self.exits.push(x);
                    }
                }
            }
            StratCmd::Close => {
                let id = text(0);
                if !self.open.iter().any(|t| t.entry_id == id) {
                    return Ok(());
                }
                let kind = PKind::Close {
                    qty: num(2).filter(|q| *q > 0.0),
                    percent: num(3).filter(|q| *q > 0.0).map(|q| q.min(100.0)),
                };
                let seq = self.upsert_close(id, kind, text(1));
                if flag(5) {
                    self.execute_now(seq)?;
                }
            }
            StratCmd::CloseAll => {
                if self.open.is_empty() {
                    return Ok(());
                }
                let seq = self.upsert_close(String::new(), PKind::CloseAll, text(0));
                if flag(2) {
                    self.execute_now(seq)?;
                }
            }
            StratCmd::Cancel => {
                let id = text(0);
                self.pending
                    .retain(|o| !(o.id == id && matches!(o.kind, PKind::Entry | PKind::Order)));
                self.exits.retain(|x| x.id != id);
            }
            StratCmd::CancelAll => {
                self.pending
                    .retain(|o| !matches!(o.kind, PKind::Entry | PKind::Order));
                self.exits.clear();
            }
            StratCmd::AllowEntryIn => {
                self.allow = match text(0).as_str() {
                    "long" => Some(true),
                    "short" => Some(false),
                    _ => None,
                };
            }
            StratCmd::MaxPositionSize => {
                self.max_position = match num(0) {
                    Some(q) if q > 0.0 => Some(dec(q)?),
                    _ => return Err("max_position_size must be positive".to_owned()),
                };
            }
        }
        Ok(())
    }

    fn upsert_close(&mut self, id: String, kind: PKind, comment: String) -> u64 {
        let same = |o: &Pending| match (&o.kind, &kind) {
            (PKind::Close { .. }, PKind::Close { .. }) => o.id == id,
            (PKind::CloseAll, PKind::CloseAll) => true,
            _ => false,
        };
        if let Some(o) = self.pending.iter_mut().find(|o| same(o)) {
            o.kind = kind;
            o.comment = comment;
            return o.seq;
        }
        let seq = self.next_seq();
        self.pending.push(Pending {
            seq,
            id,
            kind,
            long: false,
            qty: Decimal::ZERO,
            limit: None,
            stop: None,
            triggered: false,
            oca: None,
            comment,
        });
        seq
    }

    /// `immediately = true`: fills the close order at the current close.
    fn execute_now(&mut self, seq: u64) -> Res<()> {
        let close = self.round(self.bar.close)?;
        let Some(c) = self
            .candidates()?
            .into_iter()
            .find(|c| c.key == Key::Pending(seq))
        else {
            return Ok(());
        };
        self.execute(&c, close, false)
    }

    // ----- script queries -------------------------------------------------

    fn trade_profit(&self, t: &OpenTrade, mark: f64) -> f64 {
        let sign = if t.long { 1.0 } else { -1.0 };
        (mark - f(t.entry_price)) * f(t.qty) * f(self.point_value) * sign - f(t.commission)
    }

    fn mark_price(&self) -> f64 {
        self.round(self.bar.close).unwrap_or(self.bar.close)
    }

    fn open_profit(&self) -> f64 {
        let mark = self.mark_price();
        self.open.iter().map(|t| self.trade_profit(t, mark)).sum()
    }

    fn equity(&self) -> f64 {
        self.engine
            .as_ref()
            .map_or(self.props.initial_capital, |e| f(e.summary().equity))
    }

    fn closed_profit(&self) -> impl Iterator<Item = f64> + '_ {
        self.closed.iter().map(|c| f(c.profit))
    }

    /// A built-in `strategy.*` variable.
    pub(crate) fn var(&self, v: StratVar) -> Value {
        let initial = self.props.initial_capital;
        let pct = |x: f64| Value::float(x / initial * 100.0);
        let net: f64 = self.closed_profit().sum();
        let gross_profit: f64 = self.closed_profit().filter(|p| *p > 0.0).sum();
        let gross_loss: f64 = -self.closed_profit().filter(|p| *p < 0.0).sum::<f64>();
        let wins = self.closed_profit().filter(|p| *p > 0.0).count();
        let losses = self.closed_profit().filter(|p| *p < 0.0).count();
        let closed_pct: Vec<(f64, f64)> = self
            .closed
            .iter()
            .map(|c| {
                (
                    f(c.profit),
                    percent_of_entry(c.profit, &c.trade, self.point_value),
                )
            })
            .collect();
        let avg = |xs: Vec<f64>| {
            if xs.is_empty() {
                Value::Na
            } else {
                Value::float(xs.iter().sum::<f64>() / xs.len() as f64)
            }
        };
        let mut curve = self.curve;
        curve.push(self.equity());
        match v {
            StratVar::PositionSize => Value::float(f(self.position())),
            StratVar::PositionAvgPrice => {
                let q: Decimal = self.open.iter().map(|t| t.qty).sum();
                if q.is_zero() {
                    Value::Na
                } else {
                    let s: Decimal = self.open.iter().map(|t| t.entry_price * t.qty).sum();
                    Value::float(f(s / q))
                }
            }
            StratVar::PositionEntryName => {
                Value::str(self.open.first().map_or("", |t| t.entry_id.as_str()))
            }
            StratVar::Equity => Value::float(self.equity()),
            StratVar::NetProfit => Value::float(net),
            StratVar::NetProfitPercent => pct(net),
            StratVar::OpenProfit => Value::float(self.open_profit()),
            StratVar::OpenProfitPercent => pct(self.open_profit()),
            StratVar::GrossProfit => Value::float(gross_profit),
            StratVar::GrossProfitPercent => pct(gross_profit),
            StratVar::GrossLoss => Value::float(gross_loss),
            StratVar::GrossLossPercent => pct(gross_loss),
            StratVar::ClosedTrades => Value::Int(self.closed.len() as i64),
            StratVar::OpenTrades => Value::Int(self.open.len() as i64),
            StratVar::WinTrades => Value::Int(wins as i64),
            StratVar::LossTrades => Value::Int(losses as i64),
            StratVar::EvenTrades => Value::Int((self.closed.len() - wins - losses) as i64),
            StratVar::InitialCapital => Value::float(initial),
            StratVar::MaxDrawdown => Value::float(curve.max_dd),
            StratVar::MaxDrawdownPercent => Value::float(curve.max_dd_pct),
            StratVar::MaxRunup => Value::float(curve.max_ru),
            StratVar::MaxRunupPercent => Value::float(curve.max_ru_pct),
            StratVar::MaxContractsHeldAll => Value::float(f(self.max_long.max(self.max_short))),
            StratVar::MaxContractsHeldLong => Value::float(f(self.max_long)),
            StratVar::MaxContractsHeldShort => Value::float(f(self.max_short)),
            StratVar::AvgTrade => avg(closed_pct.iter().map(|c| c.0).collect()),
            StratVar::AvgTradePercent => avg(closed_pct.iter().map(|c| c.1).collect()),
            StratVar::AvgWinningTrade => avg(closed_pct
                .iter()
                .filter(|c| c.0 > 0.0)
                .map(|c| c.0)
                .collect()),
            StratVar::AvgWinningTradePercent => avg(closed_pct
                .iter()
                .filter(|c| c.0 > 0.0)
                .map(|c| c.1)
                .collect()),
            StratVar::AvgLosingTrade => avg(closed_pct
                .iter()
                .filter(|c| c.0 < 0.0)
                .map(|c| -c.0)
                .collect()),
            StratVar::AvgLosingTradePercent => avg(closed_pct
                .iter()
                .filter(|c| c.0 < 0.0)
                .map(|c| -c.1)
                .collect()),
            StratVar::AccountCurrency => Value::str(&self.currency),
            StratVar::ClosedTradesFirstIndex => Value::Int(0),
            StratVar::MarginLiquidationPrice => Value::Na,
            StratVar::CapitalHeld => {
                if self.props.margin_long <= 0.0 && self.props.margin_short <= 0.0 {
                    return Value::Na;
                }
                let mark = self.mark_price() * f(self.point_value);
                let held = self.open.iter().map(|t| {
                    let margin = if t.long {
                        self.props.margin_long
                    } else {
                        self.props.margin_short
                    };
                    f(t.qty) * mark * margin / 100.0
                });
                Value::float(held.sum())
            }
        }
    }

    /// A `strategy.*` function of one number.
    pub(crate) fn function(&self, func: StratFn, x: f64) -> Res<Value> {
        if x.is_nan() {
            return Ok(Value::Na);
        }
        Ok(match func {
            StratFn::Convert => Value::float(x),
            StratFn::DefaultEntryQty => Value::float(f(self.default_qty(x)?)),
        })
    }

    /// `strategy.closedtrades.*(n)` / `strategy.opentrades.*(n)`.
    pub(crate) fn trade(&self, open: bool, field: TradeField, n: &Value) -> Value {
        let idx = match n {
            Value::Int(i) if *i >= 0 => *i as usize,
            Value::Float(x) if *x >= 0.0 && x.is_finite() => *x as usize,
            _ => return Value::Na,
        };
        let pv = self.point_value;
        let (t, exit, profit) = if open {
            let Some(t) = self.open.get(idx) else {
                return Value::Na;
            };
            (t, None, self.trade_profit(t, self.mark_price()))
        } else {
            let Some(c) = self.closed.get(idx) else {
                return Value::Na;
            };
            (&c.trade, Some(c), f(c.profit))
        };
        let value = f(t.entry_price) * f(t.qty) * f(pv);
        let (up, down) = excursions(t, pv);
        let sign = if t.long { 1.0 } else { -1.0 };
        match field {
            TradeField::EntryPrice => Value::float(f(t.entry_price)),
            TradeField::EntryBarIndex => Value::Int(t.entry_bar),
            TradeField::EntryTime => Value::Int(t.entry_time),
            TradeField::EntryId => Value::str(&t.entry_id),
            TradeField::EntryComment => Value::str(&t.entry_comment),
            TradeField::ExitPrice => exit.map_or(Value::Na, |c| Value::float(f(c.exit_price))),
            TradeField::ExitBarIndex => exit.map_or(Value::Na, |c| Value::Int(c.exit_bar)),
            TradeField::ExitTime => exit.map_or(Value::Na, |c| Value::Int(c.exit_time)),
            TradeField::ExitId => exit.map_or(Value::Na, |c| Value::str(&c.exit_id)),
            TradeField::ExitComment => exit.map_or(Value::Na, |c| Value::str(&c.exit_comment)),
            TradeField::Size => Value::float(f(t.qty) * sign),
            TradeField::Profit => Value::float(profit),
            TradeField::ProfitPercent => Value::float(profit / value * 100.0),
            TradeField::Commission => {
                Value::float(f(t.commission) + exit.map_or(0.0, |c| f(c.exit_commission)))
            }
            TradeField::MaxRunup => Value::float(up),
            TradeField::MaxRunupPercent => Value::float(up / value * 100.0),
            TradeField::MaxDrawdown => Value::float(down),
            TradeField::MaxDrawdownPercent => Value::float(down / value * 100.0),
        }
    }

    // ----- report ---------------------------------------------------------

    /// The strategy tester report of everything processed so far.
    pub(crate) fn report(&self) -> StrategyReport {
        let pv = self.point_value;
        let mut trades = Vec::with_capacity(self.closed.len() + self.open.len());
        for c in &self.closed {
            let mut r = trade_report(
                &c.trade,
                pv,
                f(c.profit),
                percent_of_entry(c.profit, &c.trade, pv),
            );
            r.commission = f(c.trade.commission + c.exit_commission);
            r.exit_id = Some(c.exit_id.clone());
            r.exit_comment = Some(c.exit_comment.clone());
            r.exit_bar_index = Some(c.exit_bar);
            r.exit_time = Some(c.exit_time);
            r.exit_price = Some(f(c.exit_price));
            r.bars_in_trade = c.exit_bar - c.trade.entry_bar;
            trades.push(r);
        }
        let mark = self.mark_price();
        for t in &self.open {
            let profit = self.trade_profit(t, mark);
            let value = f(t.entry_price) * f(t.qty) * f(pv);
            let mut r = trade_report(t, pv, profit, profit / value * 100.0);
            r.open = true;
            r.bars_in_trade = self.index - t.entry_bar;
            trades.push(r);
        }
        build(ReportInput {
            props: self.props.clone(),
            currency: self.currency.clone(),
            trades,
            fills: self.fills.clone(),
            bars: self.bars.clone(),
            max_long: f(self.max_long),
            max_short: f(self.max_short),
        })
    }
}

fn percent_of_entry(profit: Decimal, t: &OpenTrade, pv: Decimal) -> f64 {
    let value = t.entry_price * t.qty * pv;
    if value.is_zero() {
        return f64::NAN;
    }
    f(profit / value * Decimal::ONE_HUNDRED)
}

/// Run-up and drawdown of a trade in money.
fn excursions(t: &OpenTrade, pv: Decimal) -> (f64, f64) {
    let entry = f(t.entry_price);
    let k = f(t.qty) * f(pv);
    if t.long {
        (((t.hi - entry) * k).max(0.0), ((entry - t.lo) * k).max(0.0))
    } else {
        (((entry - t.lo) * k).max(0.0), ((t.hi - entry) * k).max(0.0))
    }
}

fn trade_report(t: &OpenTrade, pv: Decimal, profit: f64, profit_percent: f64) -> TradeReport {
    let value = f(t.entry_price) * f(t.qty) * f(pv);
    let (up, down) = excursions(t, pv);
    TradeReport {
        trade_num: 0,
        direction: if t.long { "long" } else { "short" }.to_owned(),
        open: false,
        entry_id: t.entry_id.clone(),
        entry_comment: t.entry_comment.clone(),
        entry_bar_index: t.entry_bar,
        entry_time: t.entry_time,
        entry_price: f(t.entry_price),
        exit_id: None,
        exit_comment: None,
        exit_bar_index: None,
        exit_time: None,
        exit_price: None,
        qty: f(t.qty),
        profit,
        profit_percent,
        commission: f(t.commission),
        cumulative_profit: None,
        run_up: up,
        run_up_percent: up / value * 100.0,
        drawdown: down,
        drawdown_percent: down / value * 100.0,
        bars_in_trade: 0,
    }
}
