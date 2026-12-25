//! Paper trading: accounts, orders, positions, fills, the live account, and the
//! account's lines on the chart.
//!
//! Money crosses the boundary as decimal strings (`"10000.5"`), exactly as the
//! server sends it; apps format them and parse what the user types back into
//! strings. Lines on the chart and the actions on them follow the web app
//! (`apps/web/src/paper/lines.ts`): ids `pos:SYMBOL` and `ord:ID`, reduce-only
//! limit/stop orders shown as take profit / stop loss.

use std::str::FromStr;
use std::sync::Arc;

use candela_client::candela_paper::{
    AccountConfig, BracketLeg, CancelReason, CommissionModel, Event, Fill, Order, OrderKind,
    OrderModify, OrderRequest, Side, TimeInForce,
};
use candela_client::{AccountEvent, AccountSubscription, PaperAccount, PaperFill};
use rust_decimal::Decimal;

use crate::types::parse_symbol;
use crate::{CandelaCore, FfiError, FfiResult};

/// Buy or sell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TradeSide {
    /// Buy (long).
    Buy,
    /// Sell (short).
    Sell,
}

impl From<Side> for TradeSide {
    fn from(side: Side) -> Self {
        match side {
            Side::Buy => Self::Buy,
            Side::Sell => Self::Sell,
        }
    }
}

impl From<TradeSide> for Side {
    fn from(side: TradeSide) -> Self {
        match side {
            TradeSide::Buy => Self::Buy,
            TradeSide::Sell => Self::Sell,
        }
    }
}

/// How an order fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum OrderType {
    /// At the next trade.
    Market,
    /// At the limit price or better.
    Limit,
    /// A market order once the stop price trades.
    Stop,
    /// A limit order once the stop price trades.
    StopLimit,
}

/// What an order is for, as the chart shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum OrderRole {
    /// Opens or adds to a position.
    Entry,
    /// Takes profit (a bracket leg, or a reduce-only limit).
    TakeProfit,
    /// Stops the loss (a bracket leg, or a reduce-only stop).
    StopLoss,
}

/// An open position.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PositionInfo {
    /// `PROVIDER:TICKER`.
    pub symbol: String,
    /// Signed quantity: negative is short.
    pub quantity: String,
    /// Average entry price.
    pub average_price: String,
    /// The last price.
    pub mark_price: String,
    /// Profit or loss at the last price.
    pub unrealized_pnl: String,
    /// Value at the last price.
    pub notional: String,
    /// When it was opened, UTC ms.
    pub opened_at: i64,
}

/// An open order.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct OrderInfo {
    /// Id within the account.
    pub id: u64,
    /// `PROVIDER:TICKER`.
    pub symbol: String,
    /// Buy or sell.
    pub side: TradeSide,
    /// Ordered quantity.
    pub quantity: String,
    /// Filled so far.
    pub filled_quantity: String,
    /// Market, limit, stop or stop-limit.
    pub order_type: OrderType,
    /// Limit price (limit and stop-limit).
    pub limit_price: Option<String>,
    /// Stop price (stop and stop-limit).
    pub stop_price: Option<String>,
    /// A stop or stop-limit whose stop traded.
    pub triggered: bool,
    /// Entry, take profit or stop loss.
    pub role: OrderRole,
    /// Only reduces a position.
    pub reduce_only: bool,
    /// Ends with the trading day (else good till cancelled).
    pub day: bool,
    /// Take profit placed when this entry fills.
    pub take_profit: Option<String>,
    /// Stop loss placed when this entry fills.
    pub stop_loss: Option<String>,
    /// The entry of a bracket leg.
    pub parent: Option<u64>,
    /// When it was placed, UTC ms.
    pub created_at: i64,
}

/// A paper account with its current state.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PaperAccountInfo {
    /// Id.
    pub id: String,
    /// Name, unique per user.
    pub name: String,
    /// Currency of the money below.
    pub currency: String,
    /// When it was opened, UTC ms.
    pub created_at: i64,
    /// Balance it started (or was reset) with.
    pub starting_balance: String,
    /// Leverage (`1` = none).
    pub leverage: String,
    /// Commission in percent of the traded value (`0.1` = 0.1 %).
    pub commission_percent: String,
    /// Whether short positions are allowed.
    pub allow_short: bool,
    /// Cash.
    pub balance: String,
    /// Balance plus open profit or loss.
    pub equity: String,
    /// Open profit or loss.
    pub unrealized_pnl: String,
    /// Margin held by positions.
    pub margin_used: String,
    /// Margin left for new positions.
    pub free_margin: String,
    /// Closed profit or loss.
    pub realized_pnl: String,
    /// Commission paid.
    pub commission_paid: String,
    /// Number of fills.
    pub fill_count: u64,
    /// Open positions.
    pub positions: Vec<PositionInfo>,
    /// Open orders.
    pub orders: Vec<OrderInfo>,
}

