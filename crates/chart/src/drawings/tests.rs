//! Drawing tests without a GPU: state machines, handles, magnet, constraints,
//! extrapolation, hit-testing and the scene.

use super::geom::HitPart;
use super::*;
use crate::chart::tests::{HOUR, chart};
use crate::input::{Cursor, PointerButton, PointerEvent, PointerKind};
use crate::keymap::{Key, Modifiers};
use crate::scene::{LAYER_DRAWINGS, tests::all_inside};

const SHIFT: Modifiers = Modifiers {
    shift: true,
    ctrl: false,
    alt: false,
    meta: false,
};
const CTRL: Modifiers = Modifiers {
    shift: false,
    ctrl: true,
    alt: false,
    meta: false,
};

fn ev(kind: PointerKind, x: f64, y: f64, t: f64, mods: Modifiers) -> PointerEvent {
    PointerEvent {
        id: if kind == PointerKind::Touch { 7 } else { 1 },
        kind,
        button: PointerButton::Primary,
        x,
        y,
        time_ms: t,
        mods,
    }
}

fn mouse(x: f64, y: f64) -> PointerEvent {
    ev(PointerKind::Mouse, x, y, 0.0, Modifiers::default())
}

fn touch(x: f64, y: f64, t: f64) -> PointerEvent {
    ev(PointerKind::Touch, x, y, t, Modifiers::default())
}

