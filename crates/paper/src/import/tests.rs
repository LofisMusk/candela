use super::*;
use crate::{Account, AccountConfig};
use rust_decimal_macros::dec;

// All files here are written by hand; only the column names and the value
// formats follow real exports.
const FILE: &str = "\
Symbol,Side,Type,Quantity,Limit price,Stop price,Fill price,Status,Commission,Placing time,Closing time,Order ID,Level ID,Leverage,Margin
BINANCE:BTCUSDT,Sell,Limit,0.5,\"61,000.10\",,\"61,000.10\",Filled,12.2,2026-03-02 09:00:00,2026-03-02 12:30:00,1004,,,
CME_MINI:MNQ1!,Sell,Market,3,,,21010.25,Filled,1.5,2026-03-02 11:00:00,2026-03-02 11:00:00,1005,,20:1,\"6,303.08 USD\"
CME_MINI:MNQ1!,Buy,Limit,2,20000,,,Cancelled,,2026-03-02 10:00:00,2026-03-02 10:10:00,1003,,20:1,
CME_MINI:MNQ1!,Buy,Market,1,,,21000.5,Filled,0.5,2026-03-02 10:00:00,2026-03-02 10:00:00,1002,,20:1,\"2,100.05 USD\"
BINANCE:BTCUSDT,Buy,Stop,0.5,,\"60,000.00\",\"60,000.00\",Filled,12,2026-03-02 08:00:00,2026-03-02 08:30:00,1001,,10:1,\"3,000.00 USD\"
";

fn utc(text: &str) -> OrderHistory {
    parse_order_history(text, &Timezone::UTC).unwrap()
}

fn symbol(s: &str) -> Symbol {
    s.parse().unwrap()
}

fn mapped(orders: &[HistoryOrder]) -> Vec<ImportOrder> {
    orders
        .iter()
        .map(|o| ImportOrder {
            symbol: symbol(&o.symbol.replace("CME_MINI", "CME")),
            multiplier: if o.symbol.contains("MNQ") {
                dec!(2)
            } else {
                dec!(1)
            },
            order: o.clone(),
        })
        .collect()
}

fn account() -> Engine {
    Engine::new(AccountConfig::new("USD", dec!(100000)), 0).unwrap()
}

fn import(h: &OrderHistory) -> ImportPlan {
    plan(
        account(),
        &mapped(&h.orders),
        h.has_margins,
        &HashSet::new(),
    )
}

/// Header plus rows of `symbol,side,qty,price,time,id`.
fn short(rows: &[&str]) -> String {
    let mut s = String::from("Symbol,Side,Qty,Fill Price,Closing Time,Order ID\n");
    for r in rows {
        s.push_str(r);
        s.push('\n');
    }
    s
}

#[test]
fn reads_executed_orders_oldest_first() {
    let h = utc(FILE);
    assert!(h.issues.is_empty(), "{:?}", h.issues);
    assert_eq!(h.not_executed, 1);
    assert_eq!(h.currency.as_deref(), Some("USD"));
    assert_eq!(h.leverage, Some(dec!(20)));
    assert!(h.has_margins && h.has_commissions && h.assumptions.is_empty());
    assert_eq!(
        h.orders.iter().map(|o| o.line).collect::<Vec<_>>(),
        [6, 5, 3, 2]
    );
    let first = &h.orders[0];
    assert_eq!(
        first.kind,
        OrderKind::Stop {
            stop_price: dec!(60000)
        }
    );
    assert_eq!(first.key, "id|1001|BINANCE:BTCUSDT|buy|0.5");
    assert_eq!(first.margin, Some(dec!(3000)));
    assert_eq!(first.leverage, dec!(10));
    // 2026-03-02 08:00 and 08:30 UTC.
    assert_eq!(first.placed_at, 1_772_438_400_000);
    assert_eq!(first.filled_at, 1_772_440_200_000);
}

