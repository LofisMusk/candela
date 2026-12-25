//! Trading overlay tests without a GPU: line placement, drag snapping, events, hit areas,
//! routing against drawings and panning, markers and the scene.

use super::*;
use crate::chart::tests::chart;
use crate::drawings::{Drawing, DrawingKind, DrawingPoint, ToolKind};
use crate::input::{Cursor, PointerButton, PointerEvent, PointerKind};
use crate::keymap::{Key, Modifiers};
use crate::scene::{LAYER_INDICATORS, LAYER_LAST_PRICE, LAYER_TRADING, tests::all_inside};

fn ev(kind: PointerKind, x: f64, y: f64, t: f64) -> PointerEvent {
    PointerEvent {
        id: if kind == PointerKind::Touch { 7 } else { 1 },
        kind,
        button: PointerButton::Primary,
        x,
        y,
        time_ms: t,
        mods: Modifiers::default(),
    }
}

fn mouse(x: f64, y: f64) -> PointerEvent {
    ev(PointerKind::Mouse, x, y, 0.0)
}

fn touch(x: f64, y: f64, t: f64) -> PointerEvent {
    ev(PointerKind::Touch, x, y, t)
}

fn drag(c: &mut Chart, from: PointerEvent, to: PointerEvent) {
    c.pointer_down(from);
    let mid = PointerEvent {
        x: (from.x + to.x) / 2.0,
        y: (from.y + to.y) / 2.0,
        ..to
    };
    c.pointer_move(mid);
    c.pointer_move(to);
    c.pointer_up(to);
}

fn line(id: &str, kind: TradingLineKind, side: TradeSide, price: f64) -> TradingLine {
    TradingLine {
        id: id.into(),
        kind,
        side,
        price,
        qty: 0.5,
        label: None,
        pnl: None,
        draggable: true,
        cancellable: true,
        preview: false,
        pnl_from: None,
    }
}

/// A chart with a tick size of 0.25 and a buy limit order at the price under y = 300.
fn with_order() -> (Chart, f64) {
    let mut c = chart(300);
    c.set_tick_size(Some(0.25));
    let price = snap_to_tick(c.y_to_price(300.0), 0.25);
    c.set_trading_lines(vec![line(
        "o1",
        TradingLineKind::Order,
        TradeSide::Buy,
        price,
    )]);
    (c, price)
}

fn geom(c: &Chart, id: &str) -> TradingLineGeom {
    c.trading_line_layout()
        .into_iter()
        .find(|g| g.id == id && g.index.is_some())
        .unwrap()
}

fn texts(g: &TradingLineGeom) -> Vec<&str> {
    g.segments.iter().map(|s| s.text.as_str()).collect()
}

#[test]
fn snapping_to_ticks() {
    assert_eq!(snap_to_tick(100.13, 0.25), 100.25);
    assert_eq!(snap_to_tick(100.12, 0.25), 100.0);
    assert_eq!(snap_to_tick(99.996, 0.01), 100.0);
    assert_eq!(snap_to_tick(0.1 + 0.2, 0.1), 0.3);
    assert_eq!(snap_to_tick(1.234_567, 0.000_01), 1.234_57);
    assert_eq!(snap_to_tick(65_012.0, 5.0), 65_010.0);
    assert_eq!(snap_to_tick(1.5, 0.0), 1.5, "no tick: unchanged");
    assert!(snap_to_tick(f64::NAN, 0.25).is_nan());
    assert_eq!(geom::format_qty(0.5), "0.5");
    assert_eq!(geom::format_qty(1200.0), "1200");
    assert_eq!(geom::format_qty(0.000_12), "0.00012");
}

#[test]
fn tick_size_falls_back_to_context_then_precision() {
    let mut c = chart(10);
    c.set_price_precision(Some(3));
    assert_eq!(c.tick_size(), 0.001);
    let info = crate::SymInfo {
        mintick: 0.5,
        ..Default::default()
    };
    c.set_script_context(info, "60");
    assert_eq!(c.tick_size(), 0.5);
    c.set_tick_size(Some(0.25));
    assert_eq!(c.tick_size(), 0.25);
    c.set_tick_size(Some(-1.0));
    assert_eq!(c.tick_size(), 0.5, "invalid ticks are ignored");
}