/// A fill in the history.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FillInfo {
    /// Id within the account.
    pub id: u64,
    /// The order it filled, if any (liquidations have none).
    pub order_id: Option<u64>,
    /// When, UTC ms.
    pub time: i64,
    /// `PROVIDER:TICKER`.
    pub symbol: String,
    /// Buy or sell.
    pub side: TradeSide,
    /// Quantity.
    pub quantity: String,
    /// Price.
    pub price: String,
    /// Commission.
    pub commission: String,
    /// Profit or loss it closed.
    pub realized_pnl: String,
    /// Signed position after it.
    pub position_after: String,
    /// A forced close.
    pub liquidation: bool,
}

/// A page of fills, newest first.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FillsPage {
    /// The fills.
    pub fills: Vec<FillInfo>,
    /// Pass as `before` for the next, older page; none on the last one.
    pub next_before: Option<u64>,
}

/// An order as the ticket has it. Prices and quantity are decimal strings.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct OrderTicket {
    /// `PROVIDER:TICKER`.
    pub symbol: String,
    /// Buy or sell.
    pub side: TradeSide,
    /// Quantity.
    pub quantity: String,
    /// Market, limit, stop or stop-limit.
    pub order_type: OrderType,
    /// Needed for limit and stop-limit.
    pub limit_price: Option<String>,
    /// Needed for stop and stop-limit.
    pub stop_price: Option<String>,
    /// Take profit for the position this opens.
    pub take_profit: Option<String>,
    /// Stop loss for the position this opens.
    pub stop_loss: Option<String>,
    /// Only reduces a position.
    pub reduce_only: bool,
    /// Ends with the trading day.
    pub day: bool,
}

/// A new account's settings.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct NewPaperAccount {
    /// Name, unique per user.
    pub name: String,
    /// Currency code, e.g. `USD`.
    pub currency: String,
    /// Starting balance.
    pub starting_balance: String,
    /// Leverage, `1` = none.
    pub leverage: String,
    /// Commission in percent of the traded value.
    pub commission_percent: String,
    /// Allow short positions.
    pub allow_short: bool,
}

/// What happens to an account, live.
// UniFFI enums cannot hold a `Box`, and one update at a time is no burden.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum AccountUpdate {
    /// The whole state: at first, after every change and about once a second
    /// while prices move.
    State {
        /// Replaces the previous one.
        account: PaperAccountInfo,
    },
    /// New fills, oldest first (for messages and the history).
    Fills {
        /// The fills.
        fills: Vec<FillInfo>,
    },
    /// An order was cancelled by the engine or the user.
    Cancelled {
        /// Its id.
        order_id: u64,
        /// Why, for people.
        reason: String,
    },
    /// Load the fill history again (events were lost).
    Reload,
    /// The account was deleted; nothing follows.
    Deleted,
    /// The server refused to show the account.
    Error {
        /// For people.
        message: String,
    },
}

/// One account, live. Drop it to stop.
#[derive(uniffi::Object)]
pub struct AccountStream {
    inner: AccountSubscription,
}

#[uniffi::export(async_runtime = "tokio")]
impl AccountStream {
    /// The next update; none once the account is gone or the session ended.
    pub async fn next(&self) -> Option<AccountUpdate> {
        loop {
            let update = match self.inner.next().await? {
                AccountEvent::State { account } => AccountUpdate::State {
                    account: (*account).into(),
                },
                AccountEvent::Events { events } => {
                    let mut fills = Vec::new();
                    let mut cancelled = None;
                    for record in events {
                        match record.event {
                            Event::Filled { fill } => fills.push(fill_info(record.time, fill)),
                            Event::OrderCancelled { order_id, reason } => {
                                cancelled = Some((order_id.0, reason));
                            }
                            _ => {}
                        }
                    }
                    if !fills.is_empty() {
                        AccountUpdate::Fills { fills }
                    } else if let Some((order_id, reason)) = cancelled {
                        AccountUpdate::Cancelled {
                            order_id,
                            reason: cancel_reason(reason).into(),
                        }
                    } else {
                        continue;
                    }
                }
                AccountEvent::Reload => AccountUpdate::Reload,
                AccountEvent::Deleted => AccountUpdate::Deleted,
                AccountEvent::Error { message, .. } => AccountUpdate::Error { message },
                _ => continue,
            };
            return Some(update);
        }
    }
}

/// What a line on the chart asks the account to do.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum LineRequest {
    /// Move an order.
    Modify {
        /// The order.
        order_id: u64,
        /// New limit price.
        limit_price: Option<String>,
        /// New stop price.
        stop_price: Option<String>,
    },
    /// Cancel an order.
    Cancel {
        /// The order.
        order_id: u64,
    },
    /// Close a position.
    Close {
        /// Its symbol.
        symbol: String,
    },
    /// Place an exit for the whole position.
    Exit {
        /// The reduce-only order.
        ticket: OrderTicket,
    },
    /// Nothing to do.
    None {
        /// Why, for people.
        reason: String,
    },
}

