//! Engine scenarios with hand-computed exact values.

#![allow(clippy::unwrap_used)]

use candela_model::{Bar, Symbol, Tick};
use candela_paper::*;
use rust_decimal::Decimal;
use rust_decimal_macros::dec;

fn sym() -> Symbol {
    "TEST:ABC".parse().unwrap()
}

fn bar(time: i64, o: f64, h: f64, l: f64, c: f64) -> Bar {
    Bar {
        time,
        open: o,
        high: h,
        low: l,
        close: c,
        volume: 1000.0,
    }
}

fn vbar(time: i64, o: f64, h: f64, l: f64, c: f64, volume: f64) -> Bar {
    Bar {
        volume,
        ..bar(time, o, h, l, c)
    }
}

/// Engine with a 0.01 tick on `TEST:ABC`.
fn engine(config: AccountConfig) -> Engine {
    let mut e = Engine::new(config, 0).unwrap();
    e.register_symbol(sym(), SymbolSpec::with_tick(dec!(0.01)), 0)
        .unwrap();
    e
}

fn usd(balance: Decimal) -> AccountConfig {
    AccountConfig::new("USD", balance)
}

fn fills(e: &Engine) -> Vec<Fill> {
    e.pending_events()
        .iter()
        .filter_map(|r| match &r.event {
            Event::Filled { fill } => Some(fill.clone()),
            _ => None,
        })
        .collect()
}

fn cancels(e: &Engine) -> Vec<(OrderId, CancelReason)> {
    e.pending_events()
        .iter()
        .filter_map(|r| match &r.event {
            Event::OrderCancelled { order_id, reason } => Some((*order_id, *reason)),
            _ => None,
        })
        .collect()
}

#[test]
fn market_then_limit_round_trip_with_percent_commission() {
    let mut cfg = usd(dec!(10000));
    cfg.commission = CommissionModel::percent(dec!(0.1)).with_minimum(dec!(1));
    let mut e = engine(cfg);
    let buy = e
        .place_order(OrderRequest::market(sym(), Side::Buy, dec!(10)), 1)
        .unwrap();
    // Not filled until data arrives.
    assert!(fills(&e).is_empty());
    e.on_bar(&sym(), &bar(60, 100.0, 101.0, 99.0, 100.5))
        .unwrap();
    let f = fills(&e);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].order_id, Some(buy));
    assert_eq!(f[0].price, dec!(100));
    assert_eq!(f[0].commission, dec!(1)); // 0.1% of 1000 = 1.0
    assert_eq!(f[0].id, FillId(1));

    let s = e.summary();
    assert_eq!(s.balance, dec!(9999));
    assert_eq!(s.unrealized_pnl, dec!(5)); // 10 * (100.5 - 100)
    assert_eq!(s.equity, dec!(10004));
    assert_eq!(s.margin_used, dec!(1005));

    e.place_order(
        OrderRequest::limit(sym(), Side::Sell, dec!(10), dec!(102)),
        61,
    )
    .unwrap();
    // Path 101 -> 100.8 -> 102.5 -> 102.2: the limit fills at 102.
    e.on_bar(&sym(), &bar(120, 101.0, 102.5, 100.8, 102.2))
        .unwrap();
    let f = fills(&e);
    assert_eq!(f[1].price, dec!(102));
    assert_eq!(f[1].realized_pnl, dec!(20));
    assert_eq!(f[1].commission, dec!(1.020));
    assert_eq!(f[1].position_after, dec!(0));
    let s = e.summary();
    assert_eq!(s.balance, dec!(10017.98));
    assert_eq!(s.equity, dec!(10017.98));
    assert_eq!(s.stats.realized_pnl, dec!(20));
    assert_eq!(s.stats.commission, dec!(2.02));
    assert_eq!(e.account().positions().count(), 0);
    assert_eq!(e.account().orders().count(), 0);
}

#[test]
fn commission_minimum_is_per_order_across_partial_fills() {
    let mut cfg = usd(dec!(100000));
    cfg.commission = CommissionModel::percent(dec!(0.1)).with_minimum(dec!(5));
    cfg.volume_limit = Some(dec!(0.5));
    let mut e = engine(cfg);
    e.place_order(OrderRequest::market(sym(), Side::Buy, dec!(60)), 1)
        .unwrap();
    for (t, v) in [(60, 20.0), (120, 20.0), (180, 200.0)] {
        e.on_bar(&sym(), &vbar(t, 100.0, 100.0, 100.0, 100.0, v))
            .unwrap();
    }
    let f = fills(&e);
    let q: Vec<_> = f.iter().map(|f| f.quantity).collect();
    let c: Vec<_> = f.iter().map(|f| f.commission).collect();
    assert_eq!(q, vec![dec!(10), dec!(10), dec!(40)]);
    // Totals: max(1, 5)=5, max(2, 5)=5, max(6, 5)=6.
    assert_eq!(c, vec![dec!(5), dec!(0), dec!(1)]);
    assert_eq!(e.account().balance(), dec!(99994));
}