#[test]
fn lines_are_placed_at_their_price_with_a_label_block() {
    let (mut c, price) = with_order();
    let mut pos = line(
        "p1",
        TradingLineKind::Position,
        TradeSide::Sell,
        price + 2.0,
    );
    pos.pnl = Some(-12.5);
    pos.cancellable = false;
    let mut far = line("far", TradingLineKind::Order, TradeSide::Buy, 1e6);
    far.label = Some("BUY LMT".into());
    let mut tp = line(
        "tp",
        TradingLineKind::TakeProfit,
        TradeSide::Sell,
        price - 1.0,
    );
    tp.label = Some("TP".into());
    c.set_trading_lines(vec![
        line("o1", TradingLineKind::Order, TradeSide::Buy, price),
        pos,
        far,
        tp,
    ]);
    let layout = c.trading_line_layout();
    assert_eq!(
        layout.len(),
        3,
        "a line above the visible range is not drawn"
    );

    let o = geom(&c, "o1");
    assert!((o.y - c.price_to_y(price)).abs() < 1e-9);
    assert!(o.dashed, "pending orders are dashed");
    assert_eq!(o.label.x, LABEL_INSET_FOR_TESTS);
    assert!(
        (o.label.y + o.label.h / 2.0 - o.y).abs() < 1e-9,
        "centred on the line"
    );
    assert_eq!(texts(&o), ["BUY", "0.5"]);
    assert_eq!(o.color, c.theme().accent);
    assert_eq!(o.axis_label, c.format_axis_price(price));
    let cancel = o.cancel.unwrap();
    assert!(
        (cancel.right() - o.label.right()).abs() < 1e-9,
        "× at the right end"
    );

    let p = geom(&c, "p1");
    assert!(!p.dashed, "positions are solid");
    assert_eq!(texts(&p), ["SHORT", "0.5", "-12.50"]);
    assert_eq!(p.segments[2].text_color, c.theme().down, "loss colour");
    assert_eq!(p.color, c.theme().down, "sell colour");
    assert!(p.cancel.is_none());

    assert_eq!(
        geom(&c, "tp").color,
        c.theme().up,
        "take profit in the profit colour"
    );
    // The axis grows for the line labels and the scene draws them.
    let scene = c.scene();
    assert!(all_inside(&scene));
    let trading = &scene.layers[LAYER_TRADING];
    assert!(
        !trading.rects.is_empty() && !trading.tris.is_empty(),
        "lines and ×"
    );
    assert!(trading.texts.iter().any(|t| t.text == "SHORT"));
    assert!(
        scene.layers[LAYER_LAST_PRICE]
            .texts
            .iter()
            .any(|t| t.text == o.axis_label),
        "price label on the axis"
    );
}

const LABEL_INSET_FOR_TESTS: f64 = geom::LABEL_INSET;

#[test]
fn dragging_snaps_to_the_tick_and_reports_one_move() {
    let (mut c, price) = with_order();
    let y = c.price_to_y(price);
    c.pointer_down(mouse(400.0, y));
    c.pointer_move(mouse(400.0, y - 37.0));
    let g = geom(&c, "o1");
    let expected = snap_to_tick(c.y_to_price(y - 37.0), 0.25);
    assert_eq!(g.price, expected, "preview at the snapped price");
    assert_eq!(
        *texts(&g).last().unwrap(),
        c.format_price(expected),
        "price shown"
    );
    assert_eq!(g.axis_label, c.format_axis_price(expected));
    assert_eq!(c.cursor_at(400.0, y - 37.0), Cursor::NsResize);
    assert!(
        c.take_trading_line_events().is_empty(),
        "nothing before release"
    );
    c.pointer_up(mouse(400.0, y - 37.0));
    let events = c.take_trading_line_events();
    assert_eq!(
        events,
        [TradingLineEvent::Move {
            id: "o1".into(),
            price: expected
        }]
    );
    assert_eq!((expected / 0.25).fract(), 0.0);
    assert!(c.take_trading_line_events().is_empty(), "take semantics");
    assert_eq!(
        c.trading_lines()[0].price,
        expected,
        "kept until the next set"
    );
    // The host does not confirm: the next set snaps it back.
    c.set_trading_lines(vec![line(
        "o1",
        TradingLineKind::Order,
        TradeSide::Buy,
        price,
    )]);
    assert_eq!(geom(&c, "o1").price, price);
}

#[test]
fn small_moves_and_unchanged_prices_report_nothing() {
    let (mut c, price) = with_order();
    let y = c.price_to_y(price);
    drag(&mut c, mouse(400.0, y), mouse(400.0, y + 2.0));
    assert!(c.take_trading_line_events().is_empty(), "within the slop");
    drag(&mut c, mouse(400.0, y), mouse(400.0, y + 10.0));
    drag(&mut c, mouse(400.0, y + 10.0), mouse(400.0, y));
    assert_eq!(
        c.take_trading_line_events().len(),
        2,
        "merged per gesture, not per poll"
    );
}

#[test]
fn escape_and_cancelled_contacts_snap_back() {
    let (mut c, price) = with_order();
    let y = c.price_to_y(price);
    c.pointer_down(mouse(400.0, y));
    c.pointer_move(mouse(400.0, y + 40.0));
    assert!(c.key(Key::Escape, Modifiers::default()));
    assert_eq!(geom(&c, "o1").price, price);
    c.pointer_move(mouse(400.0, y + 60.0));
    c.pointer_up(mouse(400.0, y + 60.0));
    assert!(c.take_trading_line_events().is_empty());

    c.pointer_down(mouse(400.0, y));
    c.pointer_move(mouse(400.0, y + 40.0));
    c.pointer_cancel(1);
    assert_eq!(geom(&c, "o1").price, price);
    assert!(c.take_trading_line_events().is_empty());
}