#[test]
fn the_ledger_after_an_import_is_exact() {
    let p = import(&utc(FILE));
    assert!(p.issues.is_empty(), "{:?}", p.issues);
    let pnl: Vec<_> = p.imported.iter().map(|i| i.fill.realized_pnl).collect();
    // MNQ: long 1 at 21000.5, then sell 3 at 21010.25: closes 1 (9.75 points
    // x 2) and leaves short 2 at 21010.25. BTC: 0.5 x 1000.10.
    assert_eq!(pnl, [dec!(0), dec!(0), dec!(19.50), dec!(500.05)]);
    let a = p.engine.account();
    assert_eq!(a.stats().commission, dec!(26.2));
    // 100000 + 19.50 + 500.05 - 26.2
    assert_eq!(a.balance(), dec!(100493.35));
    let open: Vec<_> = a.positions().collect();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].quantity, dec!(-2));
    assert_eq!(open[0].average_price, dec!(21010.25));
    // 2026-03-02 11:00 UTC: the flip opened this side.
    assert_eq!(open[0].opened_at, 1_772_449_200_000);
    assert_eq!(a.orders().count(), 0);
    assert!(p.imported.iter().all(|i| i.fill.imported));
}

#[test]
fn an_imported_account_survives_a_restart() {
    let mut p = import(&utc(FILE));
    let events = p.engine.take_events();
    // Through JSON, as the server stores them.
    let json = serde_json::to_string(&events).unwrap();
    let back: Vec<crate::EventRecord> = serde_json::from_str(&json).unwrap();
    assert_eq!(back, events);
    assert_eq!(&Account::from_events(&back).unwrap(), p.engine.account());
    assert_eq!(p.engine.account().last_time(), 1_772_454_600_000);
}

#[test]
fn old_logs_without_the_flag_still_load() {
    let fill = r#"{"id":1,"symbol":"BINANCE:BTCUSDT","side":"buy","quantity":"1","price":"2",
        "commission":"0","realized_pnl":"0","position_after":"1"}"#;
    let fill: Fill = serde_json::from_str(fill).unwrap();
    assert!(!fill.imported);
    assert!(!serde_json::to_string(&fill).unwrap().contains("imported"));
}

#[test]
fn columns_in_any_order_with_european_formats() {
    let text = "\u{feff}Closing Time;Fill Price;Qty;Symbol;Side;Status;Commission\r\n\
        02.03.2026 09:30:00;1.234,50;1.000;GPW:PKO;Buy;Filled;1,25\r\n\
        02.03.2026 10:30:00;1.235;0,5;GPW:PKO;Sell;Filled;\r\n";
    let h = parse_order_history(text, &"Europe/Warsaw".parse().unwrap()).unwrap();
    assert!(h.issues.is_empty(), "{:?}", h.issues);
    assert_eq!(h.orders[0].quantity, dec!(1000));
    assert_eq!(h.orders[0].price, dec!(1234.5));
    assert_eq!(h.orders[0].commission, dec!(1.25));
    // Warsaw is UTC+1 in early March.
    assert_eq!(h.orders[0].filled_at, 1_772_440_200_000);
    assert_eq!(h.orders[1].price, dec!(1235));
    assert_eq!(h.orders[1].quantity, dec!(0.5));
    assert!(!h.has_margins);
    assert_eq!(h.assumptions, []);
}

