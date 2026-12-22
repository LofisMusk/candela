//! Golden tests for `strategy.*`: small hand-made bar sets, expected fills,
//! trades and metrics computed by hand from Pine's documented behaviour and
//! our fill model (see `docs/pine.md`, section "Strategies").
//!
//! Intrabar path reminder: `open -> nearer extreme -> other extreme -> close`
//! (ties: high first). Orders placed on bar `n` fill from bar `n + 1`'s open,
//! or at bar `n`'s close with `process_orders_on_close`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use candela_model::Bar;
use candela_pine::strategy::{StrategyReport, TradeReport};
use candela_pine::{HostContext, Limits, Runtime, StrategyProps, compile};

const DAY: i64 = 86_400_000;
/// 2024-01-01T00:00Z.
const T0: i64 = 1_704_067_200_000;

fn bars(ohlc: &[(f64, f64, f64, f64)]) -> Vec<Bar> {
    ohlc.iter()
        .enumerate()
        .map(|(i, &(open, high, low, close))| Bar {
            time: T0 + i as i64 * DAY,
            open,
            high,
            low,
            close,
            volume: 1000.0,
        })
        .collect()
}

fn runtime(src: &str) -> Runtime {
    let prog = compile(src).unwrap_or_else(|d| panic!("compile errors: {d:?}"));
    Runtime::new(prog, HostContext::default(), Limits::default())
}

/// Runs `src` over `bars`; returns the report and every plot's values per bar.
fn run_full(
    src: &str,
    bars: &[Bar],
    props: Option<StrategyProps>,
) -> (StrategyReport, Vec<Vec<f64>>) {
    let mut rt = runtime(src);
    if let Some(p) = props {
        assert!(rt.set_strategy_props(p));
    }
    let outs = rt
        .run_history(bars)
        .unwrap_or_else(|e| panic!("runtime error: {e}"));
    let plots = (0..rt.info().plots.len())
        .map(|id| outs.iter().map(|o| o.plots[id].values[0]).collect())
        .collect();
    let report = rt.strategy_report().unwrap();
    check_invariants(&report);
    (report, plots)
}

fn run(src: &str, bars: &[Bar]) -> StrategyReport {
    run_full(src, bars, None).0
}

/// Equity always equals initial capital + closed profit + open profit (the
/// paper engine's ledger and the broker's trade list agree), and the
/// position after the last fill equals the open trades.
fn check_invariants(r: &StrategyReport) {
    let all = &r.performance.all;
    let expected = r.initial_capital + all.net_profit + all.open_pl;
    assert!(
        (r.final_equity - expected).abs() < 1e-6,
        "equity {} != initial + net + open = {expected}",
        r.final_equity
    );
    let open: f64 = r
        .trades
        .iter()
        .filter(|t| t.open)
        .map(|t| if t.direction == "long" { t.qty } else { -t.qty })
        .sum();
    let last = r.fills.last().map_or(0.0, |f| f.position_after);
    assert!(
        (open - last).abs() < 1e-9,
        "open trades {open} vs position {last}"
    );
}

fn src(body: &str, args: &str) -> String {
    format!("//@version=6\nstrategy(\"T\", initial_capital = 1000{args})\n{body}\n")
}

/// `(entry bar, entry price, exit bar, exit price, qty, profit)` of closed trades.
fn closed(r: &StrategyReport) -> Vec<(i64, f64, i64, f64, f64, f64)> {
    r.trades
        .iter()
        .filter(|t| !t.open)
        .map(|t| {
            (
                t.entry_bar_index,
                t.entry_price,
                t.exit_bar_index.unwrap(),
                t.exit_price.unwrap(),
                t.qty,
                round(t.profit),
            )
        })
        .collect()
}

fn open_trades(r: &StrategyReport) -> Vec<&TradeReport> {
    r.trades.iter().filter(|t| t.open).collect()
}

/// `(bar, side, price, qty, id)` of every fill.
fn fills(r: &StrategyReport) -> Vec<(i64, &str, f64, f64, &str)> {
    r.fills
        .iter()
        .map(|f| (f.bar_index, f.side.as_str(), f.price, f.qty, f.id.as_str()))
        .collect()
}

fn round(x: f64) -> f64 {
    (x * 1e8).round() / 1e8
}

fn equity(r: &StrategyReport) -> Vec<f64> {
    r.equity.iter().map(|p| round(p.equity)).collect()
}

/// Five bars used by several tests.
fn five() -> Vec<Bar> {
    bars(&[
        (100.0, 101.0, 99.0, 100.0),
        (101.0, 103.0, 100.0, 102.0),
        (102.0, 106.0, 101.0, 105.0),
        (104.0, 105.0, 98.0, 99.0),
        (99.0, 100.0, 97.0, 98.0),
    ])
}

// ---------------------------------------------------------------------------
// strategy.entry / strategy.close, fill timing

#[test]
fn entry_and_close_fill_at_next_open() {
    let s = src(
        "if bar_index == 0\n    strategy.entry(\"L\", strategy.long, qty = 2)\n\
         if bar_index == 2\n    strategy.close(\"L\")",
        "",
    );
    let r = run(&s, &five());
    // Entry placed on bar 0 fills at bar 1's open (101); the close placed on bar 2
    // fills at bar 3's open (104): (104 - 101) * 2 = 6.
    assert_eq!(closed(&r), [(1, 101.0, 3, 104.0, 2.0, 6.0)]);
    assert_eq!(
        fills(&r),
        [
            (1, "buy", 101.0, 2.0, "L"),
            (3, "sell", 104.0, 2.0, "Close L")
        ]
    );
    let t = &r.trades[0];
    assert_eq!(t.entry_id, "L");
    assert_eq!(t.exit_id.as_deref(), Some("Close L"));
    assert_eq!(t.bars_in_trade, 2);
    // Bar 1 path after the fill: 101 -> 100 -> 103 -> 102; bar 2: 102 -> 101 -> 106 -> 105.
    // Run-up (106 - 101) * 2 = 10, drawdown (101 - 100) * 2 = 2.
    assert_eq!(t.run_up, 10.0);
    assert_eq!(t.drawdown, 2.0);
    assert_eq!(round(t.run_up_percent), round(10.0 / 202.0 * 100.0));
    assert_eq!(round(t.profit_percent), round(6.0 / 202.0 * 100.0));
    // Equity at the closes: 1000, 1000 + 2, 1000 + 8, 1006, 1006.
    assert_eq!(equity(&r), [1000.0, 1002.0, 1008.0, 1006.0, 1006.0]);
    assert_eq!(r.max_drawdown, 2.0);
    assert_eq!(r.max_run_up, 8.0);
    assert_eq!(r.performance.all.net_profit, 6.0);
    assert_eq!(r.performance.long.total_closed_trades, 1);
    assert_eq!(r.performance.short.total_closed_trades, 0);
    // Buy & hold from the first close (100) to the last (98).
    assert_eq!(round(r.buy_hold_return_percent), -2.0);
    assert_eq!(round(r.buy_hold_return), -20.0);
}