#[test]
fn host_updates_during_a_drag_keep_it_going() {
    let (mut c, price) = with_order();
    let y = c.price_to_y(price);
    c.pointer_down(mouse(400.0, y));
    c.pointer_move(mouse(400.0, y + 40.0));
    // A P&L tick re-sets the lines while the user drags.
    c.set_trading_lines(vec![line(
        "o1",
        TradingLineKind::Order,
        TradeSide::Buy,
        price,
    )]);
    c.pointer_move(mouse(400.0, y + 50.0));
    c.pointer_up(mouse(400.0, y + 50.0));
    assert_eq!(c.take_trading_line_events().len(), 1);

    // The line disappears mid-drag (filled): nothing is reported.
    c.pointer_down(mouse(400.0, c.price_to_y(price)));
    c.pointer_move(mouse(400.0, y + 40.0));
    c.set_trading_lines(Vec::new());
    c.pointer_up(mouse(400.0, y + 40.0));
    assert!(c.take_trading_line_events().is_empty());
}

#[test]
fn cancel_button_reports_on_release_over_it() {
    let (mut c, _) = with_order();
    let x = geom(&c, "o1").cancel.unwrap();
    let (cx, cy) = (x.x + x.w / 2.0, x.y + x.h / 2.0);
    assert_eq!(c.cursor_at(cx, cy), Cursor::Pointer);
    c.pointer_down(mouse(cx, cy));
    c.pointer_up(mouse(cx, cy));
    assert_eq!(
        c.take_trading_line_events(),
        [TradingLineEvent::Cancel { id: "o1".into() }]
    );
    // Pressed, then released elsewhere: nothing.
    c.pointer_down(mouse(cx, cy));
    c.pointer_move(mouse(cx + 200.0, cy + 80.0));
    c.pointer_up(mouse(cx + 200.0, cy + 80.0));
    assert!(c.take_trading_line_events().is_empty());
    assert_eq!(c.trading_line_at(cx, cy), Some("o1"));
}

#[test]
fn cancel_hit_area_is_44_px_on_touch() {
    let (mut c, _) = with_order();
    let r = geom(&c, "o1").cancel.unwrap();
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let extent = |touch: bool, vertical: bool| {
        let hits: Vec<f64> = (-400..=400)
            .map(|k| f64::from(k) * 0.1)
            .filter(|d| {
                let (x, y) = if vertical { (cx, cy + d) } else { (cx + d, cy) };
                c.hit_trading(x, y, touch) == Some((0, TradingHit::Cancel))
            })
            .collect();
        hits.last().unwrap() - hits.first().unwrap()
    };
    assert!(extent(true, true) >= CANCEL_HIT_TOUCH - 0.11);
    assert!(extent(true, false) >= CANCEL_HIT_TOUCH - 0.11);
    assert!(extent(false, true) < 21.0, "mouse: just the button");
    // A tap 20 px below the button's centre cancels.
    c.pointer_down(touch(cx, cy + 20.0, 0.0));
    c.pointer_up(touch(cx, cy + 20.0, 50.0));
    assert_eq!(
        c.take_trading_line_events(),
        [TradingLineEvent::Cancel { id: "o1".into() }]
    );
}

#[test]
fn dragging_out_of_a_position_creates_brackets() {
    let mut c = chart(300);
    c.set_tick_size(Some(0.25));
    let price = snap_to_tick(c.y_to_price(300.0), 0.25);
    let mut pos = line("long", TradingLineKind::Position, TradeSide::Buy, price);
    pos.cancellable = false;
    c.set_trading_lines(vec![pos.clone()]);
    let label = geom(&c, "long").label;
    let (lx, ly) = (label.x + 5.0, label.y + label.h / 2.0);
    assert_eq!(c.cursor_at(lx, ly), Cursor::NsResize);

    c.pointer_down(mouse(lx, ly));
    c.pointer_move(mouse(lx, ly - 60.0));
    let preview = c
        .trading_line_layout()
        .into_iter()
        .find(|g| g.index.is_none())
        .expect("preview");
    assert_eq!(preview.segments[0].text, "TP");
    assert_eq!(preview.color, c.theme().up);
    assert_eq!(geom(&c, "long").price, price, "the position stays put");
    c.pointer_up(mouse(lx, ly - 60.0));
    assert_eq!(
        c.take_trading_line_events(),
        [TradingLineEvent::CreateBracket {
            id: "long".into(),
            kind: BracketKind::TakeProfit,
            price: snap_to_tick(c.y_to_price(ly - 60.0), 0.25),
        }]
    );
    assert!(c.trading_line_layout().iter().all(|g| g.index.is_some()));

    drag(&mut c, mouse(lx, ly), mouse(lx, ly + 60.0));
    assert!(matches!(
        c.take_trading_line_events()[..],
        [TradingLineEvent::CreateBracket {
            kind: BracketKind::StopLoss,
            ..
        }]
    ));

    // Short: up is the stop loss. Dragging from the line works too.
    pos.side = TradeSide::Sell;
    c.set_trading_lines(vec![pos.clone()]);
    drag(&mut c, mouse(400.0, ly), mouse(400.0, ly - 60.0));
    assert!(matches!(
        c.take_trading_line_events()[..],
        [TradingLineEvent::CreateBracket {
            kind: BracketKind::StopLoss,
            ..
        }]
    ));

    // A position that is not draggable swallows the press (no pan, no bracket).
    pos.draggable = false;
    c.set_trading_lines(vec![pos]);
    let offset = c.time_scale().right_offset();
    drag(&mut c, mouse(lx, ly), mouse(lx + 80.0, ly - 60.0));
    assert!(c.take_trading_line_events().is_empty());
    assert_eq!(c.time_scale().right_offset(), offset, "no pan");
    assert_eq!(c.cursor_at(lx, ly), Cursor::Default);
}