#[test]
fn per_unit_commission_with_cap_and_multiplier() {
    let es: Symbol = "CME:ES1!".parse().unwrap();
    let mut cfg = usd(dec!(100000));
    cfg.leverage = dec!(20);
    cfg.commission = CommissionModel::per_unit(dec!(2.25)).with_maximum(dec!(10));
    let mut e = Engine::new(cfg, 0).unwrap();
    e.register_symbol(
        es.clone(),
        SymbolSpec {
            tick_size: Some(dec!(0.25)),
            multiplier: dec!(50),
        },
        0,
    )
    .unwrap();
    e.place_order(OrderRequest::market(es.clone(), Side::Buy, dec!(2)), 1)
        .unwrap();
    e.on_bar(&es, &bar(60, 4000.1, 4005.0, 3999.0, 4004.0))
        .unwrap(); // open rounds to 4000.00
    let s = e.summary();
    // margin = 2 * 4004 * 50 / 20
    assert_eq!(s.margin_used, dec!(20020));
    assert_eq!(s.unrealized_pnl, dec!(400)); // 2 * 4 * 50
    e.place_order(
        OrderRequest::limit(es.clone(), Side::Sell, dec!(2), dec!(4010.3)),
        61,
    )
    .unwrap(); // rounds to 4010.25
    e.on_bar(&es, &bar(120, 4006.0, 4012.0, 4005.0, 4011.0))
        .unwrap();
    let f = fills(&e);
    assert_eq!(f[0].price, dec!(4000.00));
    assert_eq!(f[0].commission, dec!(4.50));
    assert_eq!(f[1].price, dec!(4010.25));
    assert_eq!(f[1].realized_pnl, dec!(1025.00));
    assert_eq!(e.account().balance(), dec!(100000) + dec!(1025) - dec!(9));

    // Cap: 10 contracts would cost 22.50, capped at 10.
    e.place_order(OrderRequest::market(es.clone(), Side::Buy, dec!(10)), 121)
        .unwrap();
    e.on_bar(&es, &bar(180, 4000.0, 4000.0, 4000.0, 4000.0))
        .unwrap();
    assert_eq!(fills(&e)[2].commission, dec!(10));
}

#[test]
fn slippage_ticks_and_percent() {
    let mut cfg = usd(dec!(100000));
    cfg.slippage = Slippage::Ticks { ticks: 2 };
    let mut e = engine(cfg.clone());
    e.place_order(OrderRequest::market(sym(), Side::Buy, dec!(1)), 1)
        .unwrap();
    e.place_order(OrderRequest::stop(sym(), Side::Sell, dec!(1), dec!(99)), 1)
        .unwrap();
    // 100 -> 100.5 -> 98 -> 98.5: buy at open, stop hit at 99 on the way down.
    e.on_bar(&sym(), &bar(60, 100.0, 100.5, 98.0, 98.5))
        .unwrap();
    let f = fills(&e);
    assert_eq!(f[0].price, dec!(100.02));
    assert_eq!(f[1].price, dec!(98.98));
    assert_eq!(f[1].realized_pnl, dec!(-1.04));

    cfg.slippage = Slippage::Percent {
        percent: dec!(0.05),
    };
    let mut e = engine(cfg);
    e.place_order(OrderRequest::market(sym(), Side::Buy, dec!(1)), 1)
        .unwrap();
    e.on_bar(&sym(), &bar(60, 123.45, 124.0, 123.0, 123.5))
        .unwrap();
    // 123.45 * 1.0005 = 123.511725 -> rounded up to 123.52
    assert_eq!(fills(&e)[0].price, dec!(123.52));
    // Limit orders never slip.
    e.place_order(
        OrderRequest::limit(sym(), Side::Sell, dec!(1), dec!(123.9)),
        61,
    )
    .unwrap();
    e.on_bar(&sym(), &bar(120, 123.5, 124.0, 123.4, 123.8))
        .unwrap();
    assert_eq!(fills(&e)[1].price, dec!(123.90));
}

#[test]
fn flip_long_to_short_in_one_order() {
    let mut e = engine(usd(dec!(10000)));
    e.place_order(OrderRequest::market(sym(), Side::Buy, dec!(10)), 1)
        .unwrap();
    e.on_tick(
        &sym(),
        &Tick {
            time: 2,
            price: 100.0,
            size: 1.0,
        },
    )
    .unwrap();
    e.place_order(OrderRequest::market(sym(), Side::Sell, dec!(15)), 3)
        .unwrap();
    e.on_tick(
        &sym(),
        &Tick {
            time: 4,
            price: 90.0,
            size: 1.0,
        },
    )
    .unwrap();
    let f = fills(&e);
    assert_eq!(f[1].realized_pnl, dec!(-100));
    assert_eq!(f[1].position_after, dec!(-5));
    let p = e.account().position(&sym()).unwrap();
    assert_eq!(
        (p.quantity, p.average_price, p.opened_at),
        (dec!(-5), dec!(90), 4)
    );
    e.on_price(&sym(), 5, dec!(80), None).unwrap();
    let s = e.summary();
    assert_eq!(s.balance, dec!(9900));
    assert_eq!(s.unrealized_pnl, dec!(50));
    assert_eq!(s.equity, dec!(9950));
    assert_eq!(s.margin_used, dec!(400));
    let v = &e.positions()[0];
    assert_eq!(
        (v.mark_price, v.notional, v.margin),
        (dec!(80), dec!(400), dec!(400))
    );
}

#[test]
fn average_price_and_partial_close() {
    let mut e = engine(usd(dec!(10000)));
    for (t, q, p) in [(1, dec!(10), 100.0), (3, dec!(30), 104.0)] {
        e.place_order(OrderRequest::market(sym(), Side::Buy, q), t)
            .unwrap();
        e.on_tick(
            &sym(),
            &Tick {
                time: t + 1,
                price: p,
                size: 1.0,
            },
        )
        .unwrap();
    }
    assert_eq!(
        e.account().position(&sym()).unwrap().average_price,
        dec!(103)
    );
    e.place_order(OrderRequest::market(sym(), Side::Sell, dec!(15)), 5)
        .unwrap();
    e.on_price(&sym(), 6, dec!(110), None).unwrap();
    let p = e.account().position(&sym()).unwrap().clone();
    assert_eq!(
        (p.quantity, p.average_price, p.opened_at),
        (dec!(25), dec!(103), 2)
    );
    assert_eq!(e.summary().stats.realized_pnl, dec!(105));
    assert_eq!(e.summary().unrealized_pnl, dec!(175)); // 25 * 7
}