#[uniffi::export(async_runtime = "tokio")]
impl CandelaCore {
    /// The user's paper accounts, oldest first.
    pub async fn paper_accounts(&self) -> FfiResult<Vec<PaperAccountInfo>> {
        Ok(self
            .client()
            .paper_accounts()
            .await?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// Opens a paper account.
    pub async fn create_paper_account(
        &self,
        account: NewPaperAccount,
    ) -> FfiResult<PaperAccountInfo> {
        let mut config = AccountConfig::new(
            account.currency.trim().to_uppercase(),
            decimal("starting_balance", &account.starting_balance)?,
        );
        config.leverage = decimal("leverage", &account.leverage)?;
        config.commission = CommissionModel {
            percent: decimal("commission_percent", &account.commission_percent)?,
            ..CommissionModel::free()
        };
        config.allow_short = account.allow_short;
        Ok(self
            .client()
            .create_paper_account(account.name.trim().to_owned(), config)
            .await?
            .into())
    }

    /// Starts the account again: no positions, orders or history; the balance
    /// as given, else the one it started with.
    pub async fn reset_paper_account(
        &self,
        account: String,
        starting_balance: Option<String>,
    ) -> FfiResult<PaperAccountInfo> {
        let balance = starting_balance
            .as_deref()
            .map(|b| decimal("starting_balance", b))
            .transpose()?;
        Ok(self
            .client()
            .reset_paper_account(account, balance)
            .await?
            .into())
    }

    /// Deletes the account with its history.
    pub async fn delete_paper_account(&self, account: String) -> FfiResult<()> {
        Ok(self.client().delete_paper_account(account).await?)
    }

    /// Places an order; the server's reason comes back when it is refused.
    pub async fn place_order(&self, account: String, ticket: OrderTicket) -> FfiResult<OrderInfo> {
        let order = order_request(&ticket)?;
        Ok(order_info(self.client().place_order(account, order).await?))
    }

    /// Changes an open order's quantity or prices.
    pub async fn modify_order(
        &self,
        account: String,
        order_id: u64,
        quantity: Option<String>,
        limit_price: Option<String>,
        stop_price: Option<String>,
    ) -> FfiResult<OrderInfo> {
        let change = OrderModify {
            quantity: optional("quantity", quantity)?,
            limit_price: optional("limit_price", limit_price)?,
            stop_price: optional("stop_price", stop_price)?,
        };
        Ok(order_info(
            self.client()
                .modify_order(
                    account,
                    candela_client::candela_paper::OrderId(order_id),
                    change,
                )
                .await?,
        ))
    }

    /// Cancels an open order.
    pub async fn cancel_order(&self, account: String, order_id: u64) -> FfiResult<()> {
        Ok(self
            .client()
            .cancel_order(account, candela_client::candela_paper::OrderId(order_id))
            .await?)
    }

    /// Closes the position in `symbol` with a market order.
    pub async fn close_position(&self, account: String, symbol: String) -> FfiResult<OrderInfo> {
        let symbol = parse_symbol(&symbol)?;
        Ok(order_info(
            self.client().close_position(account, symbol).await?,
        ))
    }

    /// Fills, newest first; `limit` is 100 by default.
    pub async fn paper_fills(
        &self,
        account: String,
        before: Option<u64>,
        limit: Option<u32>,
    ) -> FfiResult<FillsPage> {
        let page = self.client().paper_fills(account, before, limit).await?;
        Ok(FillsPage {
            fills: page
                .fills
                .into_iter()
                .map(|f: PaperFill| fill_info(f.time, f.fill))
                .collect(),
            next_before: page.next_before,
        })
    }

    /// Follows `account` live.
    pub fn watch_account(&self, account: String) -> Arc<AccountStream> {
        let _guard = crate::runtime::runtime().enter();
        Arc::new(AccountStream {
            inner: self.client().stream().account(account),
        })
    }

    /// Carries out what a line asks (see [`line_request`]); returns the reason
    /// when there was nothing to do.
    pub async fn apply_line_request(
        &self,
        account: String,
        request: LineRequest,
    ) -> FfiResult<Option<String>> {
        match request {
            LineRequest::Modify {
                order_id,
                limit_price,
                stop_price,
            } => {
                self.modify_order(account, order_id, None, limit_price, stop_price)
                    .await?;
            }
            LineRequest::Cancel { order_id } => self.cancel_order(account, order_id).await?,
            LineRequest::Close { symbol } => {
                self.close_position(account, symbol).await?;
            }
            LineRequest::Exit { ticket } => {
                self.place_order(account, ticket).await?;
            }
            LineRequest::None { reason } => return Ok(Some(reason)),
        }
        Ok(None)
    }
}

/// What the user's action on a trading line asks `account` to do.
#[uniffi::export]
pub fn line_request(account: &PaperAccountInfo, action: crate::TradeLineAction) -> LineRequest {
    use crate::TradeLineAction as A;
    let none = |reason: &str| LineRequest::None {
        reason: reason.into(),
    };
    match action {
        A::Cancel { id } => {
            if let Some(order_id) = order_id_of(&id) {
                LineRequest::Cancel { order_id }
            } else if let Some(symbol) = id.strip_prefix(POS) {
                LineRequest::Close {
                    symbol: symbol.into(),
                }
            } else {
                none("Unknown line.")
            }
        }
        A::Move { id, price } => {
            let Some(order) =
                order_id_of(&id).and_then(|n| account.orders.iter().find(|o| o.id == n))
            else {
                return none("The order is no longer open.");
            };
            move_request(order, price).unwrap_or_else(|| none("This order has no price to move."))
        }
        A::CreateBracket {
            id,
            take_profit,
            price,
        } => {
            let Some(symbol) = id.strip_prefix(POS) else {
                return none("Unknown line.");
            };
            let Some(position) = account
                .positions
                .iter()
                .find(|p| p.symbol == symbol && !is_zero(&p.quantity))
            else {
                return none("The position is closed.");
            };
            let long = !position.quantity.starts_with('-');
            let exit_side = if long {
                TradeSide::Sell
            } else {
                TradeSide::Buy
            };
            let role = if take_profit {
                OrderRole::TakeProfit
            } else {
                OrderRole::StopLoss
            };
            if let Some(existing) = account.orders.iter().find(|o| {
                o.symbol == symbol
                    && o.side == exit_side
                    && o.role == role
                    && line_price(o).is_some()
            }) && let Some(request) = move_request(existing, price)
            {
                return request;
            }
            let p = price_string(price);
            LineRequest::Exit {
                ticket: OrderTicket {
                    symbol: symbol.into(),
                    side: exit_side,
                    quantity: position.quantity.trim_start_matches('-').into(),
                    order_type: if take_profit {
                        OrderType::Limit
                    } else {
                        OrderType::Stop
                    },
                    limit_price: take_profit.then(|| p.clone()),
                    stop_price: (!take_profit).then_some(p),
                    take_profit: None,
                    stop_loss: None,
                    reduce_only: true,
                    day: false,
                },
            }
        }
    }
}

const POS: &str = "pos:";
const ORD: &str = "ord:";

fn order_id_of(line: &str) -> Option<u64> {
    line.strip_prefix(ORD)?.parse().ok()
}

fn is_zero(text: &str) -> bool {
    Decimal::from_str(text).is_ok_and(|d| d.is_zero())
}

fn number(text: &str) -> f64 {
    text.parse().unwrap_or(0.0)
}

/// The price an order's line sits at; market orders have none.
fn line_price(o: &OrderInfo) -> Option<&str> {
    match o.order_type {
        OrderType::Market => None,
        OrderType::Limit => o.limit_price.as_deref(),
        OrderType::Stop => o.stop_price.as_deref(),
        OrderType::StopLimit if o.triggered => o.limit_price.as_deref(),
        OrderType::StopLimit => o.stop_price.as_deref(),
    }
}

/// The change that moves an order's line to `price` (a stop-limit keeps the
/// distance between its prices).
fn move_request(o: &OrderInfo, price: f64) -> Option<LineRequest> {
    let p = price_string(price);
    let (limit_price, stop_price) = match o.order_type {
        OrderType::Market => return None,
        OrderType::Limit => (Some(p), None),
        OrderType::Stop => (None, Some(p)),
        OrderType::StopLimit if o.triggered => (Some(p), None),
        OrderType::StopLimit => {
            let delta = price - number(o.stop_price.as_deref()?);
            let limit = number(o.limit_price.as_deref()?) + delta;
            (Some(price_string(limit)), Some(p))
        }
    };
    Some(LineRequest::Modify {
        order_id: o.id,
        limit_price,
        stop_price,
    })
}

/// A price as a decimal string without binary noise (12 significant digits);
/// the server rounds to the tick.
pub(crate) fn price_string(v: f64) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let digits = 11 - v.abs().log10().floor().clamp(-12.0, 11.0) as i32;
    let rounded = format!("{:.*}", digits.max(0) as usize, v);
    let trimmed = if rounded.contains('.') {
        rounded.trim_end_matches('0').trim_end_matches('.')
    } else {
        &rounded
    };
    match trimmed {
        "-0" | "" => "0".into(),
        t => t.into(),
    }
}

/// Whether `account` has a market order in `symbol` that waits for a trade:
/// its line follows the last price.
pub(crate) fn has_waiting_market_order(account: &PaperAccountInfo, symbol: &str) -> bool {
    account
        .orders
        .iter()
        .any(|o| o.symbol == symbol && o.order_type == OrderType::Market)
}

/// The chart's lines for `symbol` in `account`, as `TradingLine` values: the
/// position, the orders with a price, a market order that waits for a trade at
/// `last` (the last price; none without it), and the take profit and stop loss
/// an entry that has not filled will place (shown, not movable: they are not
/// orders yet).
pub(crate) fn account_lines(
    account: &PaperAccountInfo,
    symbol: &str,
    last: Option<f64>,
) -> Vec<candela_chart::TradingLine> {
    use candela_chart::{TradeSide as S, TradingLine, TradingLineKind as K};
    let side = |s: TradeSide| match s {
        TradeSide::Buy => S::Buy,
        TradeSide::Sell => S::Sell,
    };
    let mut lines = Vec::new();
    for p in &account.positions {
        let q = number(&p.quantity);
        if p.symbol != symbol || q == 0.0 {
            continue;
        }
        lines.push(TradingLine {
            id: format!("{POS}{symbol}"),
            kind: K::Position,
            side: if q > 0.0 { S::Buy } else { S::Sell },
            price: number(&p.average_price),
            qty: q.abs(),
            label: None,
            pnl: Some(number(&p.unrealized_pnl)),
            draggable: true,
            cancellable: true,
            preview: false,
            pnl_from: None,
        });
    }
    for o in &account.orders {
        if o.symbol != symbol {
            continue;
        }
        let at = match (line_price(o), o.order_type) {
            (Some(at), _) => number(at),
            (None, OrderType::Market) => match last {
                Some(last) => last,
                None => continue,
            },
            (None, _) => continue,
        };
        let qty = number(&o.quantity) - number(&o.filled_quantity);
        let kind = match o.role {
            OrderRole::Entry => K::Order,
            OrderRole::TakeProfit => K::TakeProfit,
            OrderRole::StopLoss => K::StopLoss,
        };
        let label = (o.role == OrderRole::Entry).then(|| {
            let side = match o.side {
                TradeSide::Buy => "BUY",
                TradeSide::Sell => "SELL",
            };
            let kind = match o.order_type {
                OrderType::Limit => " LMT",
                OrderType::Stop => " STP",
                OrderType::StopLimit => " STP LMT",
                OrderType::Market => " MKT",
            };
            format!("{side}{kind}")
        });
        lines.push(TradingLine {
            id: format!("{ORD}{}", o.id),
            kind,
            side: side(o.side),
            price: at,
            qty,
            label,
            pnl: None,
            draggable: o.order_type != OrderType::Market,
            cancellable: true,
            preview: false,
            pnl_from: None,
        });
        // The exits close the entry, so they trade the other way.
        let exit_side = match o.side {
            TradeSide::Buy => S::Sell,
            TradeSide::Sell => S::Buy,
        };
        let exits = [
            (o.take_profit.as_deref(), K::TakeProfit, "tp"),
            (o.stop_loss.as_deref(), K::StopLoss, "sl"),
        ];
        for (price, kind, tag) in exits {
            let Some(price) = price else { continue };
            lines.push(TradingLine {
                id: format!("{ORD}{}:{tag}", o.id),
                kind,
                side: exit_side,
                price: number(price),
                qty,
                label: None,
                pnl: None,
                draggable: false,
                cancellable: false,
                preview: false,
                pnl_from: Some(at),
            });
        }
    }
    lines
}

fn decimal(field: &str, text: &str) -> FfiResult<Decimal> {
    let cleaned: String = text.trim().chars().filter(|c| !c.is_whitespace()).collect();
    Decimal::from_str(&cleaned.replace(',', "."))
        .map_err(|_| FfiError::invalid(format!("{field}: not a number")))
}

fn optional(field: &str, text: Option<String>) -> FfiResult<Option<Decimal>> {
    text.filter(|t| !t.trim().is_empty())
        .map(|t| decimal(field, &t))
        .transpose()
}

fn order_request(t: &OrderTicket) -> FfiResult<OrderRequest> {
    let symbol = parse_symbol(&t.symbol)?;
    let quantity = decimal("quantity", &t.quantity)?;
    let limit = optional("limit_price", t.limit_price.clone())?;
    let stop = optional("stop_price", t.stop_price.clone())?;
    let need = |v: Option<Decimal>, field: &str| {
        v.ok_or_else(|| FfiError::invalid(format!("{field} is needed for this order type")))
    };
    let side = t.side.into();
    let mut order = match t.order_type {
        OrderType::Market => OrderRequest::market(symbol, side, quantity),
        OrderType::Limit => {
            OrderRequest::limit(symbol, side, quantity, need(limit, "limit_price")?)
        }
        OrderType::Stop => OrderRequest::stop(symbol, side, quantity, need(stop, "stop_price")?),
        OrderType::StopLimit => OrderRequest::stop_limit(
            symbol,
            side,
            quantity,
            need(stop, "stop_price")?,
            need(limit, "limit_price")?,
        ),
    };
    let take_profit = optional("take_profit", t.take_profit.clone())?;
    let stop_loss = optional("stop_loss", t.stop_loss.clone())?;
    if take_profit.is_some() || stop_loss.is_some() {
        order = order.with_bracket(take_profit, stop_loss);
    }
    if t.reduce_only {
        order = order.reduce_only();
    }
    if t.day {
        order = order.day();
    }
    Ok(order)
}

fn cancel_reason(reason: CancelReason) -> &'static str {
    match reason {
        CancelReason::User => "Cancelled.",
        CancelReason::Oco => "Cancelled: the other order of the pair filled.",
        CancelReason::Expired => "Expired at the end of the day.",
        CancelReason::InsufficientMargin => "Cancelled: not enough margin.",
        CancelReason::ShortingDisabled => "Cancelled: short positions are off for this account.",
        CancelReason::PositionClosed => "Cancelled: the position was closed.",
        CancelReason::Liquidation => "Cancelled by a liquidation.",
    }
}

