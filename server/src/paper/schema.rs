//! OpenAPI schemas of `candela-paper` wire types.
//!
//! The engine crate does not depend on utoipa, so these types mirror its JSON
//! for the spec only; handlers serialise the engine types themselves. The
//! tests below round-trip real engine values through every mirror, so a field
//! added to the engine and missing here fails the build's tests.
//!
//! Decimals are JSON **strings** (`"10000.5"`) in responses. Requests accept
//! strings (recommended: exact) or JSON numbers.

#![allow(dead_code)] // Fields exist for the schema only.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Commission per order: all parts are added, then clamped to
/// `[minimum, maximum]` per order (charged incrementally over partial fills).
#[derive(Serialize, Deserialize, ToSchema)]
#[schema(as = PaperCommission)]
pub struct CommissionSchema {
    /// Fixed amount per order. Default `"0"`.
    #[serde(default)]
    #[schema(example = "1")]
    pub per_order: String,
    /// Amount per unit (share, coin, contract) filled. Default `"0"`.
    #[serde(default)]
    #[schema(example = "0")]
    pub per_unit: String,
    /// Percent of filled notional; `"0.1"` = 0.1 %. Default `"0"`.
    #[serde(default)]
    #[schema(example = "0.1")]
    pub percent: String,
    /// Minimum per order with at least one fill. Default `"0"`.
    #[serde(default)]
    #[schema(example = "0")]
    pub minimum: String,
    /// Optional cap per order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum: Option<String>,
}

/// Slippage against the trader on market and stop fills (never on limits):
/// `{"type":"none"}`, `{"type":"ticks","ticks":2}` or
/// `{"type":"percent","percent":"0.05"}`.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
#[schema(as = PaperSlippage)]
pub enum SlippageSchema {
    None,
    Ticks { ticks: u32 },
    Percent { percent: String },
}

/// Settings of a paper account (`candela_paper::AccountConfig`).
#[derive(Serialize, Deserialize, ToSchema)]
#[schema(as = PaperAccountConfig)]
pub struct AccountConfigSchema {
    /// Account currency, 1–10 characters `A-Z0-9`. Every symbol is treated as
    /// quoted in it (no FX conversion).
    #[schema(example = "USD")]
    pub currency: String,
    /// Balance at opening and after a reset without an explicit balance.
    #[schema(example = "10000")]
    pub starting_balance: String,
    /// Default: no commission.
    #[serde(default)]
    #[schema(value_type = Option<CommissionSchema>)]
    pub commission: Option<CommissionSchema>,
    /// `1`–`1000`. Default `"1"`. Initial margin = notional / leverage.
    #[serde(default)]
    #[schema(example = "1")]
    pub leverage: Option<String>,
    /// Fraction of the used margin in `[0, 1)`: the account is liquidated
    /// when equity <= margin used x this. Default `"0.5"`.
    #[serde(default)]
    #[schema(example = "0.5")]
    pub maintenance_margin: Option<String>,
    /// Default `true`.
    #[serde(default)]
    pub allow_short: Option<bool>,
    /// Default `{"type":"none"}`.
    #[serde(default)]
    pub slippage: Option<SlippageSchema>,
    /// Optional partial fills: an order fills at most this fraction (`(0, 1]`)
    /// of each bar's or trade's volume. Omit to fill completely.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_limit: Option<String>,
}

/// `buy` or `sell`.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = PaperSide)]
pub enum SideSchema {
    Buy,
    Sell,
}

/// `gtc` (default) or `day` (expires at the end of the instrument's session,
/// see docs/api-paper.md).
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = PaperTimeInForce)]
pub enum TimeInForceSchema {
    Gtc,
    Day,
}

/// Order type and prices: `{"type":"market"}`,
/// `{"type":"limit","limit_price":"100"}`, `{"type":"stop","stop_price":"90"}`
/// or `{"type":"stop_limit","stop_price":"90","limit_price":"89.5"}`. Prices
/// are rounded to the instrument's tick size.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
#[schema(as = PaperOrderKind)]
pub enum OrderKindSchema {
    Market,
    Limit {
        limit_price: String,
    },
    Stop {
        stop_price: String,
    },
    StopLimit {
        stop_price: String,
        limit_price: String,
    },
}