#[test]
fn a_bad_line_never_stops_the_others() {
    let h = utc(&short(&[
        "BINANCE:BTCUSDT,Buy,1,100,2026-03-02 09:00:00,1",
        "BINANCE:BTCUSDT,Buy,abc,100,2026-03-02 09:00:00,2",
        "BINANCE:BTCUSDT,Hold,1,100,2026-03-02 09:00:00,3",
        "BINANCE:BTCUSDT,Buy,1,100,soon,4",
        "BINANCE:BTCUSDT,Buy,1,-5,2026-03-02 09:00:00,5",
        ",Buy,1,100,2026-03-02 09:00:00,6",
        "BINANCE:BTCUSDT,Buy,1,100,2026-03-02 09:00:00,1",
        "BINANCE:BTCUSDT,Buy",
        "CBOT:ZN1!,Buy,1,112'16,2026-03-02 09:00:00,7",
        "BINANCE:BTCUSDT,Sell,1,101,2026-03-02 10:00:00,8",
    ]));
    assert_eq!(h.orders.iter().map(|o| o.line).collect::<Vec<_>>(), [2, 11]);
    let issues: Vec<_> = h
        .issues
        .iter()
        .map(|i| (i.line, i.reason.as_str()))
        .collect();
    assert_eq!(
        issues,
        [
            (3, "quantity \"abc\" is not usable"),
            (4, "unknown side \"hold\""),
            (5, "time \"soon\" cannot be read"),
            (6, "fill price \"-5\" is not usable"),
            (7, "no readable symbol"),
            (8, "order 1 is in the file twice"),
            (9, "the line is cut short"),
            (10, "fill price \"112'16\" is not usable"),
        ]
    );
    assert_eq!(h.issues[0].symbol, "BINANCE:BTCUSDT");
}

#[test]
fn files_that_are_not_an_order_history() {
    let read = |t: &str| parse_order_history(t, &Timezone::UTC).unwrap_err();
    assert_eq!(read(""), HistoryError::Empty);
    assert_eq!(read("\u{feff}\r\n \n"), HistoryError::Empty);
    assert_eq!(
        read("hello world"),
        HistoryError::MissingColumns(vec![
            "Symbol",
            "Side",
            "Quantity",
            "Fill price",
            "Closing time"
        ])
    );
    assert_eq!(
        read("Time,Balance before,Balance after,Realized PnL (value),Action\n"),
        HistoryError::OtherExport("a balance history")
    );
    assert_eq!(
        read("Time,Text\n"),
        HistoryError::OtherExport("an account journal")
    );
    assert_eq!(
        read("Symbol,Side,Status,Closing time,Qty\n").to_string(),
        "not an order history: no column for Fill price (column names must be in English)"
    );
    let rows = "x\n".repeat(MAX_ROWS + 1);
    assert_eq!(read(&(short(&[]) + &rows)), HistoryError::TooManyRows);
    assert_eq!(
        read(&"x".repeat(MAX_FILE_BYTES + 1)),
        HistoryError::TooLarge
    );
    // Only a header: a valid file without orders.
    assert_eq!(utc(&short(&[])).orders, []);
}

#[test]
fn keys_do_not_depend_on_time_zone_or_number_format() {
    let a = utc(&short(&[
        "NASDAQ:AAPL,Buy,10,200.50,2026-03-02 15:00:00,77",
    ]));
    let b = parse_order_history(
        "Order ID;Symbol;Side;Qty;Fill Price;Closing Time\n77;NASDAQ:AAPL;buy;10,0;200,5;2026-03-02 16:00:00\n",
        &"Europe/Warsaw".parse().unwrap(),
    )
    .unwrap();
    assert_eq!(a.orders[0].key, b.orders[0].key);

    // Without ids, equal orders of one second stay two orders, with keys that
    // are the same in the next export and in another zone.
    let text = "Symbol,Side,Qty,Fill Price,Closing Time\n\
        NASDAQ:AAPL,Buy,10,200.5,2026-03-02 15:00:00\n\
        NASDAQ:AAPL,Buy,10,200.5,2026-03-02 15:00:00\n";
    let keys = |z: &str| -> Vec<String> {
        let h = parse_order_history(text, &z.parse().unwrap()).unwrap();
        h.orders.into_iter().map(|o| o.key).collect()
    };
    let utc_keys = keys("UTC");
    assert_eq!(utc_keys.len(), 2);
    assert_ne!(utc_keys[0], utc_keys[1]);
    assert_eq!(utc_keys, keys("America/New_York"));
}