#[test]
fn insufficient_margin_cancels_the_order() {
    let mut cfg = usd(dec!(1000));
    cfg.leverage = dec!(2);
    let mut e = engine(cfg);
    let too_big = e
        .place_order(OrderRequest::market(sym(), Side::Buy, dec!(25)), 1)
        .unwrap();
    let ok = e
        .place_order(OrderRequest::market(sym(), Side::Buy, dec!(20)), 1)
        .unwrap();
    e.on_price(&sym(), 2, dec!(100), None).unwrap();
    assert_eq!(
        cancels(&e),
        vec![(too_big, CancelReason::InsufficientMargin)]
    );
    assert_eq!(fills(&e)[0].order_id, Some(ok));
    let s = e.summary();
    assert_eq!(s.margin_used, dec!(1000));
    assert_eq!(s.maintenance_margin, dec!(500));
    assert_eq!(s.free_margin, dec!(0));
    assert_eq!(s.margin_level, Some(dec!(1)));
    // Closing never needs margin.
    e.close_position(&sym(), 3).unwrap();
    e.on_price(&sym(), 4, dec!(99), None).unwrap();
    assert_eq!(e.summary().balance, dec!(980));
}

#[test]
fn shorting_disabled() {
    let mut cfg = usd(dec!(1000));
    cfg.allow_short = false;
    let mut e = engine(cfg);
    let id = e
        .place_order(OrderRequest::market(sym(), Side::Sell, dec!(1)), 1)
        .unwrap();
    e.on_price(&sym(), 2, dec!(10), None).unwrap();
    assert_eq!(cancels(&e), vec![(id, CancelReason::ShortingDisabled)]);
}

#[test]
fn an_order_that_cannot_fill_is_refused_when_placed() {
    let mut cfg = usd(dec!(1000));
    cfg.leverage = dec!(2);
    let mut e = engine(cfg);
    // Without a price the check waits for the fill (the test above).
    e.on_price(&sym(), 1, dec!(100), None).unwrap();
    // 25 @ 100 needs 1250 of margin at 2x; the account has 1000.
    let err = e
        .place_order(OrderRequest::market(sym(), Side::Buy, dec!(25)), 2)
        .unwrap_err();
    assert_eq!(
        err,
        Error::InsufficientMargin {
            needed: dec!(1250),
            equity: dec!(1000)
        }
    );
    // A limit is checked at its own price: 25 @ 80 needs 1000.
    e.place_order(OrderRequest::limit(sym(), Side::Buy, dec!(25), dec!(80)), 2)
        .unwrap();
    e.place_order(OrderRequest::limit(sym(), Side::Buy, dec!(25), dec!(81)), 2)
        .unwrap_err();
    // What fits is accepted, and reducing or reduce-only orders always pass.
    e.place_order(OrderRequest::market(sym(), Side::Buy, dec!(20)), 2)
        .unwrap();
    e.on_price(&sym(), 3, dec!(100), None).unwrap();
    e.place_order(OrderRequest::market(sym(), Side::Sell, dec!(20)), 4)
        .unwrap();
    let mut exit = OrderRequest::market(sym(), Side::Sell, dec!(5));
    exit.reduce_only = true;
    e.place_order(exit, 4).unwrap();
    // Flipping to a short of 30 needs 1500.
    e.place_order(OrderRequest::market(sym(), Side::Sell, dec!(50)), 4)
        .unwrap_err();
}

fn leveraged_long() -> Engine {
    // 1000 USD, 10x, maintenance 50 % of used margin. Buy 100 @ 100.
    let mut cfg = usd(dec!(1000));
    cfg.leverage = dec!(10);
    let mut e = engine(cfg);
    e.place_order(OrderRequest::market(sym(), Side::Buy, dec!(100)), 1)
        .unwrap();
    e.on_price(&sym(), 2, dec!(100), None).unwrap();
    assert_eq!(e.summary().margin_used, dec!(1000));
    e
}

#[test]
fn liquidation_at_the_exact_price_inside_a_bar() {
    let mut e = leveraged_long();
    // A resting exit above the price (a buy below would not pass the margin check).
    let resting = e
        .place_order(
            OrderRequest::limit(sym(), Side::Sell, dec!(1), dec!(120)),
            3,
        )
        .unwrap();
    // equity(p) = 1000 + 100 (p - 100); maint(p) = 0.5 * 100 p / 10 = 5 p
    // => p* = 9000 / 95 = 94.7368..., rounded down to 94.73.
    // Path 100 -> 100.5 -> 90 -> 92.
    e.on_bar(&sym(), &bar(60, 100.0, 100.5, 90.0, 92.0))
        .unwrap();
    let liq = e
        .pending_events()
        .iter()
        .find_map(|r| match &r.event {
            Event::Liquidated {
                price,
                equity,
                margin_used,
                maintenance_margin,
                ..
            } => Some((*price, *equity, *margin_used, *maintenance_margin)),
            _ => None,
        })
        .unwrap();
    assert_eq!(liq, (dec!(94.73), dec!(473.00), dec!(947.3), dec!(473.65)));
    assert_eq!(cancels(&e), vec![(resting, CancelReason::Liquidation)]);
    let f = fills(&e);
    let last = f.last().unwrap();
    assert!(last.liquidation);
    assert_eq!(last.order_id, None);
    assert_eq!(
        (last.side, last.quantity, last.price),
        (Side::Sell, dec!(100), dec!(94.73))
    );
    assert_eq!(last.realized_pnl, dec!(-527.00));
    let s = e.summary();
    assert_eq!(s.balance, dec!(473));
    assert_eq!(s.stats.liquidations, 1);
    assert_eq!(e.account().positions().count(), 0);
    assert_eq!(e.account().orders().count(), 0);
}

#[test]
fn liquidation_gap_can_leave_a_negative_balance() {
    let mut e = leveraged_long();
    e.on_bar(&sym(), &bar(60, 89.0, 90.0, 85.0, 86.0)).unwrap();
    let last = fills(&e).pop().unwrap();
    assert!(last.liquidation);
    assert_eq!(last.price, dec!(89)); // the gap open, not 94.73
    assert_eq!(e.summary().balance, dec!(-100));
}

#[test]
fn stop_loss_at_liquidation_price_executes_first() {
    let mut e = leveraged_long();
    let sl = e
        .place_order(
            OrderRequest::stop(sym(), Side::Sell, dec!(100), dec!(94.73)),
            3,
        )
        .unwrap();
    e.on_bar(&sym(), &bar(60, 100.0, 100.5, 90.0, 92.0))
        .unwrap();
    let f = fills(&e);
    assert_eq!(f.last().unwrap().order_id, Some(sl));
    assert!(!f.last().unwrap().liquidation);
    assert_eq!(e.summary().stats.liquidations, 0);
}