#[test]
fn process_orders_on_close_fills_at_the_same_close() {
    let s = src(
        "if bar_index == 0\n    strategy.entry(\"L\", strategy.long, qty = 2)\n\
         if bar_index == 2\n    strategy.close(\"L\")",
        ", process_orders_on_close = true",
    );
    let r = run(&s, &five());
    // Entry at bar 0's close (100), exit at bar 2's close (105).
    assert_eq!(closed(&r), [(0, 100.0, 2, 105.0, 2.0, 10.0)]);
    assert_eq!(equity(&r), [1000.0, 1004.0, 1010.0, 1010.0, 1010.0]);
}

#[test]
fn close_immediately_fills_at_this_close() {
    let s = src(
        "if bar_index == 0\n    strategy.entry(\"L\", strategy.long, qty = 1)\n\
         if bar_index == 2\n    strategy.close(\"L\", immediately = true)\n\
         plot(strategy.position_size)",
        "",
    );
    let (r, plots) = run_full(&s, &five(), None);
    assert_eq!(closed(&r), [(1, 101.0, 2, 105.0, 1.0, 4.0)]);
    // The script sees the flat position right after the call on bar 2.
    assert_eq!(plots[0], [0.0, 1.0, 0.0, 0.0, 0.0]);
}

// ---------------------------------------------------------------------------
// Reversal, pyramiding, strategy.order

#[test]
fn entry_reverses_an_opposite_position() {
    let s = src(
        "if bar_index == 0\n    strategy.entry(\"L\", strategy.long, qty = 1)\n\
         if bar_index == 1\n    strategy.entry(\"S\", strategy.short, qty = 2)",
        "",
    );
    let r = run(&s, &five());
    // One sell of 1 + 2 at bar 2's open closes L and opens S.
    assert_eq!(
        fills(&r),
        [(1, "buy", 101.0, 1.0, "L"), (2, "sell", 102.0, 3.0, "S")]
    );
    assert_eq!(closed(&r), [(1, 101.0, 2, 102.0, 1.0, 1.0)]);
    assert_eq!(r.trades[0].exit_id.as_deref(), Some("S"));
    let open = open_trades(&r);
    assert_eq!(open.len(), 1);
    assert_eq!(
        (open[0].direction.as_str(), open[0].entry_price, open[0].qty),
        ("short", 102.0, 2.0)
    );
    // Open short 2 @ 102 at the last close 98: +8.
    assert_eq!(open[0].profit, 8.0);
    assert_eq!(equity(&r), [1000.0, 1001.0, 995.0, 1007.0, 1009.0]);
    assert_eq!(r.performance.long.max_contracts_held, 1.0);
    assert_eq!(r.performance.short.max_contracts_held, 2.0);
    assert_eq!(r.performance.short.open_pl, 8.0);
    assert_eq!(r.performance.all.max_contracts_held, 2.0);
}

#[test]
fn pyramiding_limits_entries_in_one_direction() {
    let body = "if bar_index <= 2\n    strategy.entry(\"L\", strategy.long, qty = 1)";
    // Default (0 = one entry): only bar 1's fill.
    let r = run(&src(body, ""), &five());
    let open: Vec<f64> = open_trades(&r).iter().map(|t| t.entry_price).collect();
    assert_eq!(open, [101.0]);
    // pyramiding = 2: fills at bar 1 and bar 2 opens, the third call is ignored.
    let r = run(&src(body, ", pyramiding = 2"), &five());
    let open: Vec<f64> = open_trades(&r).iter().map(|t| t.entry_price).collect();
    assert_eq!(open, [101.0, 102.0]);
    assert_eq!(r.performance.long.max_contracts_held, 2.0);
}

#[test]
fn pyramiding_is_checked_again_at_fill_time() {
    // Two entries placed on the same bar while flat: only the first fills.
    let s = src(
        "if bar_index == 0\n    strategy.entry(\"A\", strategy.long, qty = 1)\n    \
         strategy.entry(\"B\", strategy.long, qty = 1)",
        "",
    );
    let r = run(&s, &five());
    assert_eq!(fills(&r), [(1, "buy", 101.0, 1.0, "A")]);
}

#[test]
fn order_nets_against_the_position() {
    let s = src(
        "if bar_index == 0\n    strategy.order(\"B\", strategy.long, qty = 3)\n\
         if bar_index == 1\n    strategy.order(\"S1\", strategy.short, qty = 1)\n\
         if bar_index == 2\n    strategy.order(\"S2\", strategy.short, qty = 4)",
        "",
    );
    let r = run(&s, &five());
    // Sell 1 reduces B (FIFO); sell 4 closes the other 2 and opens a 2-lot short.
    assert_eq!(
        closed(&r),
        [
            (1, 101.0, 2, 102.0, 1.0, 1.0),
            (1, 101.0, 3, 104.0, 2.0, 6.0)
        ]
    );
    let exits: Vec<&str> = r
        .trades
        .iter()
        .filter_map(|t| t.exit_id.as_deref())
        .collect();
    assert_eq!(exits, ["S1", "S2"]);
    let open = open_trades(&r);
    assert_eq!(
        (open[0].entry_id.as_str(), open[0].qty, open[0].profit),
        ("S2", 2.0, 12.0)
    );
    assert_eq!(equity(&r), [1000.0, 1003.0, 1009.0, 1017.0, 1019.0]);
}

