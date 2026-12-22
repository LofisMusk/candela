//! Pine `strategy.*`: settings from `strategy()`, the broker emulator that
//! executes orders through `candela-paper`, and the strategy tester report.
//!
//! The split of work:
//!
//! * [`broker`] owns Pine's order semantics (order ids, pyramiding, reversals,
//!   `strategy.exit` brackets and trailing stops, OCA groups) and the trade
//!   list. It walks each bar along the same intrabar path as the paper engine
//!   ([`candela_paper::intrabar_path`]) to decide *when* and *at what price*
//!   an order executes.
//! * The paper [`candela_paper::Engine`] executes every fill and keeps the
//!   ledger: commission, margin checks, liquidation, cash and equity.
//! * [`report`] turns the trade list and the per-bar equity into a
//!   renderer-independent [`StrategyReport`].
//!
//! Where these semantics may differ from TradingView's broker emulator is
//! documented in `docs/pine.md` (section "Strategies").

pub(crate) mod broker;
pub mod report;
mod risk;

use serde::{Deserialize, Serialize};

pub use report::{EquityPoint, OrderFill, PerfColumn, Performance, StrategyReport, TradeReport};

/// How `strategy()`'s `default_qty_value` is interpreted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QtyType {
    /// `strategy.fixed`: a number of contracts/shares/units.
    #[default]
    Fixed,
    /// `strategy.cash`: an amount of money in the account currency.
    Cash,
    /// `strategy.percent_of_equity`: percent of the current equity.
    PercentOfEquity,
}

impl QtyType {
    fn from_pine(s: &str) -> Option<QtyType> {
        Some(match s {
            "fixed" => QtyType::Fixed,
            "cash" => QtyType::Cash,
            "percent_of_equity" => QtyType::PercentOfEquity,
            _ => return None,
        })
    }
}

/// How `strategy()`'s `commission_value` is interpreted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommissionType {
    /// `strategy.commission.percent`: percent of the order value.
    #[default]
    Percent,
    /// `strategy.commission.cash_per_contract`: money per contract/share/unit.
    CashPerContract,
    /// `strategy.commission.cash_per_order`: money per order.
    CashPerOrder,
}

impl CommissionType {
    fn from_pine(s: &str) -> Option<CommissionType> {
        Some(match s {
            "percent" => CommissionType::Percent,
            "cash_per_contract" => CommissionType::CashPerContract,
            "cash_per_order" => CommissionType::CashPerOrder,
            _ => return None,
        })
    }
}

/// Strategy settings: the `strategy()` arguments, which the host may
/// override ("Properties" in the strategy tester) with
/// [`crate::Runtime::set_strategy_props`]. Field names follow the Pine
/// arguments; JSON uses camelCase and every field is optional.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StrategyProps {
    /// `initial_capital`, in the account currency.
    pub initial_capital: f64,
    /// `currency`: `"NONE"` means the symbol's currency. Only a label: there
    /// is no FX conversion.
    pub currency: String,
    /// `default_qty_type`.
    pub default_qty_type: QtyType,
    /// `default_qty_value`.
    pub default_qty_value: f64,
    /// `pyramiding`: entries allowed in the same direction (`0` counts as `1`).
    pub pyramiding: u32,
    /// `commission_type`.
    pub commission_type: CommissionType,
    /// `commission_value`.
    pub commission_value: f64,
    /// `slippage` in ticks, applied to market and stop fills.
    pub slippage: u32,
    /// `margin_long` in percent (`100` = no leverage).
    pub margin_long: f64,
    /// `margin_short` in percent.
    pub margin_short: f64,
    /// `process_orders_on_close`: also try to fill orders at the bar close,
    /// right after the script ran.
    pub process_orders_on_close: bool,
    /// `calc_on_every_tick` (stored; historical bars are always computed once).
    pub calc_on_every_tick: bool,
    /// `calc_on_order_fills` (stored, not supported: the script runs once per bar).
    pub calc_on_order_fills: bool,
    /// `close_entries_rule`: `"FIFO"` or `"ANY"` (see `docs/pine.md`).
    pub close_entries_rule: String,
    /// `backtest_fill_limits_assumption`: ticks the price must move past a
    /// limit price before the limit order fills.
    pub backtest_fill_limits_assumption: u32,
    /// `risk_free_rate` in percent per year (Sharpe and Sortino ratios).
    pub risk_free_rate: f64,
    /// Smallest quantity step for sizes computed from `strategy.cash` and
    /// `strategy.percent_of_equity` (rounded down). `None`: `1` for
    /// `syminfo.type` stock, fund, dr, index and futures, `1e-8` otherwise.
    /// Candela extension (Pine uses `syminfo.mincontract`).
    pub qty_step: Option<f64>,
}