fn click(c: &mut Chart, e: PointerEvent) {
    c.pointer_down(e);
    c.pointer_up(e);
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

fn bar_x(c: &Chart, i: usize) -> f64 {
    c.time_to_x(c.bars()[i].time).unwrap()
}

fn tool(k: DrawingKind) -> Option<ToolKind> {
    Some(ToolKind::Draw(k))
}

/// A trend line from bar 250 at y=300 to bar 280 at y=200, added through the API.
fn with_line() -> (Chart, String) {
    let mut c = chart(300);
    let pts = vec![
        DrawingPoint {
            time: c.bars()[250].time,
            price: c.y_to_price(300.0),
        },
        DrawingPoint {
            time: c.bars()[280].time,
            price: c.y_to_price(200.0),
        },
    ];
    let id = c
        .add_drawing(Drawing::new("", DrawingKind::TrendLine, pts))
        .unwrap();
    (c, id)
}

#[test]
fn trend_line_click_move_click() {
    let mut c = chart(300);
    c.set_drawing_tool(tool(DrawingKind::TrendLine));
    let (x0, x1) = (bar_x(&c, 250), bar_x(&c, 280));
    click(&mut c, mouse(x0 + 1.0, 300.0));
    assert!(c.drawings().is_empty(), "waiting for the second point");
    c.pointer_move(mouse(x1, 200.0)); // hover moves the preview
    let preview = c.preview_drawing().unwrap();
    assert_eq!(preview.points[1].time, c.bars()[280].time);
    assert_eq!(c.cursor_at(x1, 200.0), Cursor::Crosshair);
    click(&mut c, mouse(x1 - 1.0, 200.0));

    assert_eq!(c.drawings().len(), 1);
    let d = &c.drawings()[0];
    assert_eq!(d.kind, DrawingKind::TrendLine);
    assert_eq!(d.points[0].time, c.bars()[250].time, "snapped to the bar");
    assert_eq!(d.points[1].time, c.bars()[280].time);
    assert!((d.points[0].price - c.y_to_price(300.0)).abs() < 1e-9);
    assert!((d.points[1].price - c.y_to_price(200.0)).abs() < 1e-9);
    assert_eq!(c.drawing_tool(), None, "back to the cursor");
    assert_eq!(c.selected_drawing(), Some(d.id.as_str()));
    let id = d.id.clone();
    let changes = c.take_drawing_changes();
    assert_eq!(changes.created, vec![id]);
    assert!(changes.tool && changes.selection);
    assert!(c.take_drawing_changes().is_empty(), "take semantics");
    assert!(c.preview_drawing().is_none());
}

#[test]
fn press_and_drag_creates_and_does_not_pan() {
    let mut c = chart(300);
    let ro = c.time_scale().right_offset();
    c.set_drawing_tool(tool(DrawingKind::Rectangle));
    let (a, b) = (mouse(bar_x(&c, 260), 150.0), mouse(bar_x(&c, 270), 250.0));
    drag(&mut c, a, b);
    assert_eq!(c.drawings().len(), 1);
    assert_eq!(c.drawings()[0].points[1].time, c.bars()[270].time);
    assert_eq!(c.time_scale().right_offset(), ro);
}

#[test]
fn one_point_kinds_finish_on_click_and_stay_mode_keeps_the_tool() {
    let mut c = chart(300);
    c.set_stay_in_drawing_mode(true);
    c.set_drawing_tool(tool(DrawingKind::HorizontalLine));
    click(&mut c, mouse(300.0, 200.0));
    click(&mut c, mouse(320.0, 250.0));
    assert_eq!(c.drawings().len(), 2);
    assert_eq!(c.drawing_tool(), tool(DrawingKind::HorizontalLine));
    let ids: Vec<_> = c.drawings().iter().map(|d| d.id.clone()).collect();
    assert_ne!(ids[0], ids[1]);
    let changes = c.take_drawing_changes();
    assert_eq!(changes.created.len(), 2);
    assert!(!changes.tool);
}

#[test]
fn escape_cancels_creation_then_selection() {
    let mut c = chart(300);
    c.set_drawing_tool(tool(DrawingKind::FibRetracement));
    click(&mut c, mouse(300.0, 200.0));
    assert!(c.key(Key::Escape, Modifiers::default()));
    assert!(c.drawings().is_empty());
    assert_eq!(c.drawing_tool(), None);
    // a later click pans/does nothing
    click(&mut c, mouse(350.0, 250.0));
    assert!(c.drawings().is_empty());

    let (mut c, id) = with_line();
    c.select_drawing(Some(&id));
    c.set_crosshair(100.0, 100.0);
    assert!(c.key(Key::Escape, Modifiers::default()));
    assert_eq!(c.selected_drawing(), None);
    assert!(c.crosshair().is_some(), "first Esc only deselects");
    assert!(c.key(Key::Escape, Modifiers::default()));
    assert!(c.crosshair().is_none());
}

#[test]
fn drag_whole_drawing_moves_time_and_price() {
    let (mut c, id) = with_line();
    let orig = c.drawing(&id).unwrap().clone();
    let ro = c.time_scale().right_offset();
    let (x0, x1) = (bar_x(&c, 250), bar_x(&c, 280));
    let mid = ((x0 + x1) / 2.0, 250.0);
    assert_eq!(c.drawing_at(mid.0, mid.1), Some(id.as_str()));
    assert_eq!(c.cursor_at(mid.0, mid.1), Cursor::Pointer);
    let spacing = c.time_scale().bar_spacing();
    drag(
        &mut c,
        mouse(mid.0, mid.1),
        mouse(mid.0 + 2.0 * spacing, mid.1 - 30.0),
    );
    assert_eq!(c.time_scale().right_offset(), ro, "no pan");
    let d = c.drawing(&id).unwrap();
    for (p, o) in d.points.iter().zip(&orig.points) {
        assert_eq!(p.time, o.time + 2 * HOUR);
        assert!((c.price_to_y(p.price) - (c.price_to_y(o.price) - 30.0)).abs() < 1e-6);
    }
    assert_eq!(c.selected_drawing(), Some(id.as_str()));
    let changes = c.take_drawing_changes();
    assert_eq!(changes.updated, vec![id.clone()]);

    // Shift keeps the move on one axis.
    let before = c.drawing(&id).unwrap().clone();
    let start = (
        bar_x(&c, 267),
        c.price_to_y((before.points[0].price + before.points[1].price) / 2.0),
    );
    let from = ev(PointerKind::Mouse, start.0, start.1, 0.0, SHIFT);
    let to = ev(
        PointerKind::Mouse,
        start.0 + 50.0,
        start.1 + 10.0,
        0.0,
        SHIFT,
    );
    drag(&mut c, from, to);
    let d = c.drawing(&id).unwrap();
    assert_ne!(d.points[0].time, before.points[0].time);
    assert_eq!(d.points[0].price, before.points[0].price);
}

#[test]
fn drag_handles() {
    let (mut c, id) = with_line();
    c.select_drawing(Some(&id));
    let orig = c.drawing(&id).unwrap().clone();
    let h = (bar_x(&c, 280), 200.0);
    assert_eq!(c.cursor_at(h.0, h.1), Cursor::Move);
    assert_eq!(
        c.hit_drawing(h.0, h.1, false),
        Some((0, HitPart::Handle(1)))
    );
    let target = (bar_x(&c, 290), 120.0);
    drag(
        &mut c,
        mouse(h.0 + 2.0, h.1 - 2.0),
        mouse(target.0, target.1),
    );
    let d = c.drawing(&id).unwrap();
    assert_eq!(d.points[0], orig.points[0], "the other point stays");
    assert_eq!(d.points[1].time, c.bars()[290].time);
    assert!((d.points[1].price - c.y_to_price(120.0)).abs() < 1e-9);

    // Rectangle: the extra corner (time of point 0, price of point 1).
    let mut c = chart(300);
    let p = |i: usize, y: f64, c: &Chart| DrawingPoint {
        time: c.bars()[i].time,
        price: c.y_to_price(y),
    };
    let pts = vec![p(250, 300.0, &c), p(270, 200.0, &c)];
    let id = c
        .add_drawing(Drawing::new("r", DrawingKind::Rectangle, pts.clone()))
        .unwrap();
    c.select_drawing(Some(&id));
    let corner = (bar_x(&c, 250), 200.0);
    let to = mouse(bar_x(&c, 245), 180.0);
    drag(&mut c, mouse(corner.0, corner.1), to);
    let d = c.drawing(&id).unwrap();
    assert_eq!(d.points[0].time, c.bars()[245].time);
    assert_eq!(d.points[0].price, pts[0].price);
    assert_eq!(d.points[1].time, pts[1].time);
    assert!((d.points[1].price - c.y_to_price(180.0)).abs() < 1e-9);
}

#[test]
fn magnet_snaps_to_ohlc() {
    let mut c = chart(300);
    let bar = c.bars()[260];
    let x = bar_x(&c, 260);
    let near_high = c.price_to_y(bar.high) - 10.0;
    let far = c.price_to_y(bar.high) - 100.0;

    c.set_magnet(MagnetMode::Strong);
    c.set_drawing_tool(tool(DrawingKind::HorizontalLine));
    click(&mut c, mouse(x, far));
    assert_eq!(c.drawings()[0].points[0].price, bar.high, "strong: always");

    c.set_magnet(MagnetMode::Weak);
    c.set_drawing_tool(tool(DrawingKind::HorizontalLine));
    click(&mut c, mouse(x, far));
    assert!((c.drawings()[1].points[0].price - c.y_to_price(far)).abs() < 1e-9);
    c.set_drawing_tool(tool(DrawingKind::HorizontalLine));
    click(&mut c, mouse(x, near_high));
    assert_eq!(
        c.drawings()[2].points[0].price,
        bar.high,
        "weak: when close"
    );

    // Mod toggles the magnet while drawing.
    c.set_magnet(MagnetMode::Off);
    c.set_drawing_tool(tool(DrawingKind::HorizontalLine));
    click(&mut c, ev(PointerKind::Mouse, x, far, 0.0, CTRL));
    assert_eq!(c.drawings()[3].points[0].price, bar.high);
    c.set_magnet(MagnetMode::Strong);
    c.set_drawing_tool(tool(DrawingKind::HorizontalLine));
    click(&mut c, ev(PointerKind::Mouse, x, far, 0.0, CTRL));
    assert!((c.drawings()[4].points[0].price - c.y_to_price(far)).abs() < 1e-9);
}

#[test]
fn shift_constrains_angle() {
    let mut c = chart(300);
    let (ax, ay) = (bar_x(&c, 250), 300.0);
    let spacing = c.time_scale().bar_spacing();
    let make = |c: &mut Chart, dx: f64, dy: f64| {
        c.set_drawing_tool(tool(DrawingKind::TrendLine));
        let from = ev(PointerKind::Mouse, ax, ay, 0.0, SHIFT);
        let to = ev(PointerKind::Mouse, ax + dx, ay + dy, 0.0, SHIFT);
        drag(c, from, to);
        c.drawings().last().unwrap().clone()
    };
    // nearly 45° up-right: exact 45° in screen space, x on a bar
    let d = make(&mut c, 20.0 * spacing, -17.0 * spacing);
    let (x0, y0) = (
        c.time_to_x(d.points[0].time).unwrap(),
        c.price_to_y(d.points[0].price),
    );
    let (x1, y1) = (
        c.time_to_x(d.points[1].time).unwrap(),
        c.price_to_y(d.points[1].price),
    );
    assert!(((x1 - x0) - (y0 - y1)).abs() < 1e-6, "{x0} {y0} {x1} {y1}");
    assert_eq!(d.points[1].time, c.bars()[270].time);
    // nearly horizontal: same price
    let d = make(&mut c, 15.0 * spacing, 4.0);
    assert_eq!(d.points[1].price, d.points[0].price);
    // nearly vertical: same time
    let d = make(&mut c, 3.0, -80.0);
    assert_eq!(d.points[1].time, d.points[0].time);
    assert!(d.points[1].price > d.points[0].price);
}

#[test]
fn rectangle_sides_resize_one_way() {
    let mut c = chart(300);
    let (x0, y0) = (bar_x(&c, 200), 200.0);
    let (x1, y1) = (bar_x(&c, 240), 320.0);
    c.set_drawing_tool(tool(DrawingKind::Rectangle));
    click(&mut c, mouse(x0, y0));
    click(&mut c, mouse(x1, y1));
    let before = c.drawings().last().unwrap().clone();
    c.select_drawing(Some(&before.id));
    let my = (y0 + y1) / 2.0;
    // the right side: only the second point's time
    let x260 = bar_x(&c, 260);
    drag(&mut c, mouse(x1, my), mouse(x260, my + 40.0));
    let d = c.drawings().last().unwrap().clone();
    assert_eq!(d.points[1].time, c.bars()[260].time);
    assert_eq!(d.points[1].price, before.points[1].price);
    assert_eq!(d.points[0], before.points[0]);
    // the top: only the first point's price
    let mx = (x0 + x260) / 2.0;
    drag(&mut c, mouse(mx, y0), mouse(mx + 30.0, y0 - 50.0));
    let e = c.drawings().last().unwrap().clone();
    assert!(e.points[0].price > d.points[0].price);
    assert_eq!(e.points[0].time, d.points[0].time);
    assert_eq!(e.points[1], d.points[1]);
}

#[test]
fn angle_snap_works_without_shift() {
    let mut c = chart(300);
    c.set_angle_snap(true);
    assert!(c.angle_snap());
    let (ax, ay) = (bar_x(&c, 250), 300.0);
    let spacing = c.time_scale().bar_spacing();
    // a finger: tap, then tap a little off horizontal
    c.set_drawing_tool(tool(DrawingKind::Ray));
    click(&mut c, touch(ax, ay, 0.0));
    click(&mut c, touch(ax + 15.0 * spacing, ay + 5.0, 500.0));
    let d = c.drawings().last().unwrap().clone();
    assert_eq!(d.points[1].price, d.points[0].price);
    // dragging its end handle a little off vertical keeps it vertical
    c.select_drawing(Some(&d.id));
    let (x1, y1) = (
        c.time_to_x(d.points[1].time).unwrap(),
        c.price_to_y(d.points[1].price),
    );
    drag(
        &mut c,
        touch(x1, y1, 1000.0),
        touch(ax + 2.0, ay - 90.0, 1100.0),
    );
    let d = c.drawings().last().unwrap().clone();
    assert_eq!(d.points[1].time, d.points[0].time);
    // off again: free angles
    c.set_angle_snap(false);
    c.set_drawing_tool(tool(DrawingKind::TrendLine));
    click(&mut c, mouse(ax, ay));
    click(&mut c, mouse(ax + 15.0 * spacing, ay + 20.0));
    let d = c.drawings().last().unwrap().clone();
    assert_ne!(d.points[1].price, d.points[0].price);
}

#[test]
fn points_extrapolate_into_the_future() {
    let mut c = chart(300);
    let last = *c.bars().last().unwrap();
    let x_future = bar_x(&c, 299) + 3.0 * c.time_scale().bar_spacing();
    c.set_drawing_tool(tool(DrawingKind::TrendLine));
    let first = mouse(bar_x(&c, 290), 250.0);
    click(&mut c, first);
    click(&mut c, mouse(x_future, 200.0));
    let d = c.drawings()[0].clone();
    assert_eq!(d.points[1].time, last.time + 3 * HOUR);
    assert!((c.time_to_x(d.points[1].time).unwrap() - x_future).abs() < 1e-9);
    // a new bar arrives: the future point now sits on that bar or beyond, same spacing
    let mut next = last;
    next.time += HOUR;
    c.update_last_bar(next);
    let x_new = c.time_to_x(d.points[1].time).unwrap();
    assert!((x_new - (bar_x(&c, 300) + 2.0 * c.time_scale().bar_spacing())).abs() < 1e-9);
    // the geometry is drawn and hit there
    let g = c.drawing_geom(&d).unwrap();
    assert!((g.handles[1].0 - x_new).abs() < 1e-9);
}

#[test]
fn delete_lock_and_hide() {
    let (mut c, id) = with_line();
    // nothing selected: Delete is not handled (the host keeps its default)
    assert!(!c.key(Key::Delete, Modifiers::default()));
    c.select_drawing(Some(&id));
    let mut d = c.drawing(&id).unwrap().clone();
    d.locked = true;
    c.update_drawing(&id, d).unwrap();
    assert!(!c.key(Key::Backspace, Modifiers::default()), "locked");
    // a locked drawing can be selected but not dragged, and the chart does not pan
    let ro = c.time_scale().right_offset();
    let mid = ((bar_x(&c, 250) + bar_x(&c, 280)) / 2.0, 250.0);
    let before = c.drawing(&id).unwrap().clone();
    drag(
        &mut c,
        mouse(mid.0, mid.1),
        mouse(mid.0 + 40.0, mid.1 + 40.0),
    );
    assert_eq!(c.drawing(&id).unwrap(), &before);
    assert_eq!(c.time_scale().right_offset(), ro);
    assert_eq!(c.cursor_at(mid.0, mid.1), Cursor::Pointer);

    let mut d = before.clone();
    d.locked = false;
    c.update_drawing(&id, d).unwrap();
    c.set_drawings_locked(true);
    drag(
        &mut c,
        mouse(mid.0, mid.1),
        mouse(mid.0 + 40.0, mid.1 + 40.0),
    );
    assert_eq!(c.drawing(&id).unwrap().points, before.points, "lock all");
    c.set_drawings_locked(false);

    c.set_drawings_hidden(true);
    assert_eq!(c.drawing_at(mid.0, mid.1), None);
    assert!(c.scene().layers[LAYER_DRAWINGS].tris.is_empty());
    c.set_drawings_hidden(false);
    assert_eq!(c.drawing_at(mid.0, mid.1), Some(id.as_str()));

    c.select_drawing(Some(&id));
    assert!(c.key(Key::Delete, Modifiers::default()));
    assert!(c.drawings().is_empty());
    let changes = c.take_drawing_changes();
    assert_eq!(changes.removed, vec![id]);
}

#[test]
fn hit_tolerance_depends_on_pointer() {
    let (mut c, id) = with_line();
    let (x0, x1) = (bar_x(&c, 250), bar_x(&c, 280));
    let mid = ((x0 + x1) / 2.0, 250.0);
    assert!(c.hit_drawing(mid.0, mid.1 + 10.0, false).is_none());
    assert!(c.hit_drawing(mid.0, mid.1 + 10.0, true).is_some());
    c.select_drawing(Some(&id));
    // 44 px handle target on touch
    assert_eq!(
        c.hit_drawing(x1 + 20.0, 200.0, true),
        Some((0, HitPart::Handle(1)))
    );
    assert_ne!(
        c.hit_drawing(x1 + 20.0, 200.0, false),
        Some((0, HitPart::Handle(1)))
    );
    // outside the price pane nothing is hit
    assert!(
        c.hit_drawing(c.layout().price_axis.x + 5.0, 200.0, true)
            .is_none()
    );
    // empty space: deselect on click, crosshair cursor
    assert_eq!(c.cursor_at(100.0, 500.0), Cursor::Crosshair);
    click(&mut c, mouse(100.0, 500.0));
    assert_eq!(c.selected_drawing(), None);
}

#[test]
fn measure_with_shift_and_tool() {
    let mut c = chart(300);
    let (a, b) = (c.bars()[250], c.bars()[270]);
    let from = ev(
        PointerKind::Mouse,
        bar_x(&c, 250),
        c.price_to_y(a.close),
        0.0,
        SHIFT,
    );
    let to = ev(
        PointerKind::Mouse,
        bar_x(&c, 270),
        c.price_to_y(b.close),
        0.0,
        SHIFT,
    );
    c.pointer_down(from);
    c.pointer_move(to);
    let m = c.measurement().unwrap();
    assert!(m.active);
    c.pointer_up(to);
    let m = c.measurement().unwrap();
    assert!(!m.active);
    assert_eq!(m.bars, 20);
    assert_eq!(m.duration_ms, 20 * HOUR);
    assert!((m.price_change - (b.close - a.close)).abs() < 1e-6);
    assert!((m.percent - (b.close - a.close) / a.close * 100.0).abs() < 1e-6);
    assert!(c.drawings().is_empty(), "never saved");
    let scene = c.scene();
    assert!(!scene.layers[LAYER_DRAWINGS].texts.is_empty(), "label");
    // the next click clears it without panning
    let ro = c.time_scale().right_offset();
    drag(&mut c, mouse(300.0, 300.0), mouse(350.0, 300.0));
    assert!(c.measurement().is_none());
    assert_eq!(c.time_scale().right_offset(), ro);

    c.set_drawing_tool(Some(ToolKind::Measure));
    let (a, b) = (mouse(bar_x(&c, 280), 300.0), mouse(bar_x(&c, 270), 250.0));
    click(&mut c, a);
    click(&mut c, b);
    let m = c.measurement().unwrap();
    assert_eq!(m.bars, -10);
    assert_eq!(c.drawing_tool(), None);
    assert!(c.key(Key::Escape, Modifiers::default()));
    assert!(c.measurement().is_none());
}

#[test]
fn touch_tap_tap_select_and_long_press_drag() {
    let mut c = chart(300);
    c.set_drawing_tool(tool(DrawingKind::TrendLine));
    let (x0, x1) = (bar_x(&c, 250), bar_x(&c, 280));
    c.pointer_down(touch(x0, 300.0, 0.0));
    c.pointer_up(touch(x0, 300.0, 50.0));
    assert!(c.drawings().is_empty());
    c.pointer_down(touch(x1, 200.0, 1000.0));
    c.pointer_up(touch(x1, 200.0, 1050.0));
    assert_eq!(c.drawings().len(), 1);
    let id = c.drawings()[0].id.clone();
    c.select_drawing(None);

    // tap on it selects
    let mid = ((x0 + x1) / 2.0, 250.0);
    c.pointer_down(touch(mid.0, mid.1 + 6.0, 2000.0));
    c.pointer_up(touch(mid.0, mid.1 + 6.0, 2050.0));
    assert_eq!(c.selected_drawing(), Some(id.as_str()));
    c.select_drawing(None);

    // a swipe on an unselected drawing pans
    let ro = c.time_scale().right_offset();
    c.pointer_down(touch(mid.0, mid.1, 3000.0));
    c.pointer_move(touch(mid.0 + 60.0, mid.1, 3020.0));
    c.pointer_up(touch(mid.0 + 60.0, mid.1, 3040.0));
    assert_ne!(c.time_scale().right_offset(), ro);
    assert_eq!(c.selected_drawing(), None);
    let mid = (
        c.time_to_x(c.drawing(&id).unwrap().points[0].time).unwrap() / 2.0
            + c.time_to_x(c.drawing(&id).unwrap().points[1].time).unwrap() / 2.0,
        250.0,
    );

    // a long press picks it up and drags it
    let before = c.drawing(&id).unwrap().clone();
    c.pointer_down(touch(mid.0, mid.1, 4000.0));
    c.tick(4600.0);
    assert_eq!(c.selected_drawing(), Some(id.as_str()));
    assert!(c.crosshair().is_none(), "no crosshair on a drawing");
    c.pointer_move(touch(mid.0, mid.1 - 40.0, 4700.0));
    c.pointer_up(touch(mid.0, mid.1 - 40.0, 4800.0));
    let d = c.drawing(&id).unwrap().clone();
    assert!(d.points[0].price > before.points[0].price);
    assert_eq!(d.points[0].time, before.points[0].time);

    // selected: its handle drags directly
    let h = (
        c.time_to_x(d.points[1].time).unwrap(),
        c.price_to_y(d.points[1].price),
    );
    c.pointer_down(touch(h.0 + 15.0, h.1, 5000.0));
    c.pointer_move(touch(h.0 + 15.0, h.1 + 60.0, 5050.0));
    c.pointer_up(touch(h.0 + 15.0, h.1 + 60.0, 5100.0));
    let d2 = c.drawing(&id).unwrap();
    assert_eq!(d2.points[0], d.points[0]);
    assert!(d2.points[1].price < d.points[1].price);
}

#[test]
fn scene_draws_drawings_handles_and_labels() {
    let (mut c, id) = with_line();
    let unselected = c.scene().layers[LAYER_DRAWINGS].tris.len();
    assert!(unselected > 0);
    c.select_drawing(Some(&id));
    let scene = c.scene();
    assert!(
        scene.layers[LAYER_DRAWINGS].tris.len() > unselected,
        "handles"
    );
    assert!(all_inside(&scene));

    let p = |i: usize, price: f64, c: &Chart| DrawingPoint {
        time: c.bars()[i].time,
        price,
    };
    let fib = Drawing::new(
        "f",
        DrawingKind::FibRetracement,
        vec![p(240, 95.0, &c), p(270, 105.0, &c)],
    );
    c.add_drawing(fib.clone()).unwrap();
    let mut note = Drawing::new("t", DrawingKind::Text, vec![p(260, 100.0, &c)]);
    note.style.text = "first\nsecond".into();
    c.add_drawing(note).unwrap();
    let mut ext = Drawing::new(
        "e",
        DrawingKind::ExtendedLine,
        vec![p(240, 95.0, &c), p(241, 95.5, &c)],
    );
    ext.style.line_style = LineDash::Dotted;
    c.add_drawing(ext).unwrap();
    for k in [
        DrawingKind::HorizontalLine,
        DrawingKind::HorizontalRay,
        DrawingKind::VerticalLine,
    ] {
        c.add_drawing(Drawing::new("", k, vec![p(250, 100.0, &c)]))
            .unwrap();
    }
    c.resize(800.0, 600.0, 2.0);
    let scene = c.scene();
    let layer = &scene.layers[LAYER_DRAWINGS];
    assert!(all_inside(&scene));
    let texts: Vec<&str> = layer.texts.iter().map(|t| t.text.as_str()).collect();
    assert!(texts.contains(&"first") && texts.contains(&"second"));
    let fib_label = format!("0.5 ({})", c.format_price(100.0));
    assert!(texts.contains(&fib_label.as_str()), "{texts:?}");
    assert_eq!(texts.iter().filter(|t| t.starts_with("0.")).count(), 5);

    // fib levels sit at their prices
    let g = c.drawing_geom(&fib).unwrap();
    let y618 = c.price_to_y(fib_price(&fib.points[0], &fib.points[1], 0.618));
    assert!(
        g.segs
            .iter()
            .any(|s| (s.a.1 - y618).abs() < 1e-9 && s.a.1 == s.b.1)
    );
    assert!((fib_price(&fib.points[0], &fib.points[1], 0.618) - 98.82).abs() < 1e-9);
}

#[test]
fn host_api_ids_and_changes() {
    let mut c = chart(300);
    c.set_drawing_id_prefix("s1-");
    let pt = DrawingPoint {
        time: c.bars()[10].time,
        price: 100.0,
    };
    let a = c
        .add_drawing(Drawing::new("", DrawingKind::HorizontalLine, vec![pt]))
        .unwrap();
    assert_eq!(a, "s1-1");
    // an existing id is skipped when generating
    c.add_drawing(Drawing::new("s1-2", DrawingKind::VerticalLine, vec![pt]))
        .unwrap();
    let b = c
        .add_drawing(Drawing::new("", DrawingKind::Text, vec![pt]))
        .unwrap();
    assert_eq!(b, "s1-3");
    // same id replaces
    c.add_drawing(Drawing::new("s1-2", DrawingKind::HorizontalRay, vec![pt]))
        .unwrap();
    assert_eq!(c.drawings().len(), 3);
    assert_eq!(c.drawing("s1-2").unwrap().kind, DrawingKind::HorizontalRay);
    assert!(
        c.add_drawing(Drawing::new("x", DrawingKind::TrendLine, vec![pt]))
            .is_err()
    );
    assert_eq!(
        c.update_drawing("nope", Drawing::new("", DrawingKind::Text, vec![pt])),
        Ok(false)
    );
    assert!(c.remove_drawing(&a));
    assert!(!c.remove_drawing(&a));
    assert!(
        c.take_drawing_changes().is_empty(),
        "API calls are not reported"
    );

    c.select_drawing(Some("s1-3"));
    c.set_drawings(vec![Drawing::new("", DrawingKind::Text, vec![pt])]);
    assert_eq!(c.drawings().len(), 1);
    assert_eq!(c.selected_drawing(), None);
    c.select_drawing(Some("unknown"));
    assert_eq!(c.selected_drawing(), None);
}

#[test]
fn shortcuts_pick_tools_and_are_reported() {
    let mut c = chart(300);
    let alt = Modifiers {
        alt: true,
        ..Modifiers::default()
    };
    assert!(c.key(Key::Character('f'), alt));
    assert_eq!(c.drawing_tool(), tool(DrawingKind::FibRetracement));
    assert!(c.take_drawing_changes().tool);
    let mod_alt = Modifiers { ctrl: true, ..alt };
    assert!(c.key(Key::Character('h'), mod_alt));
    assert!(c.drawings_hidden());
    let ch = c.take_drawing_changes();
    assert!(ch.hidden && !ch.tool);
    // API calls are not reported
    c.set_drawing_tool(None);
    c.set_drawings_hidden(false);
    assert!(c.take_drawing_changes().is_empty());
}

#[test]
fn change_log_merges_within_a_poll() {
    let mut log = ChangeLog::default();
    log.created("a");
    log.updated("a");
    log.updated("b");
    log.removed("c");
    let ch = log.take();
    assert_eq!(ch.created, vec!["a"]);
    assert_eq!(ch.updated, vec!["b"]);
    assert_eq!(ch.removed, vec!["c"]);
    log.created("x");
    log.removed("x");
    assert!(log.take().is_empty(), "created and removed in between");
    log.removed("y");
    log.created("y");
    assert_eq!(log.take().updated, vec!["y"]);
}

#[test]
fn json_round_trip_through_the_chart() {
    let (mut c, id) = with_line();
    let json = c.drawing(&id).unwrap().to_json();
    let back = Drawing::from_json(&json).unwrap();
    let mut other = chart(300);
    other.set_drawings(vec![back]);
    assert_eq!(other.drawings(), c.drawings());
    c.set_bars(crate::chart::tests::sample_bars(300));
    assert!(c.drawing_geom(c.drawing(&id).unwrap()).is_some());
}

#[test]
fn no_bars_no_drawing_and_no_panic() {
    let mut c = Chart::new(800.0, 600.0, 1.0);
    c.set_drawing_tool(tool(DrawingKind::TrendLine));
    click(&mut c, mouse(300.0, 200.0));
    click(&mut c, mouse(350.0, 250.0));
    assert!(c.drawings().is_empty());
    c.add_drawing(Drawing::new(
        "a",
        DrawingKind::HorizontalLine,
        vec![DrawingPoint {
            time: 0,
            price: 1.0,
        }],
    ))
    .unwrap();
    let _ = c.scene();
    assert!(c.measurement().is_none());
}

#[test]
fn cancel_restores_a_drag() {
    let (mut c, id) = with_line();
    let orig = c.drawing(&id).unwrap().clone();
    let mid = ((bar_x(&c, 250) + bar_x(&c, 280)) / 2.0, 250.0);
    c.pointer_down(mouse(mid.0, mid.1));
    c.pointer_move(mouse(mid.0 + 30.0, mid.1 + 30.0));
    assert_ne!(c.drawing(&id).unwrap(), &orig);
    assert_eq!(c.cursor_at(mid.0, mid.1), Cursor::Move);
    assert!(c.key(Key::Escape, Modifiers::default()));
    assert_eq!(c.drawing(&id).unwrap(), &orig);
    c.pointer_move(mouse(mid.0 + 60.0, mid.1 + 60.0));
    c.pointer_up(mouse(mid.0 + 60.0, mid.1 + 60.0));
    assert_eq!(c.drawing(&id).unwrap(), &orig);
    // pointercancel too
    c.pointer_down(mouse(mid.0, mid.1));
    c.pointer_move(mouse(mid.0 + 30.0, mid.1 + 30.0));
    c.pointer_cancel(1);
    assert_eq!(c.drawing(&id).unwrap(), &orig);
}