#[test]
fn lines_win_over_panning_and_drawings_but_not_over_tools() {
    let (mut c, price) = with_order();
    let y = c.price_to_y(price);
    let t = c.bars()[200].time;
    let id = c
        .add_drawing(Drawing::new(
            "h",
            DrawingKind::HorizontalLine,
            vec![DrawingPoint { time: t, price }],
        ))
        .unwrap();

    // Line and drawing overlap: the trading line wins.
    drag(&mut c, mouse(400.0, y), mouse(400.0, y + 30.0));
    assert_eq!(c.take_trading_line_events().len(), 1);
    assert_eq!(
        c.drawing(&id).unwrap().points[0].price,
        price,
        "drawing untouched"
    );
    assert!(c.take_drawing_changes().is_empty());

    // Away from the line the chart pans.
    let offset = c.time_scale().right_offset();
    drag(&mut c, mouse(400.0, 500.0), mouse(300.0, 500.0));
    assert_ne!(c.time_scale().right_offset(), offset);
    assert!(c.take_trading_line_events().is_empty());

    // An active tool wins over the line.
    let y = geom(&c, "o1").y;
    c.set_drawing_tool(Some(ToolKind::Draw(DrawingKind::HorizontalLine)));
    assert_eq!(c.cursor_at(400.0, y), Cursor::Crosshair);
    c.pointer_down(mouse(400.0, y));
    c.pointer_up(mouse(400.0, y));
    assert!(c.take_trading_line_events().is_empty());
    assert_eq!(c.take_drawing_changes().created.len(), 1);

    // Shift measures, even over a line (drawings out of the way: Shift drags those).
    c.set_drawings(Vec::new());
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let e = PointerEvent {
        mods: shift,
        ..mouse(400.0, y)
    };
    c.pointer_down(e);
    c.pointer_move(PointerEvent { y: y + 40.0, ..e });
    c.pointer_up(PointerEvent { y: y + 40.0, ..e });
    assert!(c.measurement().is_some());
    assert!(c.take_trading_line_events().is_empty());
}

#[test]
fn touch_on_a_bare_line_pans_unless_held() {
    let (mut c, price) = with_order();
    let y = c.price_to_y(price);
    let offset = c.time_scale().right_offset();
    c.pointer_down(touch(400.0, y, 0.0));
    c.pointer_move(touch(360.0, y, 50.0));
    c.pointer_up(touch(360.0, y, 60.0));
    assert_ne!(c.time_scale().right_offset(), offset, "a swipe pans");
    assert!(c.take_trading_line_events().is_empty());

    c.pointer_down(touch(400.0, y, 1000.0));
    c.tick(1600.0); // long press
    c.pointer_move(touch(400.0, y - 30.0, 1700.0));
    c.pointer_up(touch(400.0, y - 30.0, 1750.0));
    assert!(matches!(
        c.take_trading_line_events()[..],
        [TradingLineEvent::Move { .. }]
    ));

    // The label drags directly.
    let label = geom(&c, "o1").label;
    let ly = label.y + label.h / 2.0;
    drag(
        &mut c,
        touch(label.x + 4.0, ly, 3000.0),
        touch(label.x + 4.0, ly + 40.0, 3100.0),
    );
    assert!(matches!(
        c.take_trading_line_events()[..],
        [TradingLineEvent::Move { .. }]
    ));
}

fn marker(i: usize, c: &Chart, side: TradeSide, kind: MarkerKind, label: &str) -> TradeMarker {
    TradeMarker {
        time: c.bars()[i].time,
        price: c.bars()[i].close,
        side,
        kind,
        label: label.into(),
        qty: 1.0,
    }
}