#[test]
fn short_liquidation_rounds_up() {
    let mut e = engine(usd(dec!(1000)));
    e.place_order(OrderRequest::market(sym(), Side::Sell, dec!(10)), 1)
        .unwrap();
    // Fills at the open (100). equity(p) = 2000 - 10 p, maint(p) = 5 p
    // => p* = 133.33..., rounded up to 133.34. Path 100 -> 99 -> 140 -> 135.
    e.on_bar(&sym(), &bar(60, 100.0, 140.0, 99.0, 135.0))
        .unwrap();
    let last = fills(&e).pop().unwrap();
    assert!(last.liquidation);
    assert_eq!((last.side, last.price), (Side::Buy, dec!(133.34)));
    assert_eq!(last.realized_pnl, dec!(-333.40));
    assert_eq!(e.summary().balance, dec!(666.60));
}

#[test]
fn bracket_stop_loss_cancels_take_profit() {
    let mut e = engine(usd(dec!(10000)));
    let entry = e
        .place_order(
            OrderRequest::limit(sym(), Side::Buy, dec!(10), dec!(100))
                .with_bracket(Some(dec!(105)), Some(dec!(97)))
                .with_tag("long-1"),
            1,
        )
        .unwrap();
    // 101 -> 101.5 -> 99.5 -> 100.5: entry fills at 100, legs are created.
    e.on_bar(&sym(), &bar(60, 101.0, 101.5, 99.5, 100.5))
        .unwrap();
    let legs: Vec<_> = e.account().orders().cloned().collect();
    assert_eq!(legs.len(), 2);
    let (tp, sl) = (&legs[0], &legs[1]);
    assert_eq!(
        (tp.leg, tp.kind),
        (
            Some(BracketLeg::TakeProfit),
            OrderKind::Limit {
                limit_price: dec!(105)
            }
        )
    );
    assert_eq!(
        (sl.leg, sl.kind),
        (
            Some(BracketLeg::StopLoss),
            OrderKind::Stop {
                stop_price: dec!(97)
            }
        )
    );
    for leg in [tp, sl] {
        assert_eq!(leg.parent, Some(entry));
        assert_eq!(leg.side, Side::Sell);
        assert_eq!(leg.quantity, dec!(10));
        assert!(leg.reduce_only);
        assert_eq!(leg.oco_group, Some(tp.id));
        assert_eq!(leg.tag.as_deref(), Some("long-1"));
    }
    let (tp_id, sl_id) = (tp.id, sl.id);
    // 100 -> 96 -> 106 -> 99: the low comes first, so the stop loss wins.
    e.on_bar(&sym(), &bar(120, 100.0, 106.0, 96.0, 99.0))
        .unwrap();
    let last = fills(&e).pop().unwrap();
    assert_eq!(
        (last.order_id, last.price, last.realized_pnl),
        (Some(sl_id), dec!(97), dec!(-30))
    );
    assert_eq!(cancels(&e), vec![(tp_id, CancelReason::Oco)]);
    assert_eq!(e.account().orders().count(), 0);
}

#[test]
fn bracket_take_profit_when_high_is_nearer() {
    let mut e = engine(usd(dec!(10000)));
    e.place_order(
        OrderRequest::market(sym(), Side::Buy, dec!(10))
            .with_bracket(Some(dec!(105)), Some(dec!(97))),
        1,
    )
    .unwrap();
    // Path 100 -> 106 -> 93 -> 98 (the high is nearer): the entry fills at
    // the open, the legs are created, and the take profit at 105 is hit
    // before the stop loss at 97.
    e.on_bar(&sym(), &bar(60, 100.0, 106.0, 93.0, 98.0))
        .unwrap();
    let f = fills(&e);
    assert_eq!(f.len(), 2);
    assert_eq!((f[1].price, f[1].realized_pnl), (dec!(105), dec!(50)));
    assert_eq!(e.account().orders().count(), 0);
}

#[test]
fn bracket_validation() {
    let mut e = engine(usd(dec!(10000)));
    let bad = OrderRequest::limit(sym(), Side::Buy, dec!(1), dec!(100))
        .with_bracket(Some(dec!(99)), None);
    assert!(matches!(
        e.place_order(bad, 1),
        Err(Error::InvalidBracket(_))
    ));
    let bad = OrderRequest::limit(sym(), Side::Sell, dec!(1), dec!(100))
        .with_bracket(None, Some(dec!(99)));
    assert!(matches!(
        e.place_order(bad, 1),
        Err(Error::InvalidBracket(_))
    ));
    let bad = OrderRequest::market(sym(), Side::Buy, dec!(1))
        .with_bracket(Some(dec!(90)), Some(dec!(95)));
    assert!(matches!(
        e.place_order(bad, 1),
        Err(Error::InvalidBracket(_))
    ));
    let ok = OrderRequest::limit(sym(), Side::Sell, dec!(1), dec!(100))
        .with_bracket(Some(dec!(90)), Some(dec!(105)));
    assert!(e.place_order(ok, 1).is_ok());
}

#[test]
fn oco_pair_breakout_or_dip() {
    let mut e = engine(usd(dec!(10000)));
    let (stop, limit) = e
        .place_oco(
            OrderRequest::stop(sym(), Side::Buy, dec!(10), dec!(110)),
            OrderRequest::limit(sym(), Side::Buy, dec!(10), dec!(90)),
            1,
        )
        .unwrap();
    assert_eq!(e.account().order(limit).unwrap().oco_group, Some(stop));
    // 100 -> 99 -> 111 -> 110: the stop triggers at 110.
    e.on_bar(&sym(), &bar(60, 100.0, 111.0, 99.0, 110.0))
        .unwrap();
    assert_eq!(fills(&e)[0].order_id, Some(stop));
    assert_eq!(fills(&e)[0].price, dec!(110));
    assert_eq!(cancels(&e), vec![(limit, CancelReason::Oco)]);
}

