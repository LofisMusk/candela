//! The practice account of a bar replay, with hand-computed exact values.

#![allow(clippy::unwrap_used)]

use candela_model::{Bar, Symbol};
use candela_paper::*;
use rust_decimal::Decimal;
use rust_decimal_macros::dec;

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

fn sym() -> Symbol {
    "TEST:ABC".parse().unwrap()
}

fn spec() -> SymbolSpec {
    SymbolSpec::with_tick(dec!(0.01))
}

/// A bar of `length` hours that opens at `hour`; days end at midnight.
fn bar_of(length: i64, hour: i64, [open, high, low, close]: [f64; 4]) -> ClosedBar {
    let time = hour * HOUR;
    ClosedBar {
        bar: Bar {
            time,
            open,
            high,
            low,
            close,
            volume: 1000.0,
        },
        closed_at: time + length * HOUR,
        day_end: (time.div_euclid(DAY) + 1) * DAY,
    }
}

fn hourly(hour: i64, ohlc: [f64; 4]) -> ClosedBar {
    bar_of(1, hour, ohlc)
}

fn flat_bar(hour: i64, price: f64) -> ClosedBar {
    hourly(hour, [price; 4])
}

/// An account whose replay stands at the close of hour 0, at 100.
fn practice(config: AccountConfig) -> Practice {
    let mut p = Practice::new(config).unwrap();
    p.advance(&sym(), spec(), &[flat_bar(-1, 90.0), flat_bar(0, 100.0)])
        .unwrap();
    p
}

fn usd(balance: Decimal) -> AccountConfig {
    AccountConfig::new("USD", balance)
}

fn step(p: &mut Practice, bar: ClosedBar) {
    p.advance(&sym(), spec(), &[bar]).unwrap();
}

fn buy(quantity: Decimal) -> OrderRequest {
    OrderRequest::market(sym(), Side::Buy, quantity)
}

fn sell(quantity: Decimal) -> OrderRequest {
    OrderRequest::market(sym(), Side::Sell, quantity)
}

fn prices(p: &Practice) -> Vec<Decimal> {
    p.fills().iter().map(|f| f.fill.price).collect()
}

#[test]
fn a_market_order_fills_at_the_open_of_the_next_bar() {
    let mut config = usd(dec!(10000));
    config.leverage = dec!(5);
    config.commission = CommissionModel::percent(dec!(0.1));
    config.slippage = Slippage::Ticks { ticks: 2 };
    let mut p = practice(config);
    p.place_order(buy(dec!(10))).unwrap();
    // The bars on the chart again, as after a scroll: nothing is new, nothing fills.
    p.advance(&sym(), spec(), &[flat_bar(-1, 90.0), flat_bar(0, 100.0)])
        .unwrap();
    assert!(p.fills().is_empty());

    step(&mut p, hourly(1, [101.0, 106.0, 99.0, 104.0]));
    assert_eq!(prices(&p), [dec!(101.02)]);
    assert_eq!(p.fills()[0].time, HOUR);
    // 0.1 % of 10 x 101.02
    assert_eq!(p.fills()[0].fill.commission, dec!(1.01020));
    let s = p.engine().summary();
    assert_eq!(s.balance, dec!(9998.98980));
    assert_eq!(s.unrealized_pnl, dec!(29.80)); // 10 x (104 - 101.02)
    assert_eq!(s.equity, dec!(10028.78980));
    assert_eq!(s.margin_used, dec!(208)); // 10 x 104 / 5
    assert_eq!(s.free_margin, dec!(9820.78980));

    p.close_position(&sym()).unwrap().unwrap();
    step(&mut p, flat_bar(2, 105.0));
    assert_eq!(prices(&p)[1], dec!(104.98));
    // 39.60 gross, 1.01020 + 1.04980 commission
    let r = p.report();
    assert_eq!(r.net_profit, dec!(37.54));
    assert_eq!(r.equity, dec!(10037.54));
    assert_eq!(r.commission, dec!(2.06));
    assert_eq!(r.trades[0].profit, r.net_profit);
}