#[test]
fn markers_sit_below_buys_and_above_sells_and_stack() {
    let mut c = chart(300);
    c.set_trade_markers(vec![
        marker(290, &c, TradeSide::Sell, MarkerKind::Exit, "Exit"),
        marker(280, &c, TradeSide::Buy, MarkerKind::Entry, "Long"),
        marker(280, &c, TradeSide::Buy, MarkerKind::Entry, "Add"),
        marker(5, &c, TradeSide::Buy, MarkerKind::Entry, "Old"),
    ]);
    assert_eq!(c.trade_markers()[3].label, "Exit", "sorted by time");
    let m = c.trade_marker_layout();
    assert_eq!(m.len(), 3, "markers off screen are skipped");
    let (b280, b290) = (&c.bars()[280], &c.bars()[290]);
    assert!(m[0].up && (m[0].tip_y - (c.price_to_y(b280.low) + geom::MARKER_GAP)).abs() < 1e-9);
    assert!((m[0].x - c.time_to_x(b280.time).unwrap()).abs() < 1e-9);
    assert!(m[1].tip_y > m[0].tip_y, "stacked below the first");
    assert!(!m[2].up && (m[2].tip_y - (c.price_to_y(b290.high) - geom::MARKER_GAP)).abs() < 1e-9);
    assert!(m[2].text_y < m[2].tip_y, "sell text above the arrow");
    assert_eq!(m[0].text, Some(("Long".into(), "+1".into())));
    assert_eq!(m[2].text, Some(("Exit".into(), "-1".into())));
    assert_eq!(m[0].color, c.theme().accent);

    let scene = c.scene();
    assert!(all_inside(&scene));
    assert!(
        scene.layers[LAYER_INDICATORS]
            .texts
            .iter()
            .any(|t| t.text == "Long")
    );

    c.set_drawings_hidden(true);
    assert!(c.trade_marker_layout().is_empty(), "hide all hides markers");
    c.set_drawings_hidden(false);
    c.clear_trade_markers();
    assert!(c.trade_marker_layout().is_empty());
}

#[test]
fn marker_labels_collapse_when_bars_are_narrow_or_crowded() {
    let mut c = chart(300);
    c.set_trade_markers(vec![
        marker(290, &c, TradeSide::Buy, MarkerKind::Entry, "Long breakout"),
        marker(291, &c, TradeSide::Buy, MarkerKind::Entry, "Long breakout"),
        marker(296, &c, TradeSide::Sell, MarkerKind::Exit, "TP"),
    ]);
    let m = c.trade_marker_layout();
    assert!(m[0].text.is_some());
    assert!(m[1].text.is_none(), "would overlap its neighbour");
    assert!(m[2].text.is_some(), "other side, own lane");

    // Zoom out below the minimum spacing: arrows only.
    c.zoom(c.layout().pane.w, 0.4);
    assert!(c.time_scale().bar_spacing() < MARKER_TEXT_MIN_SPACING);
    let m = c.trade_marker_layout();
    assert!(!m.is_empty() && m.iter().all(|g| g.text.is_none()));
    assert!(
        m.iter().all(|g| g.size >= 6.0),
        "arrows keep a minimum size"
    );
}

#[test]
fn markers_pair_first_in_first_out() {
    let mk = |side, kind, qty| TradeMarker {
        time: 0,
        price: 1.0,
        side,
        kind,
        label: String::new(),
        qty,
    };
    use MarkerKind::{Entry, Exit};
    use TradeSide::{Buy, Sell};
    // Two entries closed by one exit.
    let p = pair_markers(&[
        mk(Buy, Entry, 1.0),
        mk(Buy, Entry, 1.0),
        mk(Sell, Exit, 2.0),
    ]);
    assert_eq!(p, [(0, 2), (1, 2)]);
    // Partial exits.
    let p = pair_markers(&[
        mk(Buy, Entry, 2.0),
        mk(Sell, Exit, 1.0),
        mk(Sell, Exit, 1.0),
    ]);
    assert_eq!(p, [(0, 1), (0, 2)]);
    // A reversal fill closes the long and opens a short.
    let p = pair_markers(&[
        mk(Buy, Entry, 1.0),
        mk(Sell, Entry, 2.0),
        mk(Buy, Exit, 1.0),
    ]);
    assert_eq!(p, [(0, 1), (1, 2)]);
    // An exit with nothing open is ignored; no quantity closes one lot.
    let p = pair_markers(&[
        mk(Sell, Exit, 1.0),
        mk(Buy, Entry, 0.0),
        mk(Sell, Exit, 0.0),
    ]);
    assert_eq!(p, [(1, 2)]);
}

#[test]
fn connecting_lines_follow_the_toggle_and_profit() {
    let mut c = chart(300);
    let mut entry = marker(280, &c, TradeSide::Buy, MarkerKind::Entry, "L");
    let mut exit = marker(290, &c, TradeSide::Sell, MarkerKind::Exit, "X");
    entry.price = 100.0;
    exit.price = 105.0;
    c.set_trade_markers(vec![entry.clone(), exit.clone()]);
    let lines = c.marker_connectors();
    assert_eq!(lines.len(), 1);
    assert!(lines[0].2, "long closed higher: profit");
    let ((x0, y0), (x1, y1), _) = lines[0];
    assert!((x0 - c.time_to_x(entry.time).unwrap()).abs() < 1e-9);
    assert!((y0 - c.price_to_y(100.0)).abs() < 1e-9 && (y1 - c.price_to_y(105.0)).abs() < 1e-9);
    assert!(x1 > x0);
    let with = c.scene().layers[LAYER_INDICATORS].tris.len();
    c.set_trade_marker_connectors(false);
    assert!(c.marker_connectors().is_empty());
    assert!(c.scene().layers[LAYER_INDICATORS].tris.len() < with);
    exit.price = 95.0;
    c.set_trade_marker_connectors(true);
    c.set_trade_markers(vec![entry, exit]);
    assert!(!c.marker_connectors()[0].2, "loss");
}