/// Take-profit (limit) and/or stop-loss (stop) legs created when the entry
/// fills; reduce-only and OCO-linked.
#[derive(Serialize, Deserialize, ToSchema)]
#[schema(as = PaperBracket)]
pub struct BracketSchema {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(example = "110")]
    pub take_profit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(example = "95")]
    pub stop_loss: Option<String>,
}

/// A new order (`candela_paper::OrderRequest`).
#[derive(Serialize, Deserialize, ToSchema)]
#[schema(as = PaperOrderRequest)]
pub struct OrderRequestSchema {
    /// `PROVIDER:TICKER`; must resolve to a known instrument.
    #[schema(example = "BINANCE:BTCUSDT")]
    pub symbol: String,
    pub side: SideSchema,
    #[schema(example = "0.5")]
    pub quantity: String,
    pub kind: OrderKindSchema,
    /// Default `gtc`.
    #[serde(default)]
    pub time_in_force: Option<TimeInForceSchema>,
    /// Default `false`.
    #[serde(default)]
    pub reduce_only: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bracket: Option<BracketSchema>,
    /// Free text shown with the order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}

/// `POST …/orders`: an order, and optionally a journal note for it.
#[derive(Serialize, Deserialize, ToSchema)]
#[schema(as = PaperPlaceOrder)]
pub struct PlaceOrderSchema {
    #[serde(flatten)]
    pub order: OrderRequestSchema,
    /// Makes a journal entry of the trade: its fills, and those of the take
    /// profit and stop loss it places, are added to the entry as they happen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub journal: Option<crate::journal::orders::OrderNote>,
}

/// Change of an open order; omitted fields stay. Quantity is the new total
/// (must exceed the filled quantity).
#[derive(Serialize, Deserialize, ToSchema)]
#[schema(as = PaperOrderModify)]
pub struct OrderModifySchema {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_price: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_price: Option<String>,
}

/// `take_profit` or `stop_loss`.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = PaperBracketLeg)]
pub enum BracketLegSchema {
    TakeProfit,
    StopLoss,
}

/// An open order (`candela_paper::Order`).
#[derive(Serialize, Deserialize, ToSchema)]
#[schema(as = PaperOrder)]
pub struct OrderSchema {
    /// Per account, never reused.
    #[schema(example = 1)]
    pub id: u64,
    pub symbol: String,
    pub side: SideSchema,
    /// Total quantity.
    pub quantity: String,
    pub filled_quantity: String,
    /// Sum of `quantity x price` of the fills so far.
    pub filled_notional: String,
    /// Commission charged so far.
    pub commission: String,
    pub kind: OrderKindSchema,
    /// A stop-limit whose stop was hit (now resting as a limit).
    pub triggered: bool,
    pub time_in_force: TimeInForceSchema,
    pub reduce_only: bool,
    /// Bracket to create when this entry fills.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bracket: Option<BracketSchema>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// Entry order of a bracket leg.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leg: Option<BracketLegSchema>,
    /// OCO group (the id of its first order): a fill reduces the others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oco_group: Option<u64>,
    /// UTC ms.
    pub created_at: i64,
}

/// An execution (`candela_paper::Fill`).
#[derive(Serialize, Deserialize, ToSchema)]
#[schema(as = PaperFillData)]
pub struct FillSchema {
    /// Per account, never reused (also not after a reset); journal entries
    /// reference fills by `(account, id)`.
    pub id: u64,
    /// `null`/omitted for liquidation fills.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_id: Option<u64>,
    pub symbol: String,
    pub side: SideSchema,
    pub quantity: String,
    /// After slippage.
    pub price: String,
    pub commission: String,
    /// P&L realised by this fill, before commission.
    pub realized_pnl: String,
    /// Signed position quantity after the fill.
    pub position_after: String,
    pub liquidation: bool,
    /// `true` for a fill read from another platform's trading history
    /// (`POST /imports/paper`); omitted otherwise.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub imported: bool,
}

/// Why an order was cancelled.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = PaperCancelReason)]
pub enum CancelReasonSchema {
    User,
    Oco,
    Expired,
    InsufficientMargin,
    ShortingDisabled,
    PositionClosed,
    Liquidation,
}

/// Tick size and contract multiplier of a symbol in an account.
#[derive(Serialize, Deserialize, ToSchema)]
#[schema(as = PaperSymbolSpec)]
pub struct SymbolSpecSchema {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick_size: Option<String>,
    pub multiplier: String,
}

/// Something that happened to an account (`candela_paper::Event`), tagged by
/// `type`. The ledger is the fold of these events.
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
#[schema(as = PaperEvent)]
pub enum EventSchema {
    AccountOpened {
        config: AccountConfigSchema,
    },
    ConfigChanged {
        config: AccountConfigSchema,
    },
    AccountReset {
        starting_balance: String,
    },
    /// Deposit (positive) or withdrawal (negative).
    BalanceAdjusted {
        amount: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    SymbolRegistered {
        symbol: String,
        spec: SymbolSpecSchema,
    },
    OrderAccepted {
        order: OrderSchema,
    },
    OrderModified {
        order_id: u64,
        quantity: String,
        kind: OrderKindSchema,
    },
    OrderTriggered {
        order_id: u64,
    },
    OrderCancelled {
        order_id: u64,
        reason: CancelReasonSchema,
    },
    Filled {
        fill: FillSchema,
    },
    Liquidated {
        symbol: String,
        price: String,
        equity: String,
        margin_used: String,
        maintenance_margin: String,
    },
}

/// One entry of an account's event log.
#[derive(Serialize, Deserialize, ToSchema)]
#[schema(as = PaperEventRecord)]
pub struct EventRecordSchema {
    /// Starts at 1, no gaps.
    pub seq: u64,
    /// UTC ms: the command time, or the price time for fills.
    pub time: i64,
    pub event: EventSchema,
}

/// Lifetime totals since opening or the last reset.
#[derive(Serialize, Deserialize, ToSchema)]
#[schema(as = PaperAccountStats)]
pub struct AccountStatsSchema {
    pub realized_pnl: String,
    pub commission: String,
    /// Deposits minus withdrawals.
    pub net_deposits: String,
    pub fills: u64,
    pub liquidations: u64,
}

/// Account valuation at the last prices seen.
#[derive(Serialize, Deserialize, ToSchema)]
#[schema(as = PaperAccountSummary)]
pub struct AccountSummarySchema {
    pub currency: String,
    /// Cash: deposits + realised P&L - commission.
    pub balance: String,
    pub unrealized_pnl: String,
    /// Balance + unrealised P&L.
    pub equity: String,
    /// Notional of open positions / leverage.
    pub margin_used: String,
    /// Margin used x maintenance fraction; liquidation at or below it.
    pub maintenance_margin: String,
    /// Equity - margin used.
    pub free_margin: String,
    /// Equity / margin used (`"2"` = 200 %); `null` without positions.
    pub margin_level: Option<String>,
    pub stats: AccountStatsSchema,
}

/// A netted position.
#[derive(Serialize, Deserialize, ToSchema)]
#[schema(as = PaperPositionData)]
pub struct PositionSchema {
    pub symbol: String,
    /// Signed: positive long, negative short.
    pub quantity: String,
    pub average_price: String,
    /// UTC ms.
    pub opened_at: i64,
}

/// A position valued at the last price.
#[derive(Serialize, Deserialize, ToSchema)]
#[schema(as = PaperPosition)]
pub struct PositionViewSchema {
    pub position: PositionSchema,
    /// Last price seen, or the average price when none is known yet (e.g.
    /// right after a server restart).
    pub mark_price: String,
    pub unrealized_pnl: String,
    pub notional: String,
    pub margin: String,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use candela_model::{Bar, Symbol};
    use candela_paper::{
        AccountConfig, CommissionModel, Engine, OrderModify, OrderRequest, Side, Slippage,
        SymbolSpec,
    };
    use rust_decimal::Decimal;
    use serde::de::DeserializeOwned;
    use serde_json::Value;

