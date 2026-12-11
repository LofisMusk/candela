//! The strategy tester report: plain serde data, independent of any renderer.
//!
//! Definitions (documented for users in `docs/pine.md`, section "Strategy
//! tester report"):
//!
//! * A trade's `profit` includes the commission of both its entry and exit
//!   share; `profitPercent` is `profit / (entry price x qty x point value)`.
//! * Run-up / drawdown of a trade are the best / worst price excursion while
//!   the trade was open (bar highs and lows along the intrabar path, from the
//!   entry fill to the exit fill), times qty and point value; commission is
//!   not included.
//! * The equity curve is the account equity at every bar close (after the
//!   bar's fills). Max drawdown / run-up are measured on that curve, starting
//!   from the initial capital; their percentages are the largest values of
//!   `drawdown / running peak` and `run-up / running trough`, measured
//!   independently of the money values.
//! * Sharpe and Sortino ratios use calendar-month (UTC) returns of the equity
//!   curve (the first month is measured against the initial capital, the last
//!   month may be partial) and the monthly risk-free rate
//!   `risk_free_rate / 12`. Sharpe = `(mean - rf) / stdev` (population);
//!   Sortino = `(mean - rf) / sqrt(sum(min(0, r - rf)^2) / n)`. Both need at
//!   least two monthly returns and a non-zero denominator, else `null`.
//! * Buy & hold buys `initial_capital` worth of the symbol at the first bar's
//!   close and holds it to the last bar's close (no commission).
//! * Losses (`grossLoss`, `avgLosingTrade`, `largestLosingTrade`) are positive
//!   numbers, as in Pine's `strategy.grossloss`.

use serde::{Deserialize, Serialize};

use super::StrategyProps;

/// One closed or open trade.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeReport {
    /// 1-based trade number (closed trades in closing order, then open trades).
    pub trade_num: u32,
    /// `"long"` or `"short"`.
    pub direction: String,
    /// Still open at the end of the run.
    pub open: bool,
    /// Entry order id.
    pub entry_id: String,
    /// Entry order comment.
    pub entry_comment: String,
    /// Entry bar index.
    pub entry_bar_index: i64,
    /// Entry bar time (UTC ms).
    pub entry_time: i64,
    /// Entry fill price.
    pub entry_price: f64,
    /// Exit order id (`null` while open).
    pub exit_id: Option<String>,
    /// Exit order comment.
    pub exit_comment: Option<String>,
    /// Exit bar index.
    pub exit_bar_index: Option<i64>,
    /// Exit bar time (UTC ms).
    pub exit_time: Option<i64>,
    /// Exit fill price.
    pub exit_price: Option<f64>,
    /// Quantity (always positive).
    pub qty: f64,
    /// Profit including commission (open trades: at the last close).
    pub profit: f64,
    /// Profit in percent of the entry value.
    pub profit_percent: f64,
    /// Commission paid (entry share plus exit share).
    pub commission: f64,
    /// Running sum of closed trades' profit (`null` for open trades).
    pub cumulative_profit: Option<f64>,
    /// Largest favourable excursion in money.
    pub run_up: f64,
    /// Run-up in percent of the entry value.
    pub run_up_percent: f64,
    /// Largest adverse excursion in money (positive).
    pub drawdown: f64,
    /// Drawdown in percent of the entry value.
    pub drawdown_percent: f64,
    /// Bars between entry and exit (or the last bar).
    pub bars_in_trade: i64,
}

/// One execution, for chart markers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrderFill {
    /// Bar index of the fill.
    pub bar_index: i64,
    /// Bar time (UTC ms).
    pub time: i64,
    /// Fill price.
    pub price: f64,
    /// `"buy"` or `"sell"`.
    pub side: String,
    /// The Pine order id (`strategy.entry`/`order`/`exit`/`close` id, or
    /// `"Close all"`, `"Margin call"`).
    pub id: String,
    /// The order comment (or the exit leg comment).
    pub comment: String,
    /// Quantity filled (positive).
    pub qty: f64,
    /// Signed position after the fill.
    pub position_after: f64,
}