#[test]
fn known_orders_are_removed() {
    let mut h = utc(FILE);
    let known: HashSet<String> = h.orders[..2].iter().map(|o| o.key.clone()).collect();
    assert_eq!(remove_known(&mut h.orders, &known), 2);
    assert_eq!(h.orders.len(), 2);
    assert_eq!(remove_known(&mut h.orders, &known), 0);
}

#[test]
fn closes_of_positions_from_before_the_file_are_left_out() {
    let text = "Symbol,Side,Qty,Fill Price,Closing Time,Order ID,Leverage,Margin\n\
        NASDAQ:AAPL,Sell,5,200,2026-03-02 15:00:00,1,,\n\
        NASDAQ:AAPL,Buy,2,190,2026-03-02 16:00:00,2,1:1,380.00 USD\n\
        NASDAQ:AAPL,Sell,3,195,2026-03-02 17:00:00,3,,\n";
    let p = import(&utc(text));
    let issues: Vec<_> = p
        .issues
        .iter()
        .map(|i| (i.line, i.reason.as_str()))
        .collect();
    assert_eq!(
        issues,
        [
            (2, "closes a position opened before the file starts"),
            (
                4,
                "imported 2 of 3: the rest closes a position opened before the file starts"
            ),
        ]
    );
    // 2 x (195 - 190); nothing is left open.
    assert_eq!(p.engine.account().balance(), dec!(100010));
    assert_eq!(p.engine.account().positions().count(), 0);

    // Without a margin column nothing tells such orders apart.
    let p = import(&utc(&short(&[
        "NASDAQ:AAPL,Sell,5,200,2026-03-02 15:00:00,1",
    ])));
    assert!(p.issues.is_empty());
    assert_eq!(p.engine.account().positions().count(), 1);
}

#[test]
fn open_positions_without_live_prices_are_left_out() {
    let h = utc(&short(&[
        "XYZ:ABC,Buy,1,10,2026-03-02 09:00:00,1",
        "XYZ:ABC,Sell,1,12,2026-03-02 10:00:00,2",
        "XYZ:ABC,Buy,1,11,2026-03-02 11:00:00,3",
        "XYZ:ABC,Buy,1,11,2026-03-02 12:00:00,4",
        "NASDAQ:AAPL,Buy,1,200,2026-03-02 15:00:00,5",
        "XYZ:DONE,Buy,1,1,2026-03-02 15:00:00,6",
        "XYZ:DONE,Sell,1,2,2026-03-02 16:00:00,7",
    ]));
    let unpriced = HashSet::from([symbol("XYZ:ABC"), symbol("XYZ:DONE")]);
    let p = plan(account(), &mapped(&h.orders), h.has_margins, &unpriced);
    assert_eq!(p.issues.iter().map(|i| i.line).collect::<Vec<_>>(), [4, 5]);
    // Closed trades of the same symbols count: +2 and +1.
    assert_eq!(p.engine.account().balance(), dec!(100003));
    let open: Vec<_> = p.engine.account().positions().collect();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].symbol, symbol("NASDAQ:AAPL"));
}

#[test]
fn a_second_import_continues_the_same_ledger() {
    let first = utc(&short(&["CME_MINI:MNQ1!,Buy,1,100,2026-03-02 09:00:00,1"]));
    let mut p = import(&first);
    p.engine.take_events();
    let second = utc(&short(&["CME_MINI:MNQ1!,Sell,1,110,2026-03-03 09:00:00,2"]));
    let p = plan(p.engine, &mapped(&second.orders), false, &HashSet::new());
    assert_eq!(p.engine.account().balance(), dec!(100020));
    // The spec is known already: only the order and its fill.
    assert_eq!(p.engine.pending_events().len(), 2);
    assert_eq!(p.imported[0].fill.id, crate::FillId(2));
}