#[test]
fn limit_and_stop_orders_with_a_bracket() {
    let mut p = practice(usd(dec!(10000)));
    let entry = OrderRequest::limit(sym(), Side::Buy, dec!(10), dec!(98))
        .with_bracket(Some(dec!(103)), Some(dec!(95)));
    let id = p.place_order(entry).unwrap();
    step(&mut p, hourly(1, [100.0, 101.0, 99.0, 100.0]));
    assert!(p.fills().is_empty());
    p.modify_order(
        id,
        OrderModify {
            limit_price: Some(dec!(99.5)),
            ..OrderModify::default()
        },
    )
    .unwrap();
    // Down to the limit first, then up to the target in the same bar.
    step(&mut p, hourly(2, [100.0, 104.0, 99.0, 103.5]));
    assert_eq!(prices(&p), [dec!(99.5), dec!(103)]);
    assert_eq!(p.engine().account().orders().count(), 0);
    assert_eq!(p.report().net_profit, dec!(35.0));

    // A stop entry; the next bar opens beyond its stop loss.
    let entry = OrderRequest::stop(sym(), Side::Sell, dec!(4), dec!(102))
        .with_bracket(None, Some(dec!(105)));
    p.place_order(entry).unwrap();
    step(&mut p, hourly(3, [103.5, 103.5, 101.0, 101.0]));
    step(&mut p, hourly(4, [106.0, 107.0, 106.0, 107.0]));
    assert_eq!(prices(&p)[2..], [dec!(102), dec!(106)]);
    assert_eq!(p.report().net_profit, dec!(19.0));

    let id = p
        .place_order(OrderRequest::limit(sym(), Side::Buy, dec!(1), dec!(50)))
        .unwrap();
    p.cancel_order(id).unwrap();
    assert_eq!(p.engine().account().orders().count(), 0);
}

#[test]
fn leverage_limits_the_order_and_liquidates() {
    let mut config = usd(dec!(1000));
    config.leverage = dec!(10);
    let mut p = practice(config);
    // 101 x 100 / 10 = 1010 of margin: refused at once, at the last close.
    assert_eq!(
        p.place_order(buy(dec!(101))).unwrap_err(),
        PracticeError::Engine(Error::InsufficientMargin {
            needed: dec!(1010),
            equity: dec!(1000)
        })
    );
    step(&mut p, flat_bar(1, 100.0));
    assert!(p.fills().is_empty());

    p.place_order(buy(dec!(80))).unwrap();
    step(&mut p, flat_bar(2, 100.0));
    // Equity 1000 + 80 (p - 100) = 80 p / 10 / 2 at p = 92.105..., so at 92.10.
    step(&mut p, hourly(3, [100.0, 100.0, 90.0, 99.0]));
    assert_eq!(prices(&p), [dec!(100), dec!(92.10)]);
    let r = p.report();
    assert_eq!(r.equity, dec!(368.00));
    assert!(r.trades[0].liquidated);
    assert_eq!(r.trades[0].exit_time, Some(3 * HOUR));
}