impl Default for StrategyProps {
    fn default() -> Self {
        Self {
            initial_capital: 1_000_000.0,
            currency: "NONE".to_owned(),
            default_qty_type: QtyType::Fixed,
            default_qty_value: 1.0,
            pyramiding: 0,
            commission_type: CommissionType::Percent,
            commission_value: 0.0,
            slippage: 0,
            margin_long: 100.0,
            margin_short: 100.0,
            process_orders_on_close: false,
            calc_on_every_tick: false,
            calc_on_order_fills: false,
            close_entries_rule: "FIFO".to_owned(),
            backtest_fill_limits_assumption: 0,
            risk_free_rate: 2.0,
            qty_step: None,
        }
    }
}

impl StrategyProps {
    /// Reads the `strategy()` arguments known at compile time.
    pub(crate) fn from_props(props: &[crate::Prop]) -> Result<StrategyProps, String> {
        use crate::Lit;
        let mut s = StrategyProps::default();
        let num = |l: &Lit| match l {
            Lit::Int(i) => Some(*i as f64),
            Lit::Float(f) => Some(*f),
            _ => None,
        };
        for p in props {
            let v = &p.value;
            if matches!(v, Lit::Na) {
                continue;
            }
            let bad = || format!("Invalid value for the 'strategy()' argument '{}'", p.name);
            let count = |x: f64| {
                if x >= 0.0 && x.fract() == 0.0 && x <= f64::from(u32::MAX) {
                    Ok(x as u32)
                } else {
                    Err(bad())
                }
            };
            match (p.name.as_str(), v) {
                ("initial_capital", l) => {
                    s.initial_capital = num(l).filter(|x| *x > 0.0).ok_or_else(bad)?
                }
                ("currency", Lit::Str(c)) => s.currency = c.clone(),
                ("default_qty_type", Lit::Str(t)) => {
                    s.default_qty_type = QtyType::from_pine(t).ok_or_else(bad)?
                }
                ("default_qty_value", l) => {
                    s.default_qty_value = num(l).filter(|x| *x > 0.0).ok_or_else(bad)?
                }
                ("pyramiding", l) => s.pyramiding = count(num(l).ok_or_else(bad)?)?,
                ("commission_type", Lit::Str(t)) => {
                    s.commission_type = CommissionType::from_pine(t).ok_or_else(bad)?
                }
                ("commission_value", l) => {
                    s.commission_value = num(l).filter(|x| *x >= 0.0).ok_or_else(bad)?
                }
                ("slippage", l) => s.slippage = count(num(l).ok_or_else(bad)?)?,
                ("margin_long", l) => {
                    s.margin_long = num(l).filter(|x| *x >= 0.0).ok_or_else(bad)?
                }
                ("margin_short", l) => {
                    s.margin_short = num(l).filter(|x| *x >= 0.0).ok_or_else(bad)?
                }
                ("process_orders_on_close", Lit::Bool(b)) => s.process_orders_on_close = *b,
                ("calc_on_every_tick", Lit::Bool(b)) => s.calc_on_every_tick = *b,
                ("calc_on_order_fills", Lit::Bool(b)) => s.calc_on_order_fills = *b,
                ("close_entries_rule", Lit::Str(r)) => {
                    if r != "FIFO" && r != "ANY" {
                        return Err(bad());
                    }
                    s.close_entries_rule = r.clone();
                }
                ("backtest_fill_limits_assumption", l) => {
                    s.backtest_fill_limits_assumption = count(num(l).ok_or_else(bad)?)?
                }
                ("risk_free_rate", l) => s.risk_free_rate = num(l).ok_or_else(bad)?,
                _ => {}
            }
        }
        Ok(s)
    }
}

/// `strategy.*` commands (functions without a result).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StratCmd {
    Entry,
    Order,
    Exit,
    Close,
    CloseAll,
    Cancel,
    CancelAll,
    AllowEntryIn,
    MaxPositionSize,
    MaxDrawdown,
    MaxIntradayLoss,
    MaxIntradayFilledOrders,
    MaxConsLossDays,
}