#[test]
fn order_ignores_pyramiding() {
    let s = src(
        "if bar_index <= 2\n    strategy.order(\"B\", strategy.long, qty = 1)",
        "",
    );
    let r = run(&s, &five());
    assert_eq!(open_trades(&r).len(), 3);
}

// ---------------------------------------------------------------------------
// strategy.exit

/// Bar 1 opens at 100 (entry fill), paths:
/// 1: 100 -> 99 -> 102 -> 101, 2: 101 -> 100 -> 104 -> 103,
/// 3: 103 -> 103.5 -> 96 -> 97, 4: 97 -> 98 -> 95 -> 96.
fn exit_bars() -> Vec<Bar> {
    bars(&[
        (100.0, 101.0, 99.0, 100.0),
        (100.0, 102.0, 99.0, 101.0),
        (101.0, 104.0, 100.0, 103.0),
        (103.0, 103.5, 96.0, 97.0),
        (97.0, 98.0, 95.0, 96.0),
    ])
}

fn with_exit(exit: &str, args: &str) -> String {
    src(
        &format!("if bar_index == 0\n    strategy.entry(\"L\", strategy.long, qty = 1)\n{exit}"),
        args,
    )
}

#[test]
fn exit_take_profit_limit() {
    let r = run(
        &with_exit("strategy.exit(\"X\", \"L\", limit = 104, stop = 98)", ""),
        &exit_bars(),
    );
    // The limit is reached on bar 2's way up and fills at 104.
    assert_eq!(closed(&r), [(1, 100.0, 2, 104.0, 1.0, 4.0)]);
    assert_eq!(r.trades[0].exit_id.as_deref(), Some("X"));
}

#[test]
fn exit_stop_loss_in_ticks() {
    // profit/loss are ticks from the entry price (mintick 0.01): TP 110, SL 97.
    let r = run(
        &with_exit(
            "strategy.exit(\"X\", \"L\", profit = 1000, loss = 300, comment_loss = \"SL\")",
            "",
        ),
        &exit_bars(),
    );
    assert_eq!(closed(&r), [(1, 100.0, 3, 97.0, 1.0, -3.0)]);
    assert_eq!(r.trades[0].exit_comment.as_deref(), Some("SL"));
    // The trade saw 104 (run-up 4) and 96.0 only after the exit at 97 (drawdown 3).
    assert_eq!(r.trades[0].run_up, 4.0);
    assert_eq!(r.trades[0].drawdown, 3.0);
}

#[test]
fn exit_fills_on_the_entry_bar() {
    let r = run(
        &with_exit("strategy.exit(\"X\", \"L\", stop = 99.5)", ""),
        &exit_bars(),
    );
    // Entry at bar 1's open (100), then the path goes down to 99: stop at 99.5.
    assert_eq!(closed(&r), [(1, 100.0, 1, 99.5, 1.0, -0.5)]);
    assert_eq!(r.trades[0].bars_in_trade, 0);
}

#[test]
fn exit_stop_gap_fills_at_the_open() {
    let b = bars(&[
        (100.0, 101.0, 99.0, 100.0),
        (100.0, 101.0, 99.0, 100.0),
        (95.0, 96.0, 94.0, 95.0),
    ]);
    let r = run(&with_exit("strategy.exit(\"X\", \"L\", stop = 98)", ""), &b);
    assert_eq!(closed(&r), [(1, 100.0, 2, 95.0, 1.0, -5.0)]);
}

#[test]
fn exit_legs_follow_the_intrabar_path() {
    let base = [(100.0, 101.0, 99.0, 100.0), (100.0, 100.5, 99.5, 100.0)];
    let exit = with_exit("strategy.exit(\"X\", \"L\", limit = 102, stop = 98)", "");
    // Bar 2: high nearer to the open (3 vs 4): 100 -> 103 -> 96: take profit first.
    let mut b = base.to_vec();
    b.push((100.0, 103.0, 96.0, 98.0));
    assert_eq!(
        closed(&run(&exit, &bars(&b))),
        [(1, 100.0, 2, 102.0, 1.0, 2.0)]
    );
    // Low nearer (3 vs 4): 100 -> 97 -> 104: stop loss first.
    let mut b = base.to_vec();
    b.push((100.0, 104.0, 97.0, 98.0));
    assert_eq!(
        closed(&run(&exit, &bars(&b))),
        [(1, 100.0, 2, 98.0, 1.0, -2.0)]
    );
}

#[test]
fn exits_split_a_trade_by_qty_percent() {
    let s = src(
        "if bar_index == 0\n    strategy.entry(\"L\", strategy.long, qty = 4)\n\
         strategy.exit(\"TP1\", \"L\", qty_percent = 50, limit = 102, stop = 98)\n\
         strategy.exit(\"TP2\", \"L\", limit = 104, stop = 98)",
        "",
    );
    let r = run(&s, &exit_bars());
    // TP1 takes half (2) at 102 on bar 1; TP2 the remaining 2 at 104 on bar 2.
    assert_eq!(
        closed(&r),
        [
            (1, 100.0, 1, 102.0, 2.0, 4.0),
            (1, 100.0, 2, 104.0, 2.0, 8.0)
        ]
    );
    let exits: Vec<&str> = r
        .trades
        .iter()
        .filter_map(|t| t.exit_id.as_deref())
        .collect();
    assert_eq!(exits, ["TP1", "TP2"]);
}