#[test]
fn a_larger_bar_counts_only_from_the_last_price_on() {
    // On hourly bars until 03:00: a high of 110 and a low of 95 since midnight.
    let day = |ohlc| bar_of(24, 24, ohlc);
    let start = || {
        let mut p = practice(usd(dec!(10000)));
        for b in [
            hourly(24, [100.0, 110.0, 99.0, 105.0]),
            hourly(25, [105.0, 106.0, 95.0, 98.0]),
            hourly(26, [98.0, 103.0, 97.0, 102.0]),
        ] {
            step(&mut p, b);
        }
        p
    };

    // Old extremes: neither the take profit at 108 nor the stop at 96 was reached since.
    let mut p = start();
    p.place_order(buy(dec!(1)).with_bracket(Some(dec!(108)), Some(dec!(96))))
        .unwrap();
    step(&mut p, day([100.0, 110.0, 95.0, 104.0]));
    // Filled at the last price, not at the open of a bar that began before the order.
    assert_eq!(prices(&p), [dec!(102)]);
    assert_eq!(p.fills()[0].time, 27 * HOUR);
    assert_eq!(p.last().unwrap().price, dec!(104));
    assert_eq!(p.last().unwrap().time, 48 * HOUR);

    // A new low is certain to have come later.
    let mut p = start();
    p.place_order(buy(dec!(1)).with_bracket(Some(dec!(108)), Some(dec!(96))))
        .unwrap();
    step(&mut p, day([100.0, 110.0, 94.0, 104.0]));
    assert_eq!(prices(&p), [dec!(102), dec!(96)]);

    // Bars that do not reach back to the open: the extremes may be old.
    let mut p = Practice::new(usd(dec!(10000))).unwrap();
    step(&mut p, hourly(26, [98.0, 103.0, 97.0, 102.0]));
    p.place_order(buy(dec!(1)).with_bracket(Some(dec!(108)), Some(dec!(96))))
        .unwrap();
    step(&mut p, day([100.0, 110.0, 94.0, 104.0]));
    assert_eq!(prices(&p), [dec!(102)]);
}

#[test]
fn smaller_bars_after_a_timeframe_change_go_on_where_the_account_is() {
    let mut p = Practice::new(usd(dec!(10000))).unwrap();
    step(&mut p, bar_of(24, 0, [90.0, 100.0, 80.0, 100.0]));
    p.place_order(OrderRequest::limit(sym(), Side::Buy, dec!(1), dec!(85)))
        .unwrap();
    // The hours of the same day are known already, although one of them was at 80.
    p.advance(
        &sym(),
        spec(),
        &[
            hourly(22, [82.0, 84.0, 80.0, 84.0]),
            hourly(23, [84.0, 100.0, 84.0, 100.0]),
            hourly(24, [100.0, 101.0, 84.0, 90.0]),
        ],
    )
    .unwrap();
    assert_eq!(prices(&p), [dec!(85)]);
    assert_eq!(p.fills()[0].time, 24 * HOUR);
}

#[test]
fn day_orders_live_to_the_end_of_the_next_bars_day() {
    let mut p = practice(usd(dec!(10000)));
    let limit = OrderRequest::limit(sym(), Side::Buy, dec!(1), dec!(50)).day();
    p.place_order(limit.clone()).unwrap();
    step(&mut p, flat_bar(23, 100.0));
    assert_eq!(p.engine().account().orders().count(), 1);
    // Placed at midnight: for the new day.
    p.place_order(limit).unwrap();
    step(&mut p, hourly(24, [100.0, 100.0, 60.0, 60.0]));
    assert_eq!(p.engine().account().orders().count(), 1);
    step(&mut p, flat_bar(48, 40.0));
    assert_eq!(p.engine().account().orders().count(), 0);
    assert!(p.fills().is_empty());
}

#[test]
fn orders_need_a_price_of_the_symbol_on_the_chart() {
    let mut p = Practice::new(usd(dec!(10000))).unwrap();
    assert!(matches!(
        p.place_order(buy(dec!(1))),
        Err(PracticeError::NoPrice(_))
    ));
    assert!(!p.used());
    step(&mut p, flat_bar(0, 100.0));
    let other: Symbol = "TEST:XYZ".parse().unwrap();
    p.advance(&other, spec(), &[flat_bar(0, 7.0)]).unwrap();
    assert!(matches!(
        p.place_order(buy(dec!(1))),
        Err(PracticeError::NoPrice(_))
    ));
    p.place_order(OrderRequest::market(other, Side::Buy, dec!(1)))
        .unwrap();
}

#[test]
fn settings_change_only_before_the_first_order() {
    let mut p = practice(usd(dec!(10000)));
    p.set_config(usd(dec!(500))).unwrap();
    assert_eq!(p.engine().summary().equity, dec!(500));
    assert_eq!(p.report().starting_balance, dec!(500));
    assert_eq!(p.last().unwrap().price, dec!(100));
    let id = p.place_order(buy(dec!(1))).unwrap();
    p.cancel_order(id).unwrap();
    assert_eq!(p.set_config(usd(dec!(1))), Err(PracticeError::Used));
}