/// `strategy.*` functions with a result that take one number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StratFn {
    /// `strategy.convert_to_account` / `strategy.convert_to_symbol`: the
    /// account is kept in the symbol's currency, so nothing changes.
    Convert,
    /// `strategy.default_entry_qty`
    DefaultEntryQty,
}

/// Fields of `strategy.closedtrades.*` / `strategy.opentrades.*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TradeField {
    EntryPrice,
    EntryBarIndex,
    EntryTime,
    EntryId,
    EntryComment,
    ExitPrice,
    ExitBarIndex,
    ExitTime,
    ExitId,
    ExitComment,
    Size,
    Profit,
    ProfitPercent,
    Commission,
    MaxRunup,
    MaxRunupPercent,
    MaxDrawdown,
    MaxDrawdownPercent,
}

/// Built-in `strategy.*` variables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StratVar {
    PositionSize,
    PositionAvgPrice,
    PositionEntryName,
    Equity,
    NetProfit,
    NetProfitPercent,
    OpenProfit,
    OpenProfitPercent,
    GrossProfit,
    GrossProfitPercent,
    GrossLoss,
    GrossLossPercent,
    ClosedTrades,
    OpenTrades,
    WinTrades,
    LossTrades,
    EvenTrades,
    InitialCapital,
    MaxDrawdown,
    MaxDrawdownPercent,
    MaxRunup,
    MaxRunupPercent,
    MaxContractsHeldAll,
    MaxContractsHeldLong,
    MaxContractsHeldShort,
    AvgTrade,
    AvgTradePercent,
    AvgWinningTrade,
    AvgWinningTradePercent,
    AvgLosingTrade,
    AvgLosingTradePercent,
    AccountCurrency,
    ClosedTradesFirstIndex,
    MarginLiquidationPrice,
    CapitalHeld,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Lit, Prop};

    fn prop(name: &str, value: Lit) -> Prop {
        Prop {
            name: name.to_owned(),
            value,
        }
    }

    #[test]
    fn props_from_strategy_arguments() {
        let s = StrategyProps::from_props(&[
            prop("title", Lit::Str("x".into())),
            prop("initial_capital", Lit::Int(5000)),
            prop("default_qty_type", Lit::Str("percent_of_equity".into())),
            prop("default_qty_value", Lit::Float(10.0)),
            prop("pyramiding", Lit::Int(3)),
            prop("commission_type", Lit::Str("cash_per_order".into())),
            prop("commission_value", Lit::Float(1.5)),
            prop("slippage", Lit::Int(2)),
            prop("margin_long", Lit::Int(50)),
            prop("process_orders_on_close", Lit::Bool(true)),
            prop("close_entries_rule", Lit::Str("ANY".into())),
            prop("currency", Lit::Na),
        ])
        .unwrap();
        assert_eq!(s.initial_capital, 5000.0);
        assert_eq!(s.default_qty_type, QtyType::PercentOfEquity);
        assert_eq!(s.default_qty_value, 10.0);
        assert_eq!(s.pyramiding, 3);
        assert_eq!(s.commission_type, CommissionType::CashPerOrder);
        assert_eq!(s.commission_value, 1.5);
        assert_eq!(s.slippage, 2);
        assert_eq!(s.margin_long, 50.0);
        assert_eq!(s.margin_short, 100.0);
        assert!(s.process_orders_on_close);
        assert_eq!(s.close_entries_rule, "ANY");
        assert_eq!(s.currency, "NONE");

        assert!(StrategyProps::from_props(&[prop("pyramiding", Lit::Int(-1))]).is_err());
        assert!(
            StrategyProps::from_props(&[prop("close_entries_rule", Lit::Str("LIFO".into()))])
                .is_err()
        );
        assert!(StrategyProps::from_props(&[prop("initial_capital", Lit::Int(0))]).is_err());
    }

    #[test]
    fn props_json_is_camel_case_and_optional() {
        let s: StrategyProps =
            serde_json::from_str(r#"{"initialCapital": 100, "defaultQtyType": "cash"}"#).unwrap();
        assert_eq!(s.initial_capital, 100.0);
        assert_eq!(s.default_qty_type, QtyType::Cash);
        assert_eq!(s.pyramiding, 0);
    }
}