#[test]
fn partial_fills_grow_bracket_legs_and_oco_reduces() {
    let mut cfg = usd(dec!(10000));
    cfg.volume_limit = Some(dec!(0.1));
    cfg.commission = CommissionModel::per_order(dec!(1));
    let mut e = engine(cfg);
    let entry = e
        .place_order(
            OrderRequest::limit(sym(), Side::Buy, dec!(30), dec!(100))
                .with_bracket(Some(dec!(110)), Some(dec!(95))),
            1,
        )
        .unwrap();
    // Volume 100 -> at most 10 per bar.
    e.on_bar(&sym(), &vbar(60, 101.0, 101.0, 99.0, 100.0, 100.0))
        .unwrap();
    e.on_bar(&sym(), &vbar(120, 100.0, 100.5, 99.8, 100.2, 100.0))
        .unwrap();
    let o = e.account().order(entry).unwrap();
    assert_eq!((o.filled_quantity, o.commission), (dec!(20), dec!(1)));
    let f = fills(&e);
    assert_eq!(
        f.iter().map(|f| f.commission).collect::<Vec<_>>(),
        vec![dec!(1), dec!(0)]
    );
    // Partial fill + cancel: the legs keep the filled 20.
    e.cancel_order(entry, 121).unwrap();
    let legs: Vec<_> = e.account().orders().map(|o| (o.id, o.quantity)).collect();
    assert_eq!(legs.len(), 2);
    assert!(legs.iter().all(|(_, q)| *q == dec!(20)));
    let (tp, sl) = (legs[0].0, legs[1].0);

    // Volume 50 -> 5: the take profit fills 5 at 110, the stop loss shrinks to 15.
    e.on_bar(&sym(), &vbar(180, 104.0, 111.0, 103.0, 110.0, 50.0))
        .unwrap();
    assert_eq!(e.account().order(tp).unwrap().filled_quantity, dec!(5));
    assert_eq!(e.account().order(sl).unwrap().quantity, dec!(15));
    assert_eq!(e.account().position_quantity(&sym()), dec!(15));
    assert_eq!(e.account().balance(), dec!(10048)); // -1 + 50 - 1

    // The rest of the take profit fills at the open, the stop loss is cancelled.
    e.on_bar(&sym(), &vbar(240, 110.0, 110.0, 94.0, 95.0, 1000.0))
        .unwrap();
    let last = fills(&e).pop().unwrap();
    assert_eq!(
        (last.order_id, last.quantity, last.commission),
        (Some(tp), dec!(15), dec!(0))
    );
    assert_eq!(cancels(&e).last(), Some(&(sl, CancelReason::Oco)));
    assert_eq!(e.account().balance(), dec!(10198));
    assert_eq!(e.account().orders().count(), 0);
}

#[test]
fn stop_limit_triggers_then_fills() {
    let mut e = engine(usd(dec!(10000)));
    let id = e
        .place_order(
            OrderRequest::stop_limit(sym(), Side::Buy, dec!(1), dec!(105), dec!(106)),
            1,
        )
        .unwrap();
    // 100 -> 99 -> 107 -> 106.5: triggers at 105 and fills there (within the limit).
    e.on_bar(&sym(), &bar(60, 100.0, 107.0, 99.0, 106.5))
        .unwrap();
    assert!(
        e.pending_events()
            .iter()
            .any(|r| r.event == Event::OrderTriggered { order_id: id })
    );
    assert_eq!(fills(&e)[0].price, dec!(105));

    // Gap above the limit: triggers at the open (108) but waits for 106.
    let mut e = engine(usd(dec!(10000)));
    let id = e
        .place_order(
            OrderRequest::stop_limit(sym(), Side::Buy, dec!(1), dec!(105), dec!(106)),
            1,
        )
        .unwrap();
    e.on_bar(&sym(), &bar(60, 108.0, 108.5, 107.0, 108.0))
        .unwrap();
    assert!(fills(&e).is_empty());
    assert!(e.account().order(id).unwrap().triggered);
    assert!(matches!(
        e.modify_order(
            id,
            OrderModify {
                stop_price: Some(dec!(104)),
                ..Default::default()
            },
            61
        ),
        Err(Error::InvalidModify(_))
    ));
    // 108 -> 109 -> 105.5 -> 107: fills at the limit on the way down.
    e.on_bar(&sym(), &bar(120, 108.0, 109.0, 105.5, 107.0))
        .unwrap();
    assert_eq!(fills(&e)[0].price, dec!(106));
}

#[test]
fn limit_fills_at_better_gap_price() {
    let mut e = engine(usd(dec!(10000)));
    e.place_order(OrderRequest::limit(sym(), Side::Buy, dec!(1), dec!(100)), 1)
        .unwrap();
    e.on_bar(&sym(), &bar(60, 95.0, 96.0, 94.0, 95.5)).unwrap();
    assert_eq!(fills(&e)[0].price, dec!(95));
}

#[test]
fn modify_and_cancel() {
    let mut e = engine(usd(dec!(10000)));
    let id = e
        .place_order(OrderRequest::limit(sym(), Side::Buy, dec!(10), dec!(90)), 1)
        .unwrap();
    e.modify_order(
        id,
        OrderModify {
            quantity: Some(dec!(5)),
            limit_price: Some(dec!(95.004)),
            stop_price: None,
        },
        2,
    )
    .unwrap();
    let o = e.account().order(id).unwrap();
    assert_eq!(
        (o.quantity, o.kind),
        (
            dec!(5),
            OrderKind::Limit {
                limit_price: dec!(95.00)
            }
        )
    );
    assert!(matches!(
        e.modify_order(
            id,
            OrderModify {
                stop_price: Some(dec!(1)),
                ..Default::default()
            },
            3
        ),
        Err(Error::InvalidModify(_))
    ));
    assert!(matches!(
        e.modify_order(
            id,
            OrderModify {
                quantity: Some(dec!(0)),
                ..Default::default()
            },
            3
        ),
        Err(Error::InvalidQuantity(_))
    ));
    // No-op modifications emit nothing.
    let n = e.pending_events().len();
    e.modify_order(id, OrderModify::default(), 3).unwrap();
    assert_eq!(e.pending_events().len(), n);

    e.cancel_order(id, 4).unwrap();
    assert_eq!(e.cancel_order(id, 5), Err(Error::UnknownOrder(id)));
    e.on_bar(&sym(), &bar(60, 96.0, 97.0, 94.0, 95.0)).unwrap();
    assert!(fills(&e).is_empty());
}