#[test]
fn extreme_values_are_refused_not_overflowed() {
    let h = utc(&short(&[
        "BINANCE:BTCUSDT,Buy,1000000000000,1000000000000,2026-03-02 09:00:00,1",
        "BINANCE:BTCUSDT,Buy,1000000000001,1,2026-03-02 09:00:00,2",
        "BINANCE:BTCUSDT,Buy,0.0000000000000000000000000001,0.0000000000000000000000000001,2026-03-02 09:00:00,3",
        "BINANCE:BTCUSDT,Buy,99999999999999999999999999999999999,1,2026-03-02 09:00:00,4",
        "BINANCE:BTCUSDT,Buy,1,1,2026-03-02 09:00:00,5",
    ]));
    assert_eq!(h.issues.iter().map(|i| i.line).collect::<Vec<_>>(), [3, 5]);
    let p = import(&h);
    assert_eq!(p.issues.iter().map(|i| i.line).collect::<Vec<_>>(), [2, 4]);
    assert_eq!(p.engine.account().stats().fills, 1);
}

#[test]
fn orders_of_the_same_second_keep_their_sequence() {
    // Newest first, as exported: close, then open again.
    let h = utc(&short(&[
        "NASDAQ:AAPL,Buy,1,210,2026-03-02 15:00:00,12",
        "NASDAQ:AAPL,Sell,1,211,2026-03-02 15:00:00,11",
        "NASDAQ:AAPL,Buy,1,200,2026-03-02 14:00:00,9",
    ]));
    let p = import(&h);
    assert_eq!(p.engine.account().stats().realized_pnl, dec!(11));
    let open = p.engine.account().positions().next().unwrap();
    assert_eq!(open.average_price, dec!(210));
}

#[test]
fn point_values_come_from_the_margins_when_they_disagree() {
    let value = |symbol: &str, price: &str, margin: &str, expected, contract| {
        let h = utc(&format!(
            "Symbol,Side,Qty,Fill Price,Closing Time,Order ID,Leverage,Margin\n\
             {symbol},Buy,2,{price},2026-03-02 15:00:00,1,20:1,{margin} USD\n"
        ));
        assert_eq!(h.issues, []);
        let p = point_value(&h.orders, expected, contract);
        (p.value, p.source)
    };
    let known = |v| (v, PointSource::Known);
    let file = |v| (v, PointSource::File);
    // 2 x 21000 x 2 / 20 = 4200, and the same a few points away.
    assert_eq!(
        value("CME_MINI:MNQ1!", "21000", "4200.00", dec!(2), true),
        known(dec!(2))
    );
    assert_eq!(
        value("CME_MINI:MNQ1!", "21100", "4200.00", dec!(2), true),
        known(dec!(2))
    );
    // A contract we do not know: 25 per point.
    assert_eq!(
        value("EUREX:XYZ1!", "20000", "50012.50", dec!(1), true),
        file(dec!(25))
    );
    // Stocks and coins stay at 1, also when a tiny margin rounds badly.
    assert_eq!(
        value("NASDAQ:AAPL", "200", "20.00", dec!(1), false),
        known(dec!(1))
    );
    assert_eq!(
        value("BINANCE:XYZUSDT", "1.234", "0.12", dec!(1), false),
        known(dec!(1))
    );
    // Quoted in yen: 2 x 150 / 20 = 15 yen of margin are 0.10 dollars.
    assert_eq!(
        value("FX:USDJPY", "150", "0.10", dec!(1), false),
        file(dec!(0.00666667))
    );
    // No margin in the file.
    let h = utc(&short(&["CME_MINI:MNQ1!,Buy,1,100,2026-03-02 09:00:00,1"]));
    assert_eq!(
        point_value(&h.orders, dec!(2), true),
        PointValue {
            value: dec!(2),
            source: PointSource::Known
        }
    );
}