#[test]
fn exit_without_from_entry_applies_to_every_trade() {
    // Profit target of 2 points from each trade's own entry price.
    let s = src(
        "if bar_index == 0\n    strategy.entry(\"L1\", strategy.long, qty = 1)\n\
         if bar_index == 1\n    strategy.entry(\"L2\", strategy.long, qty = 1)\n\
         strategy.exit(\"X\", profit = 200)",
        ", pyramiding = 2",
    );
    let r = run(&s, &five());
    // L1 @101 -> 103 on bar 1; L2 @102 -> 104 on bar 2.
    assert_eq!(
        closed(&r),
        [
            (1, 101.0, 1, 103.0, 1.0, 2.0),
            (2, 102.0, 2, 104.0, 1.0, 2.0)
        ]
    );
}

#[test]
fn trailing_stop_follows_the_best_price() {
    // Activation 3 points above the entry (103), trailing 1.5 points behind the best price.
    let r = run(
        &with_exit(
            "strategy.exit(\"T\", \"L\", trail_points = 300, trail_offset = 150, \
             comment_trailing = \"trail\")",
            "",
        ),
        &exit_bars(),
    );
    // Bar 2 activates at 103 and reaches 104 (stop 102.5, not hit on the way back to 103);
    // bar 3 reaches 103.5 (best stays 104) and falls through 102.5.
    assert_eq!(closed(&r), [(1, 100.0, 3, 102.5, 1.0, 2.5)]);
    assert_eq!(r.trades[0].exit_comment.as_deref(), Some("trail"));
}

#[test]
fn trailing_stop_with_trail_price() {
    let r = run(
        &with_exit(
            "strategy.exit(\"T\", \"L\", trail_price = 101.5, trail_offset = 100)",
            "",
        ),
        &exit_bars(),
    );
    // Bar 1: activates at 101.5, best 102, then falls to 101 = 102 - 1: fills at 101.
    assert_eq!(closed(&r), [(1, 100.0, 1, 101.0, 1.0, 1.0)]);
}

#[test]
fn short_exit_mirrors_long() {
    let s = src(
        "if bar_index == 0\n    strategy.entry(\"S\", strategy.short, qty = 1)\n\
         strategy.exit(\"X\", \"S\", profit = 300, loss = 500)",
        "",
    );
    let r = run(&s, &exit_bars());
    // Short @100: TP 97, SL 105. Bar 3 falls to 96: take profit at 97.
    assert_eq!(closed(&r), [(1, 100.0, 3, 97.0, 1.0, 3.0)]);
    assert_eq!(r.trades[0].direction, "short");
    assert_eq!(r.performance.short.net_profit, 3.0);
    // Short run-up: lowest price 97 at the exit -> 3; drawdown: highest 104 -> 4.
    assert_eq!(r.trades[0].run_up, 3.0);
    assert_eq!(r.trades[0].drawdown, 4.0);
}

// ---------------------------------------------------------------------------
// strategy.close / close_all / cancel / cancel_all