#[test]
fn modify_quantity_must_exceed_filled() {
    let mut cfg = usd(dec!(10000));
    cfg.volume_limit = Some(dec!(0.5));
    let mut e = engine(cfg);
    let id = e
        .place_order(
            OrderRequest::limit(sym(), Side::Buy, dec!(10), dec!(100)),
            1,
        )
        .unwrap();
    e.on_bar(&sym(), &vbar(60, 100.0, 100.0, 100.0, 100.0, 8.0))
        .unwrap();
    assert_eq!(e.account().order(id).unwrap().filled_quantity, dec!(4));
    assert!(matches!(
        e.modify_order(
            id,
            OrderModify {
                quantity: Some(dec!(4)),
                ..Default::default()
            },
            61
        ),
        Err(Error::InvalidModify(_))
    ));
    e.modify_order(
        id,
        OrderModify {
            quantity: Some(dec!(6)),
            ..Default::default()
        },
        61,
    )
    .unwrap();
    e.on_bar(&sym(), &vbar(120, 100.0, 100.0, 100.0, 100.0, 8.0))
        .unwrap();
    assert!(e.account().order(id).is_none());
    assert_eq!(e.account().position_quantity(&sym()), dec!(6));
}

#[test]
fn day_orders_expire() {
    let mut e = engine(usd(dec!(10000)));
    let other: Symbol = "TEST:XYZ".parse().unwrap();
    let day = e
        .place_order(
            OrderRequest::limit(sym(), Side::Buy, dec!(1), dec!(90)).day(),
            1,
        )
        .unwrap();
    let gtc = e
        .place_order(OrderRequest::limit(sym(), Side::Buy, dec!(1), dec!(90)), 1)
        .unwrap();
    let day_other = e
        .place_order(
            OrderRequest::limit(other.clone(), Side::Buy, dec!(1), dec!(90)).day(),
            1,
        )
        .unwrap();
    e.expire_day_orders(Some(&sym()), 100).unwrap();
    assert_eq!(cancels(&e), vec![(day, CancelReason::Expired)]);
    assert!(e.account().order(gtc).is_some());
    e.expire_day_orders(None, 200).unwrap();
    assert_eq!(cancels(&e)[1], (day_other, CancelReason::Expired));
}

#[test]
fn single_day_order_expires() {
    let mut e = engine(usd(dec!(10000)));
    let first = e
        .place_order(
            OrderRequest::limit(sym(), Side::Buy, dec!(1), dec!(90)).day(),
            1,
        )
        .unwrap();
    let second = e
        .place_order(
            OrderRequest::limit(sym(), Side::Buy, dec!(1), dec!(91)).day(),
            2,
        )
        .unwrap();
    let gtc = e
        .place_order(OrderRequest::limit(sym(), Side::Buy, dec!(1), dec!(90)), 3)
        .unwrap();
    e.expire_order(first, 100).unwrap();
    assert_eq!(cancels(&e), vec![(first, CancelReason::Expired)]);
    assert!(e.account().order(second).is_some());
    assert!(matches!(
        e.expire_order(gtc, 100),
        Err(Error::InvalidModify(_))
    ));
    assert_eq!(e.expire_order(first, 100), Err(Error::UnknownOrder(first)));
    assert!(e.account().order(gtc).is_some());
}

#[test]
fn reduce_only_clips_and_cancels() {
    let mut e = engine(usd(dec!(10000)));
    assert_eq!(
        e.place_order(
            OrderRequest::market(sym(), Side::Sell, dec!(1)).reduce_only(),
            1
        ),
        Err(Error::ReduceOnlyWithoutPosition)
    );
    e.place_order(OrderRequest::market(sym(), Side::Buy, dec!(10)), 1)
        .unwrap();
    e.on_price(&sym(), 2, dec!(100), None).unwrap();
    let ro = e
        .place_order(
            OrderRequest::limit(sym(), Side::Sell, dec!(20), dec!(110)).reduce_only(),
            3,
        )
        .unwrap();
    let other = e
        .place_order(
            OrderRequest::stop(sym(), Side::Sell, dec!(10), dec!(90)).reduce_only(),
            3,
        )
        .unwrap();
    e.on_price(&sym(), 4, dec!(111), None).unwrap();
    let f = fills(&e);
    assert_eq!(
        (f[1].quantity, f[1].price, f[1].realized_pnl),
        (dec!(10), dec!(111), dec!(110))
    );
    assert_eq!(
        cancels(&e),
        vec![
            (ro, CancelReason::PositionClosed),
            (other, CancelReason::PositionClosed)
        ]
    );
}

#[test]
fn manual_close_cancels_bracket_legs() {
    let mut e = engine(usd(dec!(10000)));
    e.place_order(
        OrderRequest::market(sym(), Side::Buy, dec!(5))
            .with_bracket(Some(dec!(120)), Some(dec!(80))),
        1,
    )
    .unwrap();
    e.on_price(&sym(), 2, dec!(100), None).unwrap();
    assert_eq!(e.account().orders().count(), 2);
    e.close_position(&sym(), 3).unwrap();
    e.on_price(&sym(), 4, dec!(101), None).unwrap();
    assert_eq!(e.account().orders().count(), 0);
    assert_eq!(e.summary().balance, dec!(10005));
    assert_eq!(e.close_position(&sym(), 5), Ok(None));
}