fn order_info(o: Order) -> OrderInfo {
    let role = match o.leg {
        Some(BracketLeg::TakeProfit) => OrderRole::TakeProfit,
        Some(BracketLeg::StopLoss) => OrderRole::StopLoss,
        None if o.reduce_only => match o.kind {
            OrderKind::Limit { .. } => OrderRole::TakeProfit,
            OrderKind::Stop { .. } | OrderKind::StopLimit { .. } => OrderRole::StopLoss,
            OrderKind::Market => OrderRole::Entry,
        },
        None => OrderRole::Entry,
    };
    OrderInfo {
        id: o.id.0,
        symbol: o.symbol.to_string(),
        side: o.side.into(),
        quantity: o.quantity.normalize().to_string(),
        filled_quantity: o.filled_quantity.normalize().to_string(),
        order_type: match o.kind {
            OrderKind::Market => OrderType::Market,
            OrderKind::Limit { .. } => OrderType::Limit,
            OrderKind::Stop { .. } => OrderType::Stop,
            OrderKind::StopLimit { .. } => OrderType::StopLimit,
        },
        limit_price: o.kind.limit_price().map(|d| d.normalize().to_string()),
        stop_price: o.kind.stop_price().map(|d| d.normalize().to_string()),
        triggered: o.triggered,
        role,
        reduce_only: o.reduce_only,
        day: o.time_in_force == TimeInForce::Day,
        take_profit: o
            .bracket
            .and_then(|b| b.take_profit)
            .map(|d| d.normalize().to_string()),
        stop_loss: o
            .bracket
            .and_then(|b| b.stop_loss)
            .map(|d| d.normalize().to_string()),
        parent: o.parent.map(|p| p.0),
        created_at: o.created_at,
    }
}