/// The account at one bar close.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EquityPoint {
    /// Bar index.
    pub bar_index: i64,
    /// Bar time (UTC ms).
    pub time: i64,
    /// Equity at the close.
    pub equity: f64,
    /// Running peak minus equity (`>= 0`).
    pub drawdown: f64,
    /// Drawdown in percent of the running peak.
    pub drawdown_percent: f64,
    /// Equity of the buy & hold comparison.
    pub buy_hold_equity: f64,
}

/// One column (all, long or short) of the performance summary. `null` means
/// "not defined" (e.g. no losing trades for the profit factor).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerfColumn {
    /// Sum of closed trades' profit.
    pub net_profit: f64,
    /// Net profit in percent of the initial capital.
    pub net_profit_percent: f64,
    /// Sum of winning trades' profit.
    pub gross_profit: f64,
    /// Gross profit in percent of the initial capital.
    pub gross_profit_percent: f64,
    /// Sum of losing trades' losses (positive).
    pub gross_loss: f64,
    /// Gross loss in percent of the initial capital.
    pub gross_loss_percent: f64,
    /// Gross profit / gross loss.
    pub profit_factor: Option<f64>,
    /// Commission of closed and open trades.
    pub commission_paid: f64,
    /// Largest absolute position held in this direction (`all`: either).
    pub max_contracts_held: f64,
    /// Profit of the open trades at the last close.
    pub open_pl: f64,
    /// Open P&L in percent of the initial capital.
    pub open_pl_percent: f64,
    /// Number of closed trades.
    pub total_closed_trades: u32,
    /// Number of open trades.
    pub total_open_trades: u32,
    /// Closed trades with profit > 0.
    pub winning_trades: u32,
    /// Closed trades with profit < 0.
    pub losing_trades: u32,
    /// Closed trades with profit == 0.
    pub even_trades: u32,
    /// Winning trades in percent of closed trades.
    pub percent_profitable: Option<f64>,
    /// Net profit / closed trades.
    pub avg_trade: Option<f64>,
    /// Mean of closed trades' profit percent.
    pub avg_trade_percent: Option<f64>,
    /// Gross profit / winning trades.
    pub avg_winning_trade: Option<f64>,
    /// Mean profit percent of winning trades.
    pub avg_winning_trade_percent: Option<f64>,
    /// Gross loss / losing trades (positive).
    pub avg_losing_trade: Option<f64>,
    /// Mean loss percent of losing trades (positive).
    pub avg_losing_trade_percent: Option<f64>,
    /// Average win / average loss.
    pub ratio_avg_win_loss: Option<f64>,
    /// Largest profit of a winning trade.
    pub largest_winning_trade: Option<f64>,
    /// Largest profit percent of a winning trade.
    pub largest_winning_trade_percent: Option<f64>,
    /// Largest loss of a losing trade (positive).
    pub largest_losing_trade: Option<f64>,
    /// Largest loss percent of a losing trade (positive).
    pub largest_losing_trade_percent: Option<f64>,
    /// Mean bars in closed trades.
    pub avg_bars_in_trades: Option<f64>,
    /// Mean bars in winning trades.
    pub avg_bars_in_winning_trades: Option<f64>,
    /// Mean bars in losing trades.
    pub avg_bars_in_losing_trades: Option<f64>,
}

/// The three columns of the performance summary.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Performance {
    /// All trades.
    pub all: PerfColumn,
    /// Long trades.
    pub long: PerfColumn,
    /// Short trades.
    pub short: PerfColumn,
}