#[test]
fn deposits_withdrawals_and_reset() {
    let mut e = engine(usd(dec!(1000)));
    e.deposit(dec!(500), Some("top up".into()), 1).unwrap();
    assert_eq!(e.summary().balance, dec!(1500));
    e.place_order(OrderRequest::market(sym(), Side::Buy, dec!(10)), 2)
        .unwrap();
    e.on_price(&sym(), 3, dec!(100), None).unwrap();
    // free margin = 1500 - 1000
    assert_eq!(
        e.withdraw(dec!(501), None, 4),
        Err(Error::InsufficientFunds)
    );
    e.withdraw(dec!(500), None, 4).unwrap();
    assert_eq!(e.summary().stats.net_deposits, dec!(0));
    assert_eq!(
        e.deposit(dec!(0), None, 5),
        Err(Error::InvalidAmount(dec!(0)))
    );
    assert!(matches!(
        e.register_symbol(sym(), SymbolSpec::default(), 5),
        Err(Error::SymbolInUse(_))
    ));
    e.reset(Some(dec!(2500)), 6).unwrap();
    let s = e.summary();
    assert_eq!(
        (s.balance, s.equity, s.margin_used),
        (dec!(2500), dec!(2500), dec!(0))
    );
    assert_eq!(e.account().positions().count(), 0);
    assert_eq!(e.account().config().starting_balance, dec!(2500));
    // Ids keep counting after a reset.
    let id = e
        .place_order(OrderRequest::market(sym(), Side::Buy, dec!(1)), 7)
        .unwrap();
    assert_eq!(id, OrderId(2));
}

#[test]
fn invalid_inputs() {
    let mut e = engine(usd(dec!(1000)));
    assert!(matches!(
        e.place_order(OrderRequest::market(sym(), Side::Buy, dec!(0)), 1),
        Err(Error::InvalidQuantity(_))
    ));
    assert!(matches!(
        e.place_order(OrderRequest::limit(sym(), Side::Buy, dec!(1), dec!(-1)), 1),
        Err(Error::InvalidPrice(_))
    ));
    assert!(matches!(
        e.place_order(
            OrderRequest::limit(sym(), Side::Buy, dec!(1), dec!(0.001)),
            1
        ),
        Err(Error::InvalidPrice(_))
    )); // rounds to 0 on a 0.01 tick
    assert!(matches!(
        e.on_bar(&sym(), &bar(1, 100.0, 99.0, 98.0, 100.0)),
        Err(Error::InvalidBar(_))
    ));
    assert!(matches!(
        e.on_bar(&sym(), &bar(1, f64::NAN, 99.0, 98.0, 100.0)),
        Err(Error::InvalidPrice(_))
    ));
    assert!(matches!(
        e.on_price(&sym(), 1, dec!(0), None),
        Err(Error::InvalidPrice(_))
    ));
    assert!(matches!(
        e.on_bar(&sym(), &bar(1, 1e13, 1e13, 1e13, 1e13)),
        Err(Error::InvalidPrice(_))
    ));
    let mut bad = usd(dec!(1));
    bad.leverage = dec!(0);
    assert!(matches!(Engine::new(bad, 0), Err(Error::InvalidConfig(_))));
}

#[test]
fn intrabar_path_order() {
    assert_eq!(
        intrabar_path(dec!(10), dec!(12), dec!(9), dec!(11)),
        [dec!(10), dec!(9), dec!(12), dec!(11)]
    );
    assert_eq!(
        intrabar_path(dec!(10), dec!(11), dec!(8), dec!(9)),
        [dec!(10), dec!(11), dec!(8), dec!(9)]
    );
    // tie: high first
    assert_eq!(
        intrabar_path(dec!(10), dec!(11), dec!(9), dec!(10)),
        [dec!(10), dec!(11), dec!(9), dec!(10)]
    );
}

/// A scenario touching most features, used by the replay tests.
fn scenario(e: &mut Engine, bars: &[Bar]) {
    let s = sym();
    for (i, b) in bars.iter().enumerate() {
        let t = b.time - 1;
        match i % 5 {
            0 => {
                e.place_order(
                    OrderRequest::market(s.clone(), Side::Buy, dec!(3))
                        .with_bracket(Some(dec!(1.03) * Decimal::try_from(b.open).unwrap()), None),
                    t,
                )
                .unwrap();
            }
            1 => {
                let _ = e.place_oco(
                    OrderRequest::limit(
                        s.clone(),
                        Side::Buy,
                        dec!(2),
                        Decimal::try_from(b.open - 2.0).unwrap(),
                    ),
                    OrderRequest::stop(
                        s.clone(),
                        Side::Sell,
                        dec!(2),
                        Decimal::try_from(b.open - 3.0).unwrap(),
                    ),
                    t,
                );
            }
            2 => {
                let first = e.account().orders().next().map(|o| o.id);
                if let Some(o) = first {
                    e.cancel_order(o, t).unwrap();
                }
            }
            3 => {
                e.close_position(&s, t).unwrap();
            }
            _ => {
                e.place_order(
                    OrderRequest::stop_limit(
                        s.clone(),
                        Side::Sell,
                        dec!(1),
                        Decimal::try_from(b.open - 1.0).unwrap(),
                        Decimal::try_from(b.open - 1.5).unwrap(),
                    ),
                    t,
                )
                .unwrap();
            }
        }
        e.on_bar(&s, b).unwrap();
    }
}

fn bars() -> Vec<Bar> {
    // Deterministic pseudo-random walk (LCG), no floats accumulate: prices
    // are whole cents.
    let mut seed: u64 = 42;
    let mut price: i64 = 10_000; // cents
    (0..60)
        .map(|i| {
            let mut r = || {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                ((seed >> 33) % 400) as i64
            };
            let o = price;
            let c = (o + r() - 200).max(100);
            let h = o.max(c) + r() / 2;
            let l = (o.min(c) - r() / 2).max(50);
            price = c;
            bar(
                (i + 1) * 60_000,
                o as f64 / 100.0,
                h as f64 / 100.0,
                l as f64 / 100.0,
                c as f64 / 100.0,
            )
        })
        .collect()
}