#[test]
fn flatten_closes_at_the_last_price() {
    let mut config = usd(dec!(10000));
    config.commission = CommissionModel::per_order(dec!(1));
    let mut p = practice(config);
    p.place_order(buy(dec!(2)).with_bracket(Some(dec!(200)), None))
        .unwrap();
    step(&mut p, hourly(1, [100.0, 105.0, 100.0, 103.0]));
    p.place_order(OrderRequest::limit(sym(), Side::Buy, dec!(1), dec!(50)))
        .unwrap();
    p.flatten().unwrap();
    assert_eq!(p.engine().account().orders().count(), 0);
    assert_eq!(p.engine().account().positions().count(), 0);
    assert_eq!(prices(&p), [dec!(100), dec!(103)]);
    assert_eq!(p.fills()[1].time, 2 * HOUR);
    assert_eq!(p.report().net_profit, dec!(4)); // 6 - 2 x 1
}

#[test]
fn report_of_several_trades() {
    let mut config = usd(dec!(1000));
    config.commission = CommissionModel::per_unit(dec!(0.5));
    let mut p = practice(config);
    assert_eq!(p.report().win_rate, None);
    let mut trade = |order: OrderRequest, hour: i64, price: f64| {
        p.place_order(order).unwrap();
        step(&mut p, flat_bar(hour, price));
    };
    // Long 2, half out, the rest turned into a short of 3, covered.
    trade(buy(dec!(2)), 1, 100.0);
    trade(sell(dec!(1)), 2, 110.0);
    trade(sell(dec!(4)), 3, 120.0);
    trade(buy(dec!(3)), 4, 130.0);
    // One that stays open.
    trade(buy(dec!(1)), 5, 130.0);
    step(&mut p, flat_bar(6, 125.0));

    let r = p.report();
    assert_eq!(r.trades.len(), 3);
    let [long, short, open] = &r.trades[..] else {
        panic!()
    };
    assert_eq!((long.side, long.quantity), (Side::Buy, dec!(2)));
    assert_eq!(long.entry_price, dec!(100));
    assert_eq!(long.exit_price, Some(dec!(115)));
    assert_eq!((long.entry_time, long.exit_time), (HOUR, Some(3 * HOUR)));
    // 2 x 0.5 in, 0.5 out, and 1 of the 4 units of the turning order
    assert_eq!(long.commission, dec!(2.0));
    assert_eq!(long.profit, dec!(28.0));
    assert_eq!((short.side, short.quantity), (Side::Sell, dec!(3)));
    assert_eq!(short.commission, dec!(3.0));
    assert_eq!(short.profit, dec!(-33.0));
    assert_eq!(open.exit_time, None);
    assert_eq!(open.profit, dec!(-5.5));

    assert_eq!(r.net_profit, dec!(-10.5));
    assert_eq!(r.net_profit_percent, Some(dec!(-1.05)));
    assert_eq!(r.open_profit, dec!(-5));
    assert_eq!((r.closed_trades, r.winning_trades), (2, 1));
    assert_eq!(r.win_rate, Some(dec!(50)));
    assert_eq!(r.profit_factor.unwrap().round_dp(4), dec!(0.8485)); // 28 / 33
    // Highest at the close of hour 3: 1000 + 30 - 3.5 = 1026.5; lowest at the end.
    assert_eq!(r.max_drawdown, dec!(37.0));
    assert_eq!(r.max_drawdown_percent.round_dp(4), dec!(3.6045));
    let sum: Decimal = r.trades.iter().map(|t| t.profit).sum();
    assert_eq!(sum, r.net_profit);
}

#[test]
fn a_bad_bar_is_left_out() {
    let mut p = practice(usd(dec!(10000)));
    p.place_order(buy(dec!(1))).unwrap();
    let bars = [flat_bar(1, -5.0), flat_bar(2, 101.0)];
    assert!(p.advance(&sym(), spec(), &bars).is_err());
    assert_eq!(prices(&p), [dec!(101)]);
}