/// The complete strategy tester report.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StrategyReport {
    /// Account currency (`props.currency`, or the symbol currency for `"NONE"`).
    pub currency: String,
    /// Effective settings.
    pub props: StrategyProps,
    /// Initial capital.
    pub initial_capital: f64,
    /// Equity at the last bar close.
    pub final_equity: f64,
    /// Performance summary.
    pub performance: Performance,
    /// Largest drawdown of the equity curve, in money.
    pub max_drawdown: f64,
    /// Largest drawdown in percent of the running peak.
    pub max_drawdown_percent: f64,
    /// Largest run-up of the equity curve, in money.
    pub max_run_up: f64,
    /// Largest run-up in percent of the running trough.
    pub max_run_up_percent: f64,
    /// Sharpe ratio of monthly returns.
    pub sharpe_ratio: Option<f64>,
    /// Sortino ratio of monthly returns.
    pub sortino_ratio: Option<f64>,
    /// Buy & hold profit in money.
    pub buy_hold_return: f64,
    /// Buy & hold return in percent.
    pub buy_hold_return_percent: f64,
    /// Closed trades (closing order), then open trades (entry order).
    pub trades: Vec<TradeReport>,
    /// Every fill, in execution order (chart markers).
    pub fills: Vec<OrderFill>,
    /// Equity, drawdown and buy & hold per bar.
    pub equity: Vec<EquityPoint>,
}

/// Equity at one bar close, collected by the broker.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BarRecord {
    pub bar_index: i64,
    pub time: i64,
    pub close: f64,
    pub equity: f64,
}

/// Everything the report is computed from.
pub(crate) struct ReportInput {
    pub props: StrategyProps,
    pub currency: String,
    /// Closed trades in closing order, then open trades (without numbers or
    /// cumulative profit yet).
    pub trades: Vec<TradeReport>,
    pub fills: Vec<OrderFill>,
    pub bars: Vec<BarRecord>,
    /// Largest long / short position held.
    pub max_long: f64,
    pub max_short: f64,
}

fn mean(xs: impl Iterator<Item = f64>) -> Option<f64> {
    let (mut n, mut s) = (0u32, 0.0);
    for x in xs {
        n += 1;
        s += x;
    }
    (n > 0).then(|| s / f64::from(n))
}

fn max_of(xs: impl Iterator<Item = f64>) -> Option<f64> {
    xs.fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.max(x))))
}

fn column(trades: &[&TradeReport], initial: f64, max_contracts: f64) -> PerfColumn {
    let closed: Vec<&TradeReport> = trades.iter().copied().filter(|t| !t.open).collect();
    let open: Vec<&TradeReport> = trades.iter().copied().filter(|t| t.open).collect();
    let wins: Vec<&TradeReport> = closed.iter().copied().filter(|t| t.profit > 0.0).collect();
    let losses: Vec<&TradeReport> = closed.iter().copied().filter(|t| t.profit < 0.0).collect();
    let n = closed.len() as u32;
    let net: f64 = closed.iter().map(|t| t.profit).sum();
    let gross_profit: f64 = wins.iter().map(|t| t.profit).sum();
    let gross_loss: f64 = losses.iter().map(|t| -t.profit).sum();
    let open_pl: f64 = open.iter().map(|t| t.profit).sum();
    let pct = |x: f64| x / initial * 100.0;
    let avg_win = (!wins.is_empty()).then(|| gross_profit / wins.len() as f64);
    let avg_loss = (!losses.is_empty()).then(|| gross_loss / losses.len() as f64);
    PerfColumn {
        net_profit: net,
        net_profit_percent: pct(net),
        gross_profit,
        gross_profit_percent: pct(gross_profit),
        gross_loss,
        gross_loss_percent: pct(gross_loss),
        profit_factor: (gross_loss > 0.0).then(|| gross_profit / gross_loss),
        commission_paid: trades.iter().map(|t| t.commission).sum(),
        max_contracts_held: max_contracts,
        open_pl,
        open_pl_percent: pct(open_pl),
        total_closed_trades: n,
        total_open_trades: open.len() as u32,
        winning_trades: wins.len() as u32,
        losing_trades: losses.len() as u32,
        even_trades: n - wins.len() as u32 - losses.len() as u32,
        percent_profitable: (n > 0).then(|| f64::from(wins.len() as u32) / f64::from(n) * 100.0),
        avg_trade: (n > 0).then(|| net / f64::from(n)),
        avg_trade_percent: mean(closed.iter().map(|t| t.profit_percent)),
        avg_winning_trade: avg_win,
        avg_winning_trade_percent: mean(wins.iter().map(|t| t.profit_percent)),
        avg_losing_trade: avg_loss,
        avg_losing_trade_percent: mean(losses.iter().map(|t| -t.profit_percent)),
        ratio_avg_win_loss: match (avg_win, avg_loss) {
            (Some(w), Some(l)) if l > 0.0 => Some(w / l),
            _ => None,
        },
        largest_winning_trade: max_of(wins.iter().map(|t| t.profit)),
        largest_winning_trade_percent: max_of(wins.iter().map(|t| t.profit_percent)),
        largest_losing_trade: max_of(losses.iter().map(|t| -t.profit)),
        largest_losing_trade_percent: max_of(losses.iter().map(|t| -t.profit_percent)),
        avg_bars_in_trades: mean(closed.iter().map(|t| t.bars_in_trade as f64)),
        avg_bars_in_winning_trades: mean(wins.iter().map(|t| t.bars_in_trade as f64)),
        avg_bars_in_losing_trades: mean(losses.iter().map(|t| t.bars_in_trade as f64)),
    }
}