fn fill_info(time: i64, f: Fill) -> FillInfo {
    FillInfo {
        id: f.id.0,
        order_id: f.order_id.map(|o| o.0),
        time,
        symbol: f.symbol.to_string(),
        side: f.side.into(),
        quantity: f.quantity.normalize().to_string(),
        price: f.price.normalize().to_string(),
        commission: f.commission.normalize().to_string(),
        realized_pnl: f.realized_pnl.normalize().to_string(),
        position_after: f.position_after.normalize().to_string(),
        liquidation: f.liquidation,
    }
}

impl From<PaperAccount> for PaperAccountInfo {
    fn from(a: PaperAccount) -> Self {
        let s = |d: Decimal| d.normalize().to_string();
        Self {
            id: a.id,
            name: a.name,
            currency: a.config.currency.clone(),
            created_at: a.created_at,
            starting_balance: s(a.config.starting_balance),
            leverage: s(a.config.leverage),
            commission_percent: s(a.config.commission.percent),
            allow_short: a.config.allow_short,
            balance: s(a.summary.balance),
            equity: s(a.summary.equity),
            unrealized_pnl: s(a.summary.unrealized_pnl),
            margin_used: s(a.summary.margin_used),
            free_margin: s(a.summary.free_margin),
            realized_pnl: s(a.summary.stats.realized_pnl),
            commission_paid: s(a.summary.stats.commission),
            fill_count: a.summary.stats.fills,
            positions: a
                .positions
                .into_iter()
                .map(|p| PositionInfo {
                    symbol: p.position.symbol.to_string(),
                    quantity: s(p.position.quantity),
                    average_price: s(p.position.average_price),
                    mark_price: s(p.mark_price),
                    unrealized_pnl: s(p.unrealized_pnl),
                    notional: s(p.notional),
                    opened_at: p.position.opened_at,
                })
                .collect(),
            orders: a.orders.into_iter().map(order_info).collect(),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::TradeLineAction;

    fn account() -> PaperAccountInfo {
        PaperAccountInfo {
            id: "a1".into(),
            name: "Main".into(),
            currency: "USD".into(),
            created_at: 0,
            starting_balance: "10000".into(),
            leverage: "1".into(),
            commission_percent: "0".into(),
            allow_short: true,
            balance: "10000".into(),
            equity: "10000".into(),
            unrealized_pnl: "0".into(),
            margin_used: "0".into(),
            free_margin: "10000".into(),
            realized_pnl: "0".into(),
            commission_paid: "0".into(),
            fill_count: 0,
            positions: vec![PositionInfo {
                symbol: "BINANCE:BTCUSDT".into(),
                quantity: "-0.5".into(),
                average_price: "48000".into(),
                mark_price: "47000".into(),
                unrealized_pnl: "500".into(),
                notional: "23500".into(),
                opened_at: 0,
            }],
            orders: vec![
                order(
                    7,
                    OrderType::Limit,
                    Some("46000"),
                    None,
                    OrderRole::TakeProfit,
                    TradeSide::Buy,
                ),
                order(
                    8,
                    OrderType::StopLimit,
                    Some("49100"),
                    Some("49000"),
                    OrderRole::Entry,
                    TradeSide::Sell,
                ),
                order(
                    9,
                    OrderType::Market,
                    None,
                    None,
                    OrderRole::Entry,
                    TradeSide::Buy,
                ),
            ],
        }
    }

    fn order(
        id: u64,
        order_type: OrderType,
        limit: Option<&str>,
        stop: Option<&str>,
        role: OrderRole,
        side: TradeSide,
    ) -> OrderInfo {
        OrderInfo {
            id,
            symbol: "BINANCE:BTCUSDT".into(),
            side,
            quantity: "0.5".into(),
            filled_quantity: "0.1".into(),
            order_type,
            limit_price: limit.map(Into::into),
            stop_price: stop.map(Into::into),
            triggered: false,
            role,
            reduce_only: role != OrderRole::Entry,
            day: false,
            take_profit: None,
            stop_loss: None,
            parent: None,
            created_at: 0,
        }
    }

    #[test]
    fn price_strings_drop_binary_noise() {
        assert_eq!(price_string(0.1 + 0.2), "0.3");
        assert_eq!(price_string(48243.01), "48243.01");
        assert_eq!(price_string(100.0), "100");
        assert_eq!(price_string(-2.5), "-2.5");
        assert_eq!(price_string(0.000012345), "0.000012345");
        assert_eq!(price_string(f64::NAN), "0");
    }

    #[test]
    fn lines_show_the_position_and_priced_orders() {
        let lines = account_lines(&account(), "BINANCE:BTCUSDT", None);
        assert_eq!(
            lines.len(),
            3,
            "the market order has no line without a price"
        );
        assert_eq!(lines[0].id, "pos:BINANCE:BTCUSDT");
        assert_eq!(lines[0].side, candela_chart::TradeSide::Sell);
        assert_eq!(lines[0].qty, 0.5);
        assert_eq!(lines[0].pnl, Some(500.0));
        assert_eq!(lines[1].kind, candela_chart::TradingLineKind::TakeProfit);
        assert_eq!(lines[1].label, None);
        assert_eq!(lines[1].qty, 0.4, "the remaining quantity");
        assert_eq!(lines[2].id, "ord:8");
        assert_eq!(
            lines[2].price, 49000.0,
            "an untriggered stop-limit sits at its stop"
        );
        assert_eq!(lines[2].label.as_deref(), Some("SELL STP LMT"));
        assert!(account_lines(&account(), "BINANCE:ETHUSDT", None).is_empty());
    }

    #[test]
    fn a_waiting_market_order_sits_at_the_last_price_with_its_exits() {
        let mut acct = account();
        let market = acct.orders.last_mut().unwrap();
        market.take_profit = Some("51000".into());
        market.stop_loss = Some("49500".into());
        assert!(has_waiting_market_order(&acct, "BINANCE:BTCUSDT"));
        assert!(!has_waiting_market_order(&acct, "BINANCE:ETHUSDT"));
        let lines = account_lines(&acct, "BINANCE:BTCUSDT", Some(50000.0));
        assert_eq!(lines.len(), 6);
        let entry = &lines[3];
        assert_eq!(entry.id, "ord:9");
        assert_eq!(entry.price, 50000.0);
        assert_eq!(entry.label.as_deref(), Some("BUY MKT"));
        assert!(!entry.draggable, "a market order has no price to move");
        assert!(entry.cancellable);
        let (tp, sl) = (&lines[4], &lines[5]);
        assert_eq!(tp.id, "ord:9:tp");
        assert_eq!(tp.kind, candela_chart::TradingLineKind::TakeProfit);
        assert_eq!(tp.side, candela_chart::TradeSide::Sell);
        assert_eq!(tp.price, 51000.0);
        assert_eq!(tp.qty, 0.4);
        assert_eq!(
            tp.pnl_from,
            Some(50000.0),
            "the P&L at the exit, from the entry"
        );
        assert!(!tp.draggable && !tp.cancellable, "not an order yet");
        assert_eq!(sl.id, "ord:9:sl");
        assert_eq!(sl.kind, candela_chart::TradingLineKind::StopLoss);
        assert_eq!(sl.price, 49500.0);
        // Nothing on them turns into a request for another order.
        assert!(matches!(
            line_request(
                &acct,
                TradeLineAction::Cancel {
                    id: "ord:9:tp".into()
                }
            ),
            LineRequest::None { .. }
        ));
    }

    #[test]
    fn a_limit_entry_shows_the_exits_it_will_place() {
        let mut acct = account();
        let entry = acct.orders.iter_mut().find(|o| o.id == 8).unwrap();
        entry.stop_loss = Some("49800".into());
        let lines = account_lines(&acct, "BINANCE:BTCUSDT", None);
        let sl = lines.iter().find(|l| l.id == "ord:8:sl").unwrap();
        assert_eq!(
            sl.side,
            candela_chart::TradeSide::Buy,
            "exits a short entry"
        );
        assert_eq!(sl.pnl_from, Some(49000.0));
        assert!(lines.iter().all(|l| l.id != "ord:8:tp"));
    }

    #[test]
    fn moving_a_stop_limit_keeps_its_offset() {
        let r = line_request(
            &account(),
            TradeLineAction::Move {
                id: "ord:8".into(),
                price: 49500.0,
            },
        );
        assert_eq!(
            r,
            LineRequest::Modify {
                order_id: 8,
                limit_price: Some("49600".into()),
                stop_price: Some("49500".into()),
            }
        );
    }

    #[test]
    fn cancel_closes_positions_and_cancels_orders() {
        let a = account();
        let cancel = |id: &str| line_request(&a, TradeLineAction::Cancel { id: id.into() });
        assert_eq!(cancel("ord:7"), LineRequest::Cancel { order_id: 7 });
        assert_eq!(
            cancel("pos:BINANCE:BTCUSDT"),
            LineRequest::Close {
                symbol: "BINANCE:BTCUSDT".into()
            }
        );
        assert!(matches!(cancel("alert:1"), LineRequest::None { .. }));
        let gone = line_request(
            &a,
            TradeLineAction::Move {
                id: "ord:99".into(),
                price: 1.0,
            },
        );
        assert!(matches!(gone, LineRequest::None { .. }));
    }

    #[test]
    fn brackets_move_an_existing_exit_or_place_one() {
        let a = account();
        let tp = line_request(
            &a,
            TradeLineAction::CreateBracket {
                id: "pos:BINANCE:BTCUSDT".into(),
                take_profit: true,
                price: 45000.0,
            },
        );
        assert_eq!(
            tp,
            LineRequest::Modify {
                order_id: 7,
                limit_price: Some("45000".into()),
                stop_price: None,
            }
        );
        let sl = line_request(
            &a,
            TradeLineAction::CreateBracket {
                id: "pos:BINANCE:BTCUSDT".into(),
                take_profit: false,
                price: 50000.0,
            },
        );
        let LineRequest::Exit { ticket } = sl else {
            panic!("expected a new exit, got {sl:?}");
        };
        assert_eq!(ticket.side, TradeSide::Buy, "a short exits with a buy");
        assert_eq!(ticket.quantity, "0.5");
        assert_eq!(ticket.order_type, OrderType::Stop);
        assert_eq!(ticket.stop_price.as_deref(), Some("50000"));
        assert!(ticket.reduce_only);
    }

    #[test]
    fn tickets_become_requests() {
        let mut t = OrderTicket {
            symbol: "BINANCE:BTCUSDT".into(),
            side: TradeSide::Buy,
            quantity: "0,25".into(),
            order_type: OrderType::Limit,
            limit_price: Some("47 000.5".into()),
            stop_price: None,
            take_profit: Some("50000".into()),
            stop_loss: Some("".into()),
            reduce_only: false,
            day: true,
        };
        let r = order_request(&t).unwrap();
        assert_eq!(r.quantity, Decimal::from_str("0.25").unwrap());
        assert_eq!(
            r.kind.limit_price(),
            Some(Decimal::from_str("47000.5").unwrap())
        );
        assert_eq!(r.time_in_force, TimeInForce::Day);
        let bracket = r.bracket.unwrap();
        assert_eq!(bracket.take_profit, Some(Decimal::from(50000)));
        assert_eq!(bracket.stop_loss, None);
        t.order_type = OrderType::StopLimit;
        assert!(order_request(&t).is_err(), "a stop-limit needs its stop");
        t.quantity = "abc".into();
        assert!(order_request(&t).is_err());
    }
}