#[test]
fn close_by_percent_and_close_all() {
    let s = src(
        "if bar_index == 0\n    strategy.entry(\"L1\", strategy.long, qty = 2)\n\
         if bar_index == 1\n    strategy.entry(\"L2\", strategy.long, qty = 3)\n\
         if bar_index == 2\n    strategy.close(\"L2\", qty_percent = 50)\n\
         if bar_index == 3\n    strategy.close_all(comment = \"done\")",
        ", pyramiding = 2",
    );
    let r = run(&s, &five());
    assert_eq!(
        closed(&r),
        [
            (2, 102.0, 3, 104.0, 1.5, 3.0),
            (1, 101.0, 4, 99.0, 2.0, -4.0),
            (2, 102.0, 4, 99.0, 1.5, -4.5),
        ]
    );
    let exits: Vec<(&str, &str)> = r
        .trades
        .iter()
        .map(|t| {
            (
                t.exit_id.as_deref().unwrap(),
                t.exit_comment.as_deref().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        exits,
        [
            ("Close L2", ""),
            ("Close all", "done"),
            ("Close all", "done")
        ]
    );
    assert!(open_trades(&r).is_empty());
}

#[test]
fn close_by_qty_and_unknown_id() {
    let s = src(
        "if bar_index == 0\n    strategy.entry(\"L\", strategy.long, qty = 3)\n\
         if bar_index == 1\n    strategy.close(\"L\", qty = 1)\n    strategy.close(\"nope\")",
        "",
    );
    let r = run(&s, &five());
    assert_eq!(closed(&r), [(1, 101.0, 2, 102.0, 1.0, 1.0)]);
    assert_eq!(open_trades(&r)[0].qty, 2.0);
}

#[test]
fn limit_and_stop_entries() {
    // Buy limit 100.5: bar 1 goes 101 -> 100, fills at the limit.
    let r = run(
        &src(
            "if bar_index == 0\n    strategy.entry(\"L\", strategy.long, qty = 1, limit = 100.5)",
            "",
        ),
        &five(),
    );
    assert_eq!(fills(&r), [(1, "buy", 100.5, 1.0, "L")]);
    // Buy stop 105.5: bar 2 goes 102 -> 101 -> 106, fills at the stop.
    let r = run(
        &src(
            "if bar_index == 0\n    strategy.entry(\"L\", strategy.long, qty = 1, stop = 105.5)",
            "",
        ),
        &five(),
    );
    assert_eq!(fills(&r), [(2, "buy", 105.5, 1.0, "L")]);
    // Buy stop 101.5 placed on bar 1 (close 102): bar 2 opens above it, fills at the open.
    let r = run(
        &src(
            "if bar_index == 1\n    strategy.entry(\"L\", strategy.long, qty = 1, stop = 101.5)",
            "",
        ),
        &five(),
    );
    assert_eq!(fills(&r), [(2, "buy", 102.0, 1.0, "L")]);
    // Sell limit 103 placed on bar 1 (close 102): bar 2 goes 102 -> 101 -> 106.
    let r = run(
        &src(
            "if bar_index == 1\n    strategy.entry(\"S\", strategy.short, qty = 1, limit = 103)",
            "",
        ),
        &five(),
    );
    assert_eq!(fills(&r), [(2, "sell", 103.0, 1.0, "S")]);
}

#[test]
fn stop_limit_entry() {
    // Buy stop 103 / limit 102.5: bar 1 goes 101 -> 100 -> 103 (stop hit, 103 is above the
    // limit) -> 102: fills at 102.5 on the way down.
    let r = run(
        &src(
            "if bar_index == 0\n    strategy.entry(\"L\", strategy.long, qty = 1, stop = 103, limit = 102.5)",
            "",
        ),
        &five(),
    );
    assert_eq!(fills(&r), [(1, "buy", 102.5, 1.0, "L")]);
}

#[test]
fn pending_orders_can_be_cancelled() {
    let entry =
        "if bar_index == 0\n    strategy.entry(\"L\", strategy.long, qty = 1, limit = 98.5)\n";
    // Without cancelling, bar 3 (104 -> 105 -> 98) fills the limit.
    let r = run(&src(entry, ""), &five());
    assert_eq!(fills(&r), [(3, "buy", 98.5, 1.0, "L")]);
    for cancel in ["strategy.cancel(\"L\")", "strategy.cancel_all()"] {
        let s = src(&format!("{entry}if bar_index == 2\n    {cancel}"), "");
        assert!(run(&s, &five()).fills.is_empty(), "{cancel}");
    }
    // Cancelling an exit keeps the trade open: placed on bar 0, cancelled on bar 1 before
    // bar 2 would reach the limit.
    let s = with_exit(
        "if bar_index < 1\n    strategy.exit(\"X\", \"L\", limit = 104)\nelse\n    strategy.cancel(\"X\")",
        "",
    );
    let r = run(&s, &exit_bars());
    assert!(closed(&r).is_empty());
}

#[test]
fn oca_cancel_and_reduce() {
    let a = "strategy.entry(\"A\", strategy.long, qty = 1, stop = 102.5, oca_name = \"g\", oca_type = strategy.oca.cancel)";
    let b = "strategy.entry(\"B\", strategy.short, qty = 1, stop = 99.5, oca_name = \"g\", oca_type = strategy.oca.cancel)";
    let s = src(&format!("if bar_index == 0\n    {a}\n    {b}"), "");
    let r = run(&s, &five());
    // A fills at 102.5 on bar 1; B (which bar 3 would reach) was cancelled.
    assert_eq!(fills(&r), [(1, "buy", 102.5, 1.0, "A")]);
    // Without the OCA group B reverses the position on bar 3.
    let s = src(
        &format!(
            "if bar_index == 0\n    {}\n    {}",
            a.replace("strategy.oca.cancel", "strategy.oca.none"),
            b.replace("strategy.oca.cancel", "strategy.oca.none")
        ),
        "",
    );
    let r = run(&s, &five());
    assert_eq!(
        fills(&r),
        [(1, "buy", 102.5, 1.0, "A"), (3, "sell", 99.5, 2.0, "B")]
    );

    // Reduce: A (2 @ 100.5) fills on bar 1 and reduces B from 3 to 1, which fills on bar 3.
    let s = src(
        "if bar_index == 0\n    \
         strategy.order(\"A\", strategy.long, qty = 2, limit = 100.5, oca_name = \"r\", oca_type = strategy.oca.reduce)\n    \
         strategy.order(\"B\", strategy.long, qty = 3, limit = 99.5, oca_name = \"r\", oca_type = strategy.oca.reduce)",
        "",
    );
    let r = run(&s, &five());
    assert_eq!(
        fills(&r),
        [(1, "buy", 100.5, 2.0, "A"), (3, "buy", 99.5, 1.0, "B")]
    );
}

// ---------------------------------------------------------------------------
// Commission, slippage, sizing, risk, margin

fn round_trip(args: &str) -> StrategyReport {
    let s = src(
        "if bar_index == 0\n    strategy.entry(\"L\", strategy.long, qty = 2)\n\
         if bar_index == 2\n    strategy.close(\"L\")",
        args,
    );
    run(&s, &five())
}

#[test]
fn commission_models() {
    // Entry 2 @ 101 (value 202), exit 2 @ 104 (value 208), gross +6.
    let r = round_trip(", commission_type = strategy.commission.percent, commission_value = 0.1");
    assert_eq!(round(r.trades[0].profit), 5.59); // 6 - 0.202 - 0.208
    assert_eq!(round(r.trades[0].commission), 0.41);
    assert_eq!(round(r.performance.all.commission_paid), 0.41);
    let r = round_trip(
        ", commission_type = strategy.commission.cash_per_contract, commission_value = 0.5",
    );
    assert_eq!(r.trades[0].profit, 4.0);
    let r =
        round_trip(", commission_type = strategy.commission.cash_per_order, commission_value = 3");
    assert_eq!(r.trades[0].profit, 0.0);
    assert_eq!(r.performance.all.even_trades, 1);
    // Open trade: entry commission only, and equity still matches.
    let s = src(
        "if bar_index == 0\n    strategy.entry(\"L\", strategy.long, qty = 2)",
        ", commission_type = strategy.commission.cash_per_order, commission_value = 3",
    );
    let r = run(&s, &five());
    // (98 - 101) * 2 - 3.
    assert_eq!(open_trades(&r)[0].profit, -9.0);
    assert_eq!(r.final_equity, 991.0);
}

#[test]
fn slippage_on_market_orders() {
    // 2 ticks against the trader: buy 101.02, sell 103.98.
    let r = round_trip(", slippage = 2");
    assert_eq!(closed(&r), [(1, 101.02, 3, 103.98, 2.0, 5.92)]);
    // Limit fills get no slippage.
    let s = src(
        "if bar_index == 0\n    strategy.entry(\"L\", strategy.long, qty = 1, limit = 100.5)",
        ", slippage = 2",
    );
    assert_eq!(fills(&run(&s, &five()))[0].2, 100.5);
}

#[test]
fn default_quantity_types() {
    let body = "if bar_index == 0\n    strategy.entry(\"L\", strategy.long)";
    let qty = |args: &str| fills(&run(&src(body, args), &five()))[0].3;
    assert_eq!(qty(""), 1.0);
    assert_eq!(qty(", default_qty_value = 3"), 3.0);
    // Sized with bar 0's close (100).
    assert_eq!(
        qty(", default_qty_type = strategy.cash, default_qty_value = 550"),
        5.5
    );
    assert_eq!(
        qty(", default_qty_type = strategy.percent_of_equity, default_qty_value = 25"),
        2.5
    );

    // Stocks trade whole shares: 5.5 -> 5.
    let prog = compile(&src(
        body,
        ", default_qty_type = strategy.cash, default_qty_value = 550",
    ))
    .unwrap();
    let mut host = HostContext::default();
    host.syminfo.kind = "stock".into();
    let mut rt = Runtime::new(prog, host, Limits::default());
    rt.run_history(&five()).unwrap();
    assert_eq!(rt.strategy_report().unwrap().fills[0].qty, 5.0);
}

#[test]
fn host_can_override_strategy_props() {
    let s = src(
        "if bar_index == 0\n    strategy.entry(\"L\", strategy.long)",
        ", default_qty_value = 3",
    );
    let props = StrategyProps {
        initial_capital: 5000.0,
        default_qty_value: 7.0,
        ..compile(&s).unwrap().info().strategy.clone().unwrap()
    };
    let (r, _) = run_full(&s, &five(), Some(props));
    assert_eq!(r.fills[0].qty, 7.0);
    assert_eq!(r.initial_capital, 5000.0);
    // Not possible after the first bar.
    let mut rt = runtime(&s);
    rt.update(&five()[0], true).unwrap();
    assert!(!rt.set_strategy_props(StrategyProps::default()));
}

#[test]
fn risk_allow_entry_in_and_max_position_size() {
    // Only longs: the short entry just closes the long.
    let s = src(
        "strategy.risk.allow_entry_in(strategy.direction.long)\n\
         if bar_index == 0\n    strategy.entry(\"L\", strategy.long, qty = 1)\n\
         if bar_index == 2\n    strategy.entry(\"S\", strategy.short, qty = 1)",
        "",
    );
    let r = run(&s, &five());
    assert_eq!(closed(&r), [(1, 101.0, 3, 104.0, 1.0, 3.0)]);
    assert!(open_trades(&r).is_empty());
    // Position capped at 2.
    let s = src(
        "strategy.risk.max_position_size(2)\n\
         if bar_index == 0\n    strategy.entry(\"L\", strategy.long, qty = 5)",
        "",
    );
    assert_eq!(fills(&run(&s, &five()))[0].3, 2.0);
}

/// Up to 110, then down to 90 and flat around 95.
fn up_and_down() -> Vec<Bar> {
    bars(&[
        (100.0, 100.0, 100.0, 100.0),
        (100.0, 110.0, 100.0, 110.0),
        (110.0, 110.0, 90.0, 95.0),
        (95.0, 96.0, 94.0, 95.0),
        (95.0, 96.0, 94.0, 95.0),
    ])
}

/// Buys 5 whenever there is no position.
const ALWAYS_LONG: &str =
    "if strategy.position_size == 0\n    strategy.entry(\"L\", strategy.long, qty = 5)";

#[test]
fn risk_max_drawdown_stops_the_strategy() {
    // Highest equity 1000 + 5 * 10 = 1050 at 110. Minus 50 in money: 1000, reached at 100.
    let s = src(
        &format!("strategy.risk.max_drawdown(50, strategy.cash)\n{ALWAYS_LONG}"),
        "",
    );
    let r = run(&s, &up_and_down());
    assert_eq!(
        fills(&r),
        [
            (1, "buy", 100.0, 5.0, "L"),
            (2, "sell", 100.0, 5.0, "Max drawdown"),
        ]
    );
    // 5 % of 1050 is 52.5: 10.5 below 110. Nothing trades afterwards.
    let s = src(
        &format!("strategy.risk.max_drawdown(5, strategy.percent_of_equity)\n{ALWAYS_LONG}"),
        "",
    );
    let r = run(&s, &up_and_down());
    assert_eq!(closed(&r), [(1, 100.0, 2, 99.5, 5.0, -2.5)]);
    assert_eq!(r.fills.len(), 2);
    // 20 % (down to 840) is never reached.
    let s = src(
        &format!("strategy.risk.max_drawdown(20, strategy.percent_of_equity)\n{ALWAYS_LONG}"),
        "",
    );
    assert_eq!(run(&s, &up_and_down()).fills.len(), 1);
    // A short: equity 1050 at 90, 52.51 less after a rise of 10.502, on the next tick.
    let s = src(
        "strategy.risk.max_drawdown(52.51, strategy.cash)\n\
         if bar_index == 0\n    strategy.entry(\"S\", strategy.short, qty = 5)",
        "",
    );
    let r = run(
        &s,
        &bars(&[
            (100.0, 100.0, 100.0, 100.0),
            (100.0, 100.0, 90.0, 90.0),
            (90.0, 110.0, 90.0, 105.0),
        ]),
    );
    assert_eq!(closed(&r), [(1, 100.0, 2, 100.51, 5.0, -2.55)]);
}

#[test]
fn risk_intraday_rules_pause_until_the_next_day() {
    // Every bar is a day. Day 2 starts with an equity of 1050; 50 less at 100. The order
    // placed on day 2 is refused, the one placed on day 3 fills on day 4.
    let s = src(
        &format!("strategy.risk.max_intraday_loss(50, strategy.cash)\n{ALWAYS_LONG}"),
        "",
    );
    assert_eq!(
        fills(&run(&s, &up_and_down())),
        [
            (1, "buy", 100.0, 5.0, "L"),
            (2, "sell", 100.0, 5.0, "Max intraday loss"),
            (4, "buy", 95.0, 5.0, "L"),
        ]
    );
    // One filled order a day: the entry reaches the limit and is closed at once.
    let s = src(
        &format!("strategy.risk.max_intraday_filled_orders(1)\n{ALWAYS_LONG}"),
        "",
    );
    assert_eq!(
        fills(&run(&s, &up_and_down())),
        [
            (1, "buy", 100.0, 5.0, "L"),
            (1, "sell", 100.0, 5.0, "Max intraday filled orders"),
            (3, "buy", 95.0, 5.0, "L"),
            (3, "sell", 95.0, 5.0, "Max intraday filled orders"),
        ]
    );
}

#[test]
fn risk_max_cons_loss_days() {
    // Equity 1000, 990, 980: two losing days, so the third one starts by closing at 97.
    let s = src(
        &format!("strategy.risk.max_cons_loss_days(2)\n{ALWAYS_LONG}"),
        "",
    );
    let r = run(
        &s,
        &bars(&[
            (100.0, 100.0, 100.0, 100.0),
            (100.0, 100.0, 98.0, 98.0),
            (98.0, 98.0, 96.0, 96.0),
            (97.0, 99.0, 97.0, 99.0),
            (99.0, 99.0, 99.0, 99.0),
        ]),
    );
    assert_eq!(
        fills(&r),
        [
            (1, "buy", 100.0, 5.0, "L"),
            (3, "sell", 97.0, 5.0, "Max consecutive loss days"),
        ]
    );
}

#[test]
fn risk_rules_check_their_arguments() {
    for (call, needle) in [
        ("max_drawdown(0, strategy.cash)", "must be positive"),
        (
            "max_drawdown(101, strategy.percent_of_equity)",
            "at most 100",
        ),
        ("max_intraday_loss(5, strategy.fixed)", "invalid type"),
        ("max_cons_loss_days(0)", "at least 1"),
    ] {
        let mut rt = runtime(&src(&format!("strategy.risk.{call}"), ""));
        let e = rt.run_history(&five()).unwrap_err();
        assert!(e.message.contains(needle), "{call}: {}", e.message);
    }
}

#[test]
fn default_entry_qty_and_conversions() {
    let body = "plot(strategy.default_entry_qty(200))\nplot(strategy.convert_to_account(close))\n\
                plot(strategy.convert_to_symbol(1.5))\nplot(strategy.default_entry_qty(na))";
    let last = |args: &str| -> Vec<f64> {
        let (_, p) = run_full(&src(body, args), &five(), None);
        p.iter().map(|v| v[4]).collect()
    };
    let v = last(", default_qty_type = strategy.percent_of_equity, default_qty_value = 50");
    assert_eq!(v[..3], [2.5, 98.0, 1.5]); // 1000 * 50 % / 200
    assert!(v[3].is_nan());
    assert_eq!(
        last(", default_qty_type = strategy.cash, default_qty_value = 100")[0],
        0.5
    );
    assert_eq!(last(", default_qty_value = 3")[0], 3.0);
}

#[test]
fn capital_held_is_the_margin_of_the_open_trades() {
    let body = format!("{ALWAYS_LONG}\nplot(strategy.opentrades.capital_held)");
    // 5 units at 110 with 50 % margin.
    let (_, p) = run_full(&src(&body, ", margin_long = 50"), &up_and_down(), None);
    assert_eq!(p[0][..2], [0.0, 275.0]);
    let (_, p) = run_full(
        &src(&body, ", margin_long = 0, margin_short = 0"),
        &up_and_down(),
        None,
    );
    assert!(p[0].iter().all(|x| x.is_nan()));
}

#[test]
fn fill_limits_assumption() {
    let body = "if bar_index == 0\n    strategy.entry(\"L\", strategy.long, qty = 1, limit = 100)";
    // Bar 1 touches 100 exactly: filled without the assumption...
    assert_eq!(fills(&run(&src(body, ""), &five()))[0].0, 1);
    // ...but needs 99.99 with one tick: bar 3 (low 98) fills at the limit price.
    let r = run(&src(body, ", backtest_fill_limits_assumption = 1"), &five());
    assert_eq!(fills(&r), [(3, "buy", 100.0, 1.0, "L")]);
}

#[test]
fn margin_rejects_and_liquidates() {
    let flat = bars(&[
        (100.0, 100.0, 100.0, 100.0),
        (100.0, 100.0, 100.0, 100.0),
        (100.0, 100.0, 50.0, 60.0),
    ]);
    // margin_long 100 (no leverage): 11 x 100 > 1000 of equity, rejected.
    let s = src(
        "if bar_index == 0\n    strategy.entry(\"L\", strategy.long, qty = 11)",
        "",
    );
    assert!(run(&s, &flat).fills.is_empty());
    // margin_long 50 (leverage 2): 18 x 100 is allowed. Equity 1000 + 18 (p - 100) reaches
    // the maintenance margin (half of 18 p / 2) at about 59.26; the path jumps from 100 to
    // 50, where the account is liquidated.
    let s = src(
        "if bar_index == 0\n    strategy.entry(\"L\", strategy.long, qty = 18)",
        ", margin_long = 50",
    );
    let r = run(&s, &flat);
    assert_eq!(closed(&r), [(1, 100.0, 2, 50.0, 18.0, -900.0)]);
    assert_eq!(r.trades[0].exit_id.as_deref(), Some("Margin call"));
    assert_eq!(r.final_equity, 100.0);
}

// ---------------------------------------------------------------------------
// Built-in variables and trade accessors

fn na(x: f64) -> Option<f64> {
    (!x.is_nan()).then_some(round(x))
}

#[test]
fn strategy_variables_per_bar() {
    let s = src(
        "if bar_index == 0\n    strategy.entry(\"L\", strategy.long, qty = 2, comment = \"go\")\n\
         if bar_index == 2\n    strategy.close(\"L\")\n\
         plot(strategy.position_size)\n\
         plot(strategy.position_avg_price)\n\
         plot(strategy.openprofit)\n\
         plot(strategy.netprofit)\n\
         plot(strategy.equity)\n\
         plot(strategy.closedtrades)\n\
         plot(strategy.opentrades)\n\
         plot(strategy.wintrades)\n\
         plot(strategy.closedtrades.profit(0))\n\
         plot(strategy.opentrades.entry_price(0))\n\
         plot(strategy.closedtrades.exit_bar_index(0))\n\
         plot(strategy.grossprofit)\n\
         plot(strategy.max_drawdown)\n\
         plot(strategy.initial_capital)\n\
         plot(strategy.opentrades.size(0))\n\
         plot(strategy.closedtrades.max_runup(0))\n\
         plot(strategy.netprofit_percent)\n\
         plot(strategy.avg_trade)\n\
         plot(strategy.position_entry_name == \"L\" ? 1 : 0)\n\
         plot(strategy.closedtrades.entry_comment(0) == \"go\" ? 1 : 0)\n\
         plot(strategy.closedtrades.exit_id(0) == \"Close L\" ? 1 : 0)\n\
         plot(strategy.closedtrades.profit(5))",
        "",
    );
    let (_, p) = run_full(&s, &five(), None);
    let v = |i: usize| p[i].iter().map(|x| na(*x)).collect::<Vec<_>>();
    let n = None;
    let s = |x: f64| Some(x);
    assert_eq!(v(0), [s(0.0), s(2.0), s(2.0), s(0.0), s(0.0)]);
    assert_eq!(v(1), [n, s(101.0), s(101.0), n, n]);
    assert_eq!(v(2), [s(0.0), s(2.0), s(8.0), s(0.0), s(0.0)]);
    assert_eq!(v(3), [s(0.0), s(0.0), s(0.0), s(6.0), s(6.0)]);
    assert_eq!(
        v(4),
        [s(1000.0), s(1002.0), s(1008.0), s(1006.0), s(1006.0)]
    );
    assert_eq!(v(5), [s(0.0), s(0.0), s(0.0), s(1.0), s(1.0)]);
    assert_eq!(v(6), [s(0.0), s(1.0), s(1.0), s(0.0), s(0.0)]);
    assert_eq!(v(7), [s(0.0), s(0.0), s(0.0), s(1.0), s(1.0)]);
    assert_eq!(v(8), [n, n, n, s(6.0), s(6.0)]);
    assert_eq!(v(9), [n, s(101.0), s(101.0), n, n]);
    assert_eq!(v(10), [n, n, n, s(3.0), s(3.0)]);
    assert_eq!(v(11), [s(0.0), s(0.0), s(0.0), s(6.0), s(6.0)]);
    assert_eq!(v(12), [s(0.0), s(0.0), s(0.0), s(2.0), s(2.0)]);
    assert_eq!(v(13), [s(1000.0); 5]);
    assert_eq!(v(14), [n, s(2.0), s(2.0), n, n]);
    assert_eq!(v(15), [n, n, n, s(10.0), s(10.0)]);
    assert_eq!(v(16), [s(0.0), s(0.0), s(0.0), s(0.6), s(0.6)]);
    assert_eq!(v(17), [n, n, n, s(6.0), s(6.0)]);
    assert_eq!(v(18), [s(0.0), s(1.0), s(1.0), s(0.0), s(0.0)]);
    assert_eq!(v(19), [s(0.0), s(0.0), s(0.0), s(1.0), s(1.0)]);
    assert_eq!(v(20), [s(0.0), s(0.0), s(0.0), s(1.0), s(1.0)]);
    assert_eq!(v(21), [n; 5]);
}

#[test]
fn closed_trades_loop_in_a_script() {
    // Sum of closed trades' profit through the accessors equals strategy.netprofit.
    let s = src(
        "strategy.entry(\"L\", strategy.long, qty = 1)\n\
         if bar_index % 2 == 1\n    strategy.close(\"L\")\n\
         float total = 0.0\n\
         for i = 0 to strategy.closedtrades - 1\n    total += nz(strategy.closedtrades.profit(i))\n\
         plot(total - strategy.netprofit)",
        "",
    );
    let (r, p) = run_full(&s, &five(), None);
    assert!(r.performance.all.total_closed_trades >= 1);
    assert!(p[0].iter().all(|x| x.abs() < 1e-9));
}

// ---------------------------------------------------------------------------
// Compile-time checks

#[test]
fn strategy_functions_need_a_strategy_script() {
    let d = compile("//@version=6\nindicator(\"x\")\nstrategy.entry(\"L\", strategy.long)\n")
        .unwrap_err();
    assert!(d[0].message.contains("only be used in strategies"), "{d:?}");
    let d = compile("//@version=6\nindicator(\"x\")\nplot(strategy.equity)\n").unwrap_err();
    assert!(d[0].message.contains("only be used in strategies"), "{d:?}");
    let d = compile("//@version=6\nindicator(\"x\")\nplot(strategy.default_entry_qty(close))\n")
        .unwrap_err();
    assert!(d[0].message.contains("only be used in strategies"), "{d:?}");
    let d = compile("//@version=6\nstrategy(\"x\", pyramiding = -1)\n").unwrap_err();
    assert!(d[0].message.contains("pyramiding"), "{d:?}");
    // Indicators have no strategy settings or report.
    let p = compile("//@version=6\nindicator(\"x\")\nplot(close)\n").unwrap();
    assert!(p.info().strategy.is_none());
    let rt = Runtime::new(p, HostContext::default(), Limits::default());
    assert!(rt.strategy_report().is_none());
}

#[test]
fn realtime_updates_do_not_commit_strategy_state() {
    let s = src(
        "if close > open\n    strategy.entry(\"L\", strategy.long, qty = 1)\n\
         if close < open\n    strategy.close(\"L\")\nplot(strategy.equity)",
        "",
    );
    let b = five();
    let mut hist = runtime(&s);
    hist.run_history(&b).unwrap();
    let mut live = runtime(&s);
    for bar in &b {
        let partial = Bar {
            close: bar.open - 0.5,
            low: bar.low.min(bar.open - 0.5),
            ..*bar
        };
        live.update(&partial, false).unwrap();
        live.update(bar, false).unwrap();
        live.update(bar, true).unwrap();
    }
    assert_eq!(hist.strategy_report(), live.strategy_report());
}