/// `(year, month)` of a UTC time in ms (proleptic Gregorian calendar).
pub(crate) fn year_month(ms: i64) -> (i64, u32) {
    // Days to civil date, after H. Hinnant's public-domain `civil_from_days`.
    let z = ms.div_euclid(86_400_000) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m)
}

/// Monthly returns of the equity curve (see the module docs).
pub(crate) fn monthly_returns(initial: f64, bars: &[BarRecord]) -> Vec<f64> {
    let mut ends: Vec<f64> = Vec::new();
    let mut last_month = None;
    for b in bars {
        let m = year_month(b.time);
        if last_month == Some(m) {
            if let Some(e) = ends.last_mut() {
                *e = b.equity;
            }
        } else {
            ends.push(b.equity);
            last_month = Some(m);
        }
    }
    let mut prev = initial;
    ends.into_iter()
        .map(|e| {
            let r = e / prev - 1.0;
            prev = e;
            r
        })
        .collect()
}

/// Sharpe and Sortino ratios of `returns` against a monthly risk-free rate.
pub(crate) fn sharpe_sortino(returns: &[f64], rf_month: f64) -> (Option<f64>, Option<f64>) {
    if returns.len() < 2 {
        return (None, None);
    }
    let n = returns.len() as f64;
    let mean = returns.iter().sum::<f64>() / n;
    let sd = (returns.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / n).sqrt();
    let dd = (returns
        .iter()
        .map(|r| (r - rf_month).min(0.0).powi(2))
        .sum::<f64>()
        / n)
        .sqrt();
    let excess = mean - rf_month;
    (
        (sd > 0.0).then(|| excess / sd),
        (dd > 0.0).then(|| excess / dd),
    )
}