    use super::*;

    /// `value` survives a trip through its mirror unchanged.
    fn round_trips<M: Serialize + DeserializeOwned>(value: &impl Serialize) {
        let original = serde_json::to_value(value).unwrap();
        let mirror: M = serde_json::from_value(original.clone()).unwrap();
        assert_eq!(serde_json::to_value(mirror).unwrap(), original);
    }

    fn d(v: &str) -> Decimal {
        v.parse().unwrap()
    }

    #[test]
    fn mirrors_match_engine_serialisation() {
        let sym: Symbol = "BINANCE:BTCUSDT".parse().unwrap();
        let mut config = AccountConfig::new("USD", d("10000"));
        config.commission = CommissionModel::percent(d("0.1")).with_maximum(d("5"));
        config.slippage = Slippage::Percent { percent: d("0.05") };
        config.volume_limit = Some(d("0.5"));
        config.leverage = d("10");
        round_trips::<AccountConfigSchema>(&config);
        round_trips::<SlippageSchema>(&Slippage::Ticks { ticks: 2 });
        round_trips::<SlippageSchema>(&Slippage::None);

        let mut e = Engine::new(config, 1).unwrap();
        e.register_symbol(sym.clone(), SymbolSpec::with_tick(d("0.01")), 1)
            .unwrap();
        e.deposit(d("5"), Some("gift".into()), 2).unwrap();
        let request = OrderRequest::limit(sym.clone(), Side::Buy, d("1"), d("100"))
            .with_bracket(Some(d("120")), Some(d("90")))
            .with_tag("t");
        round_trips::<OrderRequestSchema>(&request);
        let entry = e.place_order(request, 3).unwrap();
        e.modify_order(
            entry,
            OrderModify {
                quantity: Some(d("2")),
                ..OrderModify::default()
            },
            4,
        )
        .unwrap();
        round_trips::<OrderModifySchema>(&OrderModify {
            quantity: None,
            limit_price: Some(d("1")),
            stop_price: Some(d("2")),
        });
        let stop_limit =
            OrderRequest::stop_limit(sym.clone(), Side::Sell, d("1"), d("80"), d("79")).day();
        e.place_oco(
            stop_limit,
            OrderRequest::stop(sym.clone(), Side::Sell, d("1"), d("70")),
            5,
        )
        .unwrap();
        e.place_order(OrderRequest::market(sym.clone(), Side::Buy, d("1")), 5)
            .unwrap();
        // Fills the market order and the limit entry, creating bracket legs,
        // then triggers the stop-limit.
        e.on_bar(
            &sym,
            &Bar {
                time: 10,
                open: 101.0,
                high: 101.0,
                low: 79.5,
                close: 79.5,
                volume: 100.0,
            },
        )
        .unwrap();
        for order in e.account().orders() {
            round_trips::<OrderSchema>(order);
        }
        for p in e.positions() {
            round_trips::<PositionViewSchema>(&p);
        }
        round_trips::<AccountSummarySchema>(&e.summary());
        e.cancel_order(entry, 11).ok();
        e.reset(None, 12).unwrap();
        e.set_config(AccountConfig::new("EUR", d("1")), 13).unwrap();
        // Liquidation.
        let mut l = Engine::new(
            {
                let mut c = AccountConfig::new("USD", d("100"));
                c.leverage = d("10");
                c
            },
            1,
        )
        .unwrap();
        l.place_order(OrderRequest::market(sym.clone(), Side::Buy, d("9")), 1)
            .unwrap();
        l.on_price(&sym, 2, d("100"), None).unwrap();
        l.on_price(&sym, 3, d("50"), None).unwrap();

        let mut types = std::collections::BTreeSet::new();
        for record in e.take_events().iter().chain(l.take_events().iter()) {
            round_trips::<EventRecordSchema>(record);
            if let Value::Object(m) = serde_json::to_value(&record.event).unwrap() {
                types.insert(m["type"].as_str().unwrap().to_owned());
            }
        }
        // Every event type was covered.
        assert_eq!(types.len(), 11, "{types:?}");
    }
}