#[test]
fn preview_lines_are_fainter_and_pnl_from_follows_the_drag() {
    let (mut c, price) = with_order();
    // A draft take profit of a buy entry at `price - 10`: the exit side is sell.
    let mut tp = line("tp", TradingLineKind::TakeProfit, TradeSide::Sell, price);
    tp.preview = true;
    tp.qty = 2.0;
    tp.pnl_from = Some(price - 10.0);
    c.set_trading_lines(vec![tp]);
    let g = geom(&c, "tp");
    assert_eq!(
        g.color,
        c.line_color(TradingLineKind::TakeProfit, TradeSide::Sell)
            .with_alpha(PREVIEW_ALPHA)
    );
    // (price - (price - 10)) * 2 = +20.00, computed by the chart.
    assert!(texts(&g).contains(&"+20.00"), "{:?}", texts(&g));

    // Dragging it 2.5 up shows the P&L at the dragged price.
    let up = c.d_y(price + 2.5);
    drag(&mut c, mouse(400.0, g.y), mouse(400.0, up));
    let moved = geom(&c, "tp");
    assert!(texts(&moved).contains(&"+25.00"), "{:?}", texts(&moved));
    assert_eq!(
        c.take_trading_line_events(),
        vec![TradingLineEvent::Move {
            id: "tp".into(),
            price: price + 2.5
        }]
    );
}

#[test]
fn pnl_at_signs_and_precedence() {
    let mut sl = line("sl", TradingLineKind::StopLoss, TradeSide::Buy, 0.0);
    sl.qty = 3.0;
    sl.pnl_from = Some(100.0);
    // A buy closes a short: a stop above the entry loses.
    assert_eq!(sl.pnl_at(102.0), Some(-6.0));
    assert_eq!(sl.pnl_at(99.0), Some(3.0));
    sl.pnl = Some(1.5);
    assert_eq!(sl.pnl_at(102.0), Some(1.5), "pnl wins over pnl_from");
    sl.pnl = None;
    sl.pnl_from = None;
    assert_eq!(sl.pnl_at(102.0), None);
}

#[test]
fn touch_drag_out_of_a_preview_position_survives_price_ticks() {
    let mut c = chart(300);
    c.set_tick_size(Some(0.25));
    let price = snap_to_tick(c.y_to_price(300.0), 0.25);
    let mut entry = line(
        "draft:entry",
        TradingLineKind::Position,
        TradeSide::Buy,
        price,
    );
    entry.preview = true;
    entry.cancellable = false;
    c.set_trading_lines(vec![entry.clone()]);
    let label = geom(&c, "draft:entry").label;
    let (x, y) = (label.x + 10.0, label.y + label.h / 2.0);
    c.pointer_down(touch(x, y, 0.0));
    c.pointer_move(touch(x, y - 10.0, 50.0));
    // a tick moves the entry while the finger is down
    entry.price = price + 0.25;
    c.set_trading_lines(vec![entry.clone()]);
    c.pointer_move(touch(x, y - 60.0, 100.0));
    c.pointer_up(touch(x, y - 60.0, 150.0));
    assert!(
        matches!(
            c.take_trading_line_events()[..],
            [TradingLineEvent::CreateBracket {
                kind: BracketKind::TakeProfit,
                ..
            }]
        ),
        "up from a long entry is a take profit"
    );
}

fn centre(r: crate::layout::Rect) -> (f64, f64) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn click(c: &mut Chart, (x, y): (f64, f64)) {
    c.pointer_down(mouse(x, y));
    c.pointer_up(mouse(x, y));
}

#[test]
fn confirmed_moves_wait_for_the_check() {
    let (mut c, price) = with_order();
    c.set_confirm_line_moves(true);
    let y = c.price_to_y(price);
    drag(&mut c, mouse(400.0, y), mouse(400.0, y - 40.0));
    let moved = snap_to_tick(c.y_to_price(y - 40.0), 0.25);
    assert!(c.take_trading_line_events().is_empty(), "nothing sent yet");
    assert_eq!(c.pending_trading_line(), Some(("o1", moved)));
    let g = geom(&c, "o1");
    assert_eq!(g.price, moved, "waits at the new price");
    assert_eq!(*texts(&g).last().unwrap(), c.format_price(moved));
    assert!(g.cancel.is_none() && g.confirm.is_some() && g.revert.is_some());
    assert_eq!(
        c.trading_lines()[0].price,
        price,
        "the host's price is kept"
    );

    // A P&L tick re-sets the lines: it still waits.
    c.set_trading_lines(vec![line(
        "o1",
        TradingLineKind::Order,
        TradeSide::Buy,
        price,
    )]);
    let g = geom(&c, "o1");
    assert_eq!(g.price, moved);
    assert_eq!(
        c.cursor_at(centre(g.confirm.unwrap()).0, g.y),
        Cursor::Pointer
    );

    click(&mut c, centre(g.confirm.unwrap()));
    assert_eq!(
        c.take_trading_line_events(),
        [TradingLineEvent::Move {
            id: "o1".into(),
            price: moved
        }]
    );
    assert_eq!(c.pending_trading_line(), None);
    let g = geom(&c, "o1");
    assert_eq!(g.price, moved, "kept until the next set");
    assert!(g.cancel.is_some() && g.confirm.is_none());
}