/// Builds the report.
pub(crate) fn build(input: ReportInput) -> StrategyReport {
    let ReportInput {
        props,
        currency,
        mut trades,
        fills,
        bars,
        max_long,
        max_short,
    } = input;
    let initial = props.initial_capital;
    let mut cum = 0.0;
    for (i, t) in trades.iter_mut().enumerate() {
        t.trade_num = i as u32 + 1;
        if t.open {
            t.cumulative_profit = None;
        } else {
            cum += t.profit;
            t.cumulative_profit = Some(cum);
        }
    }
    let all: Vec<&TradeReport> = trades.iter().collect();
    let long: Vec<&TradeReport> = trades.iter().filter(|t| t.direction == "long").collect();
    let short: Vec<&TradeReport> = trades.iter().filter(|t| t.direction == "short").collect();
    let performance = Performance {
        all: column(&all, initial, max_long.max(max_short)),
        long: column(&long, initial, max_long),
        short: column(&short, initial, max_short),
    };

    let first_close = bars.first().map_or(f64::NAN, |b| b.close);
    let (mut peak, mut trough) = (initial, initial);
    let (mut max_dd, mut max_dd_pct, mut max_ru, mut max_ru_pct) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let mut equity = Vec::with_capacity(bars.len());
    for b in &bars {
        peak = peak.max(b.equity);
        trough = trough.min(b.equity);
        let dd = peak - b.equity;
        let dd_pct = if peak > 0.0 { dd / peak * 100.0 } else { 0.0 };
        let ru = b.equity - trough;
        let ru_pct = if trough > 0.0 {
            ru / trough * 100.0
        } else {
            0.0
        };
        max_dd = max_dd.max(dd);
        max_dd_pct = max_dd_pct.max(dd_pct);
        max_ru = max_ru.max(ru);
        max_ru_pct = max_ru_pct.max(ru_pct);
        equity.push(EquityPoint {
            bar_index: b.bar_index,
            time: b.time,
            equity: b.equity,
            drawdown: dd,
            drawdown_percent: dd_pct,
            buy_hold_equity: initial * b.close / first_close,
        });
    }
    let bh_ratio = bars.last().map_or(0.0, |b| b.close / first_close - 1.0);
    let rf_month = props.risk_free_rate / 100.0 / 12.0;
    let (sharpe, sortino) = sharpe_sortino(&monthly_returns(initial, &bars), rf_month);
    StrategyReport {
        currency,
        initial_capital: initial,
        final_equity: bars.last().map_or(initial, |b| b.equity),
        performance,
        max_drawdown: max_dd,
        max_drawdown_percent: max_dd_pct,
        max_run_up: max_ru,
        max_run_up_percent: max_ru_pct,
        sharpe_ratio: sharpe,
        sortino_ratio: sortino,
        buy_hold_return: initial * bh_ratio,
        buy_hold_return_percent: bh_ratio * 100.0,
        trades,
        fills,
        equity,
        props,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trade(
        direction: &str,
        open: bool,
        profit: f64,
        pct: f64,
        bars: i64,
        comm: f64,
    ) -> TradeReport {
        TradeReport {
            trade_num: 0,
            direction: direction.to_owned(),
            open,
            entry_id: "E".into(),
            entry_comment: String::new(),
            entry_bar_index: 0,
            entry_time: 0,
            entry_price: 100.0,
            exit_id: None,
            exit_comment: None,
            exit_bar_index: None,
            exit_time: None,
            exit_price: None,
            qty: 1.0,
            profit,
            profit_percent: pct,
            commission: comm,
            cumulative_profit: None,
            run_up: 0.0,
            run_up_percent: 0.0,
            drawdown: 0.0,
            drawdown_percent: 0.0,
            bars_in_trade: bars,
        }
    }

    const DAY: i64 = 86_400_000;
    /// 2024-01-01T00:00Z.
    const JAN1: i64 = 1_704_067_200_000;

    fn input(trades: Vec<TradeReport>, bars: Vec<BarRecord>) -> ReportInput {
        ReportInput {
            props: StrategyProps {
                initial_capital: 1000.0,
                risk_free_rate: 0.0,
                ..StrategyProps::default()
            },
            currency: "USD".into(),
            trades,
            fills: Vec::new(),
            bars,
            max_long: 3.0,
            max_short: 2.0,
        }
    }

    fn bar(i: i64, time: i64, close: f64, equity: f64) -> BarRecord {
        BarRecord {
            bar_index: i,
            time,
            close,
            equity,
        }
    }

    #[test]
    fn calendar_months() {
        assert_eq!(year_month(JAN1), (2024, 1));
        assert_eq!(year_month(JAN1 + 31 * DAY - 1), (2024, 1));
        assert_eq!(year_month(JAN1 + 31 * DAY), (2024, 2));
        assert_eq!(year_month(JAN1 + 60 * DAY), (2024, 3)); // leap year: Feb has 29 days
        assert_eq!(year_month(0), (1970, 1));
        assert_eq!(year_month(-1), (1969, 12));
        assert_eq!(year_month(951_782_400_000), (2000, 2)); // 2000-02-29
    }

    #[test]
    fn trade_metrics_by_column() {
        // Closed: long +30 (3%, 4 bars), long -10 (-1%, 2 bars), short +20 (2%, 6 bars),
        // short 0 (even, 1 bar). Open: long +5.
        let trades = vec![
            trade("long", false, 30.0, 3.0, 4, 1.0),
            trade("long", false, -10.0, -1.0, 2, 1.0),
            trade("short", false, 20.0, 2.0, 6, 0.5),
            trade("short", false, 0.0, 0.0, 1, 0.5),
            trade("long", true, 5.0, 0.5, 3, 0.25),
        ];
        let r = build(input(trades, vec![bar(0, JAN1, 10.0, 1000.0)]));
        let all = &r.performance.all;
        assert_eq!(all.net_profit, 40.0);
        assert_eq!(all.net_profit_percent, 4.0);
        assert_eq!(all.gross_profit, 50.0);
        assert_eq!(all.gross_profit_percent, 5.0);
        assert_eq!(all.gross_loss, 10.0);
        assert_eq!(all.gross_loss_percent, 1.0);
        assert_eq!(all.profit_factor, Some(5.0));
        assert_eq!(all.commission_paid, 3.25);
        assert_eq!(all.max_contracts_held, 3.0);
        assert_eq!(all.open_pl, 5.0);
        assert_eq!(all.open_pl_percent, 0.5);
        assert_eq!(all.total_closed_trades, 4);
        assert_eq!(all.total_open_trades, 1);
        assert_eq!(
            (all.winning_trades, all.losing_trades, all.even_trades),
            (2, 1, 1)
        );
        assert_eq!(all.percent_profitable, Some(50.0));
        assert_eq!(all.avg_trade, Some(10.0));
        assert_eq!(all.avg_trade_percent, Some(1.0));
        assert_eq!(all.avg_winning_trade, Some(25.0));
        assert_eq!(all.avg_winning_trade_percent, Some(2.5));
        assert_eq!(all.avg_losing_trade, Some(10.0));
        assert_eq!(all.avg_losing_trade_percent, Some(1.0));
        assert_eq!(all.ratio_avg_win_loss, Some(2.5));
        assert_eq!(all.largest_winning_trade, Some(30.0));
        assert_eq!(all.largest_winning_trade_percent, Some(3.0));
        assert_eq!(all.largest_losing_trade, Some(10.0));
        assert_eq!(all.largest_losing_trade_percent, Some(1.0));
        assert_eq!(all.avg_bars_in_trades, Some(3.25));
        assert_eq!(all.avg_bars_in_winning_trades, Some(5.0));
        assert_eq!(all.avg_bars_in_losing_trades, Some(2.0));

        let long = &r.performance.long;
        assert_eq!(long.net_profit, 20.0);
        assert_eq!(long.profit_factor, Some(3.0));
        assert_eq!(long.total_closed_trades, 2);
        assert_eq!(long.total_open_trades, 1);
        assert_eq!(long.commission_paid, 2.25);
        assert_eq!(long.max_contracts_held, 3.0);
        assert_eq!(long.percent_profitable, Some(50.0));

        let short = &r.performance.short;
        assert_eq!(short.net_profit, 20.0);
        assert_eq!(short.gross_loss, 0.0);
        assert_eq!(short.profit_factor, None);
        assert_eq!(short.even_trades, 1);
        assert_eq!(short.avg_losing_trade, None);
        assert_eq!(short.ratio_avg_win_loss, None);
        assert_eq!(short.largest_losing_trade, None);
        assert_eq!(short.max_contracts_held, 2.0);
        assert_eq!(short.open_pl, 0.0);

        // Numbering and cumulative profit.
        let nums: Vec<u32> = r.trades.iter().map(|t| t.trade_num).collect();
        assert_eq!(nums, [1, 2, 3, 4, 5]);
        let cum: Vec<Option<f64>> = r.trades.iter().map(|t| t.cumulative_profit).collect();
        assert_eq!(cum, [Some(30.0), Some(20.0), Some(40.0), Some(40.0), None]);
    }

    #[test]
    fn empty_columns_are_null() {
        let r = build(input(Vec::new(), Vec::new()));
        let all = &r.performance.all;
        assert_eq!(all.total_closed_trades, 0);
        assert_eq!(all.percent_profitable, None);
        assert_eq!(all.avg_trade, None);
        assert_eq!(all.profit_factor, None);
        assert_eq!(r.final_equity, 1000.0);
        assert_eq!(r.sharpe_ratio, None);
        assert_eq!(r.buy_hold_return, 0.0);
    }

    #[test]
    fn equity_curve_drawdown_runup_and_buy_hold() {
        // Equity 1000 -> 1100 -> 990 -> 1045 -> 880 -> 1200; closes 10 -> 12.5.
        let bars = vec![
            bar(0, JAN1, 10.0, 1000.0),
            bar(1, JAN1 + DAY, 11.0, 1100.0),
            bar(2, JAN1 + 2 * DAY, 9.0, 990.0),
            bar(3, JAN1 + 3 * DAY, 10.0, 1045.0),
            bar(4, JAN1 + 4 * DAY, 8.0, 880.0),
            bar(5, JAN1 + 5 * DAY, 12.5, 1200.0),
        ];
        let r = build(input(Vec::new(), bars));
        let dd: Vec<f64> = r.equity.iter().map(|p| p.drawdown).collect();
        assert_eq!(dd, [0.0, 0.0, 110.0, 55.0, 220.0, 0.0]);
        assert_eq!(r.equity[2].drawdown_percent, 10.0);
        assert_eq!(r.equity[4].drawdown_percent, 20.0);
        assert_eq!(r.max_drawdown, 220.0);
        assert_eq!(r.max_drawdown_percent, 20.0);
        // Troughs: 1000, 1000, 990, 990, 880, 880 -> run-ups 0, 100, 0, 55, 0, 320.
        assert_eq!(r.max_run_up, 320.0);
        assert_eq!(r.max_run_up_percent, 320.0 / 880.0 * 100.0);
        assert_eq!(r.buy_hold_return, 250.0);
        assert_eq!(r.buy_hold_return_percent, 25.0);
        let bh: Vec<f64> = r.equity.iter().map(|p| p.buy_hold_equity).collect();
        assert_eq!(bh, [1000.0, 1100.0, 900.0, 1000.0, 800.0, 1250.0]);
        assert_eq!(r.final_equity, 1200.0);
        // All within January: one monthly return, so no ratios.
        assert_eq!(r.sharpe_ratio, None);
    }

    #[test]
    fn monthly_sharpe_and_sortino() {
        // Month ends: Jan 1100, Feb 990, Mar 1089 (Mar has two bars, the last counts).
        let bars = vec![
            bar(0, JAN1, 1.0, 1050.0),
            bar(1, JAN1 + 30 * DAY, 1.0, 1100.0),
            bar(2, JAN1 + 40 * DAY, 1.0, 990.0),
            bar(3, JAN1 + 61 * DAY, 1.0, 1000.0),
            bar(4, JAN1 + 70 * DAY, 1.0, 1089.0),
        ];
        let rets = monthly_returns(1000.0, &bars);
        assert_eq!(rets.len(), 3);
        let want = [0.1, -0.1, 0.1];
        for (a, e) in rets.iter().zip(want) {
            assert!((a - e).abs() < 1e-12, "{a} vs {e}");
        }
        // rf = 0: mean = 1/30, population sd = sqrt(((2/30)^2*2 + (4/30)^2)/3) = sqrt(8/900),
        // downside = sqrt(0.01/3).
        let (sh, so) = sharpe_sortino(&want, 0.0);
        let mean = 0.1 / 3.0;
        assert!((sh.unwrap() - mean / (8.0f64 / 900.0).sqrt()).abs() < 1e-12);
        assert!((so.unwrap() - mean / (0.01f64 / 3.0).sqrt()).abs() < 1e-12);
        // With a 1.2 % yearly risk-free rate (0.1 % a month).
        let (sh, so) = sharpe_sortino(&want, 0.001);
        assert!((sh.unwrap() - (mean - 0.001) / (8.0f64 / 900.0).sqrt()).abs() < 1e-12);
        let down = (0.101f64 * 0.101 / 3.0).sqrt();
        assert!((so.unwrap() - (mean - 0.001) / down).abs() < 1e-12);
        // No variance, no downside.
        assert_eq!(sharpe_sortino(&[0.01, 0.01], 0.0), (None, None));
        assert_eq!(sharpe_sortino(&[0.01], 0.0), (None, None));
    }
}