fn run_scenario() -> Engine {
    let mut cfg = usd(dec!(5000));
    cfg.leverage = dec!(5);
    cfg.commission = CommissionModel::percent(dec!(0.05)).with_minimum(dec!(0.5));
    cfg.slippage = Slippage::Ticks { ticks: 1 };
    cfg.volume_limit = Some(dec!(0.002));
    let mut e = engine(cfg);
    scenario(&mut e, &bars());
    e
}

#[test]
fn deterministic_replay() {
    let a = run_scenario();
    let b = run_scenario();
    let ja = serde_json::to_string(a.pending_events()).unwrap();
    let jb = serde_json::to_string(b.pending_events()).unwrap();
    assert_eq!(ja, jb);
    assert!(fills(&a).len() > 10, "scenario should trade");

    // state = fold(events)
    let events = a.pending_events().to_vec();
    let rebuilt = Account::from_events(&events).unwrap();
    assert_eq!(&rebuilt, a.account());

    // JSON round trip of the log and of the ledger.
    let decoded: Vec<EventRecord> = serde_json::from_str(&ja).unwrap();
    assert_eq!(decoded, events);
    let snapshot = serde_json::to_string(a.account()).unwrap();
    let back: Account = serde_json::from_str(&snapshot).unwrap();
    assert_eq!(&back, a.account());

    // Restoring mid-way and continuing produces the same events.
    let all = bars();
    let mut first = engine({
        let mut cfg = usd(dec!(5000));
        cfg.leverage = dec!(5);
        cfg.commission = CommissionModel::percent(dec!(0.05)).with_minimum(dec!(0.5));
        cfg.slippage = Slippage::Ticks { ticks: 1 };
        cfg.volume_limit = Some(dec!(0.002));
        cfg
    });
    scenario(&mut first, &all[..30]);
    let head = first.take_events();
    let mut restored = Engine::restore(&head).unwrap();
    assert_eq!(restored.account(), first.account());
    // Continue both with the second half (indices keep the same phase: 30 % 5 == 0).
    scenario(&mut restored, &all[30..]);
    let mut full = head.clone();
    full.extend(restored.take_events());
    assert_eq!(full, events);
}

#[test]
fn liquidation_closes_every_symbol() {
    let b: Symbol = "TEST:B".parse().unwrap();
    let mut cfg = usd(dec!(1000));
    cfg.leverage = dec!(10);
    let mut e = engine(cfg);
    e.register_symbol(b.clone(), SymbolSpec::with_tick(dec!(0.01)), 0)
        .unwrap();
    e.place_order(OrderRequest::market(sym(), Side::Buy, dec!(50)), 1)
        .unwrap();
    e.on_price(&sym(), 2, dec!(100), None).unwrap();
    e.place_order(OrderRequest::market(b.clone(), Side::Buy, dec!(50)), 3)
        .unwrap();
    e.on_price(&b, 4, dec!(100), None).unwrap();
    assert_eq!(e.summary().free_margin, dec!(0));
    // equity(p) = 1000 + 50 (p - 100); maint(p) = 0.05 (5000 + 50 p)
    // => p* = 4250 / 47.5 = 89.4736..., rounded down to 89.47.
    e.on_bar(&sym(), &bar(60, 100.0, 100.0, 80.0, 85.0))
        .unwrap();
    let liq: Vec<_> = fills(&e)
        .iter()
        .filter(|f| f.liquidation)
        .map(|f| (f.symbol.to_string(), f.price, f.realized_pnl))
        .collect();
    assert_eq!(
        liq,
        vec![
            ("TEST:ABC".to_string(), dec!(89.47), dec!(-526.50)),
            ("TEST:B".to_string(), dec!(100), dec!(0)),
        ]
    );
    assert_eq!(e.summary().balance, dec!(473.5));
    assert_eq!(e.account().positions().count(), 0);
}

#[test]
fn replay_errors() {
    assert_eq!(Account::from_events(&[]), Err(ReplayError::Empty));
    let e = engine(usd(dec!(1)));
    let mut log = e.pending_events().to_vec();
    assert!(Account::from_events(&log[1..]).is_err());
    log[1].seq = 5;
    assert_eq!(
        Account::from_events(&log),
        Err(ReplayError::OutOfSequence {
            expected: 2,
            got: 5
        })
    );
}

#[test]
fn event_wire_format() {
    let mut e = engine(usd(dec!(1000)));
    e.place_order(OrderRequest::market(sym(), Side::Buy, dec!(1.5)), 1)
        .unwrap();
    e.on_price(&sym(), 2, dec!(10), None).unwrap();
    let fill = e.pending_events().last().unwrap();
    let json = serde_json::to_value(fill).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "seq": 4,
            "time": 2,
            "event": {
                "type": "filled",
                "fill": {
                    "id": 1,
                    "order_id": 1,
                    "symbol": "TEST:ABC",
                    "side": "buy",
                    "quantity": "1.5",
                    "price": "10.00",
                    "commission": "0",
                    "realized_pnl": "0",
                    "position_after": "1.5",
                    "liquidation": false
                }
            }
        })
    );
}

#[test]
fn the_margin_refusal_reads_in_cents() {
    let e = Error::InsufficientMargin {
        needed: dec!(51968.8108),
        equity: dec!(9998.934800000000000),
    };
    assert_eq!(
        e.to_string(),
        "not enough margin: the order needs 51968.81 of margin, the account would have 9998.93 of equity"
    );
}

#[test]
fn a_backtest_can_leave_the_check_to_the_fill() {
    let mut cfg = usd(dec!(1000));
    cfg.leverage = dec!(2);
    let mut e = engine(cfg);
    e.on_price(&sym(), 1, dec!(100), None).unwrap();
    e.check_margin_on_place(false);
    let id = e
        .place_order(OrderRequest::market(sym(), Side::Buy, dec!(25)), 2)
        .unwrap();
    e.on_price(&sym(), 3, dec!(100), None).unwrap();
    assert!(e.account().order(id).is_none());
    assert!(e.positions().is_empty());
}