#[test]
fn the_cross_escape_or_another_line_put_a_move_back() {
    let (mut c, price) = with_order();
    c.set_confirm_line_moves(true);
    let y = c.price_to_y(price);
    let back = |c: &mut Chart| {
        assert!(c.take_trading_line_events().is_empty());
        assert_eq!(c.pending_trading_line(), None);
        assert_eq!(geom(c, "o1").price, price);
    };

    drag(&mut c, mouse(400.0, y), mouse(400.0, y - 40.0));
    let cross = centre(geom(&c, "o1").revert.unwrap());
    click(&mut c, cross);
    back(&mut c);

    drag(&mut c, mouse(400.0, y), mouse(400.0, y - 40.0));
    assert!(c.cancel_trading_interaction(), "Esc");
    back(&mut c);

    // Dragging the waiting line again moves it on; back home nothing waits.
    drag(&mut c, mouse(400.0, y), mouse(400.0, y - 40.0));
    let y2 = geom(&c, "o1").y;
    drag(&mut c, mouse(400.0, y2), mouse(400.0, y2 - 30.0));
    let further = snap_to_tick(c.y_to_price(y2 - 30.0), 0.25);
    assert_eq!(c.pending_trading_line(), Some(("o1", further)));
    let y3 = geom(&c, "o1").y;
    drag(&mut c, mouse(400.0, y3), mouse(400.0, y));
    back(&mut c);

    // Touching another line puts it back.
    let tp_price = snap_to_tick(c.y_to_price(150.0), 0.25);
    c.set_trading_lines(vec![
        line("o1", TradingLineKind::Order, TradeSide::Buy, price),
        line("tp", TradingLineKind::TakeProfit, TradeSide::Sell, tp_price),
    ]);
    drag(&mut c, mouse(400.0, y), mouse(400.0, y + 40.0));
    assert!(c.pending_trading_line().is_some());
    let tp_y = c.price_to_y(tp_price);
    c.pointer_down(mouse(400.0, tp_y));
    c.pointer_up(mouse(400.0, tp_y));
    back(&mut c);

    // Turning it off puts it back too.
    drag(&mut c, mouse(400.0, y), mouse(400.0, y - 40.0));
    c.set_confirm_line_moves(false);
    back(&mut c);
    drag(&mut c, mouse(400.0, y), mouse(400.0, y - 40.0));
    assert_eq!(c.take_trading_line_events().len(), 1, "sent at once again");
}

#[test]
fn brackets_wait_and_preview_lines_never_do() {
    let mut c = chart(300);
    c.set_tick_size(Some(0.25));
    c.set_confirm_line_moves(true);
    let price = snap_to_tick(c.y_to_price(300.0), 0.25);
    let mut pos = line("long", TradingLineKind::Position, TradeSide::Buy, price);
    pos.cancellable = false;
    c.set_trading_lines(vec![pos.clone()]);
    drag(&mut c, mouse(400.0, 300.0), mouse(400.0, 240.0));
    let tp = snap_to_tick(c.y_to_price(240.0), 0.25);
    assert!(c.take_trading_line_events().is_empty());
    assert_eq!(c.pending_trading_line(), Some(("long", tp)));
    let waiting = c
        .trading_line_layout()
        .into_iter()
        .find(|g| g.index.is_none())
        .expect("the take profit waits on the chart");
    assert_eq!(waiting.segments[0].text, "TP");
    assert_eq!(waiting.price, tp);
    // Its buttons are reachable, though it is not one of the host's lines.
    click(&mut c, centre(waiting.confirm.unwrap()));
    assert_eq!(
        c.take_trading_line_events(),
        [TradingLineEvent::CreateBracket {
            id: "long".into(),
            kind: BracketKind::TakeProfit,
            price: tp,
        }]
    );
    assert!(c.trading_line_layout().iter().all(|g| g.index.is_some()));

    // The order ticket's draft is not the account: it moves at once.
    pos.preview = true;
    c.set_trading_lines(vec![pos]);
    drag(&mut c, mouse(400.0, 300.0), mouse(400.0, 360.0));
    assert_eq!(c.pending_trading_line(), None);
    assert!(matches!(
        c.take_trading_line_events()[..],
        [TradingLineEvent::CreateBracket {
            kind: BracketKind::StopLoss,
            ..
        }]
    ));
}

#[test]
fn check_and_cross_split_their_touch_targets() {
    let (mut c, price) = with_order();
    c.set_confirm_line_moves(true);
    let y = c.price_to_y(price);
    let label = geom(&c, "o1").label;
    // Touch: a label drags at once.
    c.pointer_down(touch(label.x + 5.0, y, 0.0));
    c.pointer_move(touch(label.x + 5.0, y - 20.0, 30.0));
    c.pointer_move(touch(label.x + 5.0, y - 40.0, 60.0));
    c.pointer_up(touch(label.x + 5.0, y - 40.0, 90.0));
    let g = geom(&c, "o1");
    let (ok, no) = (centre(g.confirm.unwrap()), centre(g.revert.unwrap()));
    assert_eq!(c.hit_pending(ok.0, ok.1 + 20.0, true), Some(true));
    assert_eq!(c.hit_pending(no.0, no.1 - 20.0, true), Some(false));
    assert_eq!(c.hit_pending(no.0 + 20.0, no.1, true), Some(false));
    assert_eq!(
        c.hit_pending(ok.0, ok.1 + 20.0, false),
        None,
        "mouse: the button only"
    );
    // A tap 18 px under the check sends it.
    c.pointer_down(touch(ok.0 + 4.0, ok.1 + 18.0, 200.0));
    c.pointer_up(touch(ok.0 + 4.0, ok.1 + 18.0, 250.0));
    assert!(matches!(
        c.take_trading_line_events()[..],
        [TradingLineEvent::Move { .. }]
    ));
}

#[test]
fn overlapping_axis_labels_share_one_block() {
    use crate::scene::AXIS_LABEL_HEIGHT as H;
    let mut c = chart(300);
    let lp = c.last_price().unwrap();
    // Lines well away from the last price label.
    let base = if lp.y > 250.0 { 100.0 } else { 350.0 };
    let at = |c: &Chart, y: f64| c.y_to_price(y);
    let order = line("lmt", TradingLineKind::Order, TradeSide::Buy, at(&c, base));
    let sl = line(
        "sl",
        TradingLineKind::StopLoss,
        TradeSide::Sell,
        at(&c, base + 8.0),
    );
    let far = if base < 200.0 { 180.0 } else { 450.0 };
    let tp = line(
        "tp",
        TradingLineKind::TakeProfit,
        TradeSide::Sell,
        at(&c, far),
    );
    c.set_trading_lines(vec![sl.clone(), tp.clone(), order.clone()]);
    let mine = |c: &Chart| -> Vec<AxisLabelBlock> {
        let lp = c.last_price().unwrap().label;
        c.trading_axis_labels()
            .into_iter()
            .filter(|b| b.rows.iter().all(|r| r.text != lp))
            .collect()
    };
    let blocks = mine(&c);
    assert_eq!(blocks.len(), 2, "the take profit stands alone");
    let (alone, b) = if blocks[0].rows.len() == 1 {
        (&blocks[0], &blocks[1])
    } else {
        (&blocks[1], &blocks[0])
    };
    assert_eq!(alone.rows[0].colors, [c.theme().up]);
    assert_eq!(b.rows.len(), 2);
    // Higher price on top, each in its line's colour, around the middle of the lines.
    assert_eq!(b.rows[0].text, c.format_axis_price(order.price));
    assert_eq!(b.rows[0].colors, [c.theme().accent]);
    assert_eq!(b.rows[1].colors, [c.theme().down]);
    assert_eq!(b.rows[1].y - b.rows[0].y, H, "rows touch");
    assert!((b.top + H - (base + 4.0)).abs() < 1e-9);

    // A third line that reaches the grown block joins it too.
    let tp2 = line(
        "tp2",
        TradingLineKind::TakeProfit,
        TradeSide::Sell,
        at(&c, base + 22.0),
    );
    c.set_trading_lines(vec![sl, order, tp2, tp]);
    let blocks = c.trading_axis_labels();
    assert!(blocks.iter().any(|b| b.rows.len() == 3));
    for w in blocks.windows(2) {
        assert!(
            w[1].top >= w[0].top + w[0].rows.len() as f64 * H - 0.5,
            "no overlap left"
        );
    }

    // At the bottom of the pane the block stays inside it.
    let pane = c.layout().pane;
    let a = line(
        "a",
        TradingLineKind::Order,
        TradeSide::Buy,
        at(&c, pane.bottom() - 1.0),
    );
    let b2 = line(
        "b",
        TradingLineKind::Order,
        TradeSide::Buy,
        at(&c, pane.bottom() - 3.0),
    );
    c.set_trading_lines(vec![a, b2]);
    let b = c.trading_axis_labels().into_iter().last().unwrap();
    assert!(b.top + b.rows.len() as f64 * H <= pane.bottom() + 1e-9);
}

#[test]
fn a_line_at_the_last_price_shares_its_row() {
    let mut c = chart(300);
    let lp = c.last_price().unwrap();
    let mut entry = line(
        "draft:entry",
        TradingLineKind::Position,
        TradeSide::Buy,
        lp.price,
    );
    entry.preview = true;
    c.set_trading_lines(vec![entry]);
    let blocks = c.trading_axis_labels();
    assert_eq!(blocks.len(), 1);
    let row = &blocks[0].rows[..];
    assert_eq!(row.len(), 1, "one price, one row");
    assert_eq!(row[0].text, lp.label);
    let last = if lp.up {
        c.theme().series_up
    } else {
        c.theme().series_down
    };
    assert_eq!(row[0].colors.len(), 2);
    assert_eq!(
        row[0].colors[1], last,
        "split: the line, then the last price"
    );

    // Without trading lines the last price is a block of one in its own colours.
    c.set_trading_lines(vec![]);
    let blocks = c.trading_axis_labels();
    assert_eq!(blocks[0].rows[0].colors, [last]);
    assert_eq!(blocks[0].rows[0].text_color, c.theme().text_on(last));
}
