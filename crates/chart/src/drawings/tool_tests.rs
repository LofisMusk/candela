//! Every drawing kind through the pointer, on every kind of chart, plus the geometry of
//! the single tools.

use super::geom::{Geom, HitPart, Pt};
use super::*;
use crate::chart::tests::{HOUR, chart, sample_bars};
use crate::chart_type::{BoxSize, ChartType};
use crate::input::{PointerButton, PointerEvent, PointerKind};
use crate::keymap::{Key, Modifiers};
use crate::price_scale::PriceScaleMode;
use crate::scene::{LAYER_DRAWINGS, tests::all_inside};
use DrawingKind as K;

fn ev(kind: PointerKind, x: f64, y: f64, shift: bool) -> PointerEvent {
    PointerEvent {
        id: if kind == PointerKind::Touch { 7 } else { 1 },
        kind,
        button: PointerButton::Primary,
        x,
        y,
        time_ms: 0.0,
        mods: Modifiers {
            shift,
            ..Modifiers::default()
        },
    }
}

fn mouse(x: f64, y: f64) -> PointerEvent {
    ev(PointerKind::Mouse, x, y, false)
}

fn click(c: &mut Chart, e: PointerEvent) {
    c.pointer_move(e);
    c.pointer_down(e);
    c.pointer_up(e);
}

/// Presses at the first point, moves through the others, releases at the last.
fn stroke(c: &mut Chart, kind: PointerKind, pts: &[Pt]) {
    let e = |p: &Pt| ev(kind, p.0, p.1, false);
    c.pointer_down(e(&pts[0]));
    for p in pts {
        c.pointer_move(e(p));
    }
    c.pointer_up(e(&pts[pts.len() - 1]));
}

/// Where the test puts the points of a drawing: a zigzag to the right.
fn spots(n: usize) -> Vec<Pt> {
    (0..n)
        .map(|i| {
            let y = if i % 2 == 0 { 340.0 } else { 220.0 };
            (180.0 + 60.0 * i as f64, y - 6.0 * i as f64)
        })
        .collect()
}

/// Creates a drawing with the tool and returns it.
fn create(c: &mut Chart, kind: K, device: PointerKind) -> Drawing {
    c.set_drawing_tool(Some(ToolKind::Draw(kind)));
    let before = c.drawings().len();
    if kind.is_freehand() {
        let pts: Vec<Pt> = (0..200)
            .map(|i| {
                let t = f64::from(i);
                (200.0 + t, 300.0 + 60.0 * (t / 20.0).sin())
            })
            .collect();
        stroke(c, device, &pts);
    } else {
        let n = if kind.is_open_ended() {
            4
        } else {
            kind.click_range().1
        };
        let pts = spots(n);
        for (i, p) in pts.iter().enumerate() {
            assert_eq!(c.drawings().len(), before, "{kind:?} before click {i}");
            click(c, ev(device, p.0, p.1, false));
        }
        if kind.is_open_ended() {
            assert_eq!(c.drawings().len(), before);
            click(c, ev(device, pts[n - 1].0, pts[n - 1].1, false));
        }
    }
    assert_eq!(c.drawings().len(), before + 1, "{kind:?} is finished");
    assert_eq!(c.drawing_tool(), None);
    let d = c.drawings()[before].clone();
    assert_eq!(d.kind, kind);
    assert_eq!(c.selected_drawing(), Some(d.id.as_str()));
    d.validate().unwrap();
    d
}

fn geom(c: &Chart, id: &str) -> Geom {
    c.drawing_geom(c.drawing(id).unwrap()).unwrap()
}

/// A visible point on the drawing's outline that is not on a handle.
fn spot_on(c: &Chart, g: &Geom) -> Pt {
    let r = c.drawing_rect();
    let mid = |a: Pt, b: Pt, t: f64| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
    let lines = g.segs.iter().map(|s| (s.a, s.b)).chain(
        g.strokes
            .iter()
            .flat_map(|s| s.pts.windows(2).map(|w| (w[0], w[1]))),
    );
    let areas = g.body.iter().map(|b| ((b.x, b.y), (b.right(), b.bottom())));
    lines
        .chain(areas)
        .flat_map(|(a, b)| [0.5, 0.37, 0.8, 0.1].map(|t| mid(a, b, t)))
        .find(|p| {
            r.contains(p.0, p.1)
                && g.handles
                    .iter()
                    .all(|h| (h.0 - p.0).hypot(h.1 - p.1) > 12.0)
        })
        .expect("something to grab")
}

/// Creates, checks, moves, edits, saves and deletes a drawing of every kind.
fn exercise(mut c: Chart, device: PointerKind, name: &str) {
    for &kind in K::ALL {
        let what = format!("{kind:?} on {name}");
        let d = create(&mut c, kind, device);
        let id = d.id.clone();
        let ch = c.take_drawing_changes();
        assert_eq!(ch.created, std::slice::from_ref(&id), "{what}");
        let g = geom(&c, &id);
        assert!(!g.handles.is_empty(), "{what}");
        let scene = c.scene();
        assert!(!scene.layers[LAYER_DRAWINGS].tris.is_empty(), "{what}");
        assert!(all_inside(&scene), "{what}");

        // the outline selects it, and dragging there moves all points
        let p = spot_on(&c, &g);
        c.select_drawing(None);
        assert!(
            matches!(c.hit_drawing(p.0, p.1, false), Some((_, HitPart::Body))),
            "{what} at {p:?}"
        );
        c.select_drawing(Some(&id));
        let step = c.time_scale().bar_spacing() * 3.0;
        stroke(
            &mut c,
            PointerKind::Mouse,
            &[p, (p.0 + step, p.1 + 9.0), (p.0 + step, p.1 + 18.0)],
        );
        let moved = c.drawing(&id).unwrap().clone();
        assert_eq!(moved.points.len(), d.points.len(), "{what}");
        for (a, b) in d.points.iter().zip(&moved.points) {
            // bricks of a timeless chart may share a time
            assert!(b.time >= a.time && b.price < a.price, "{what} moves");
        }
        assert_eq!(
            c.take_drawing_changes().updated,
            std::slice::from_ref(&id),
            "{what}"
        );

        // each handle reacts, and only by moving points
        for h in 0..geom(&c, &id).handles.len() {
            let before = c.drawing(&id).unwrap().clone();
            let from = geom(&c, &id).handles[h];
            if !c.drawing_rect().contains(from.0, from.1) {
                continue;
            }
            assert!(
                matches!(
                    c.hit_drawing(from.0, from.1, false),
                    Some((_, HitPart::Handle(_)))
                ),
                "{what} handle {h}"
            );
            let to = (from.0 + 3.0 * step, from.1 - 24.0);
            stroke(&mut c, PointerKind::Mouse, &[from, to]);
            let after = c.drawing(&id).unwrap().clone();
            assert_ne!(before.points, after.points, "{what} handle {h}");
            assert_eq!(before.style, after.style);
            after.validate().unwrap();
        }
        assert!(all_inside(&c.scene()), "{what} edited");

        // saved and loaded: the same drawing
        let now = c.drawing(&id).unwrap().clone();
        assert_eq!(Drawing::from_json(&now.to_json()).unwrap(), now, "{what}");

        // Escape in the middle of creating leaves nothing
        assert!(c.delete_selected_drawing(), "{what}");
        assert!(c.drawings().is_empty(), "{what}");
        if kind.click_range().0 > 1 && !kind.is_freehand() {
            c.set_drawing_tool(Some(ToolKind::Draw(kind)));
            click(&mut c, mouse(300.0, 300.0));
            c.pointer_move(mouse(350.0, 250.0));
            assert_eq!(c.drawing_progress().unwrap().placed, 1);
            let scene = c.scene();
            assert!(!scene.layers[LAYER_DRAWINGS].tris.is_empty(), "{what}");
            assert!(all_inside(&scene), "{what} preview");
            assert!(c.key(Key::Escape, Modifiers::default()));
            assert_eq!(c.drawing_tool(), None);
        }
        c.take_drawing_changes();
    }
}

#[test]
fn every_kind_with_the_mouse() {
    exercise(chart(300), PointerKind::Mouse, "candles");
}

#[test]
fn every_kind_with_touch() {
    exercise(chart(300), PointerKind::Touch, "candles");
}

#[test]
fn every_kind_on_other_scales() {
    for mode in [PriceScaleMode::Logarithmic, PriceScaleMode::Percentage] {
        let mut c = chart(300);
        c.set_price_scale_mode(mode);
        exercise(c, PointerKind::Mouse, &format!("{mode:?}"));
    }
    let mut c = chart(300);
    c.resize(800.0, 600.0, 2.0);
    c.scale_price(1.3);
    exercise(c, PointerKind::Mouse, "a manual range at 2x");
}

#[test]
fn every_kind_without_time() {
    let mut c = chart(300);
    c.set_chart_type(ChartType::Renko {
        size: BoxSize::Fixed { value: 2.0 },
        wicks: true,
    });
    assert!(c.bars().len() > 20);
    exercise(c, PointerKind::Mouse, "renko");
}

#[test]
fn bars_that_come_and_go_leave_the_points() {
    let mut c = chart(300);
    let mut kept = Vec::new();
    for &kind in K::ALL {
        kept.push(create(&mut c, kind, PointerKind::Mouse));
    }
    let older: Vec<_> = sample_bars(100)
        .into_iter()
        .map(|mut b| {
            b.time -= 100 * HOUR;
            b
        })
        .collect();
    let place = |c: &Chart| -> Vec<Vec<Pt>> {
        kept.iter()
            .map(|d| {
                d.points
                    .iter()
                    .map(|p| (c.d_x(p.time).unwrap(), c.d_y(p.price)))
                    .collect()
            })
            .collect()
    };
    let before = place(&c);
    c.prepend_bars(older);
    let after = place(&c);
    for (a, b) in before.iter().flatten().zip(after.iter().flatten()) {
        assert!((a.0 - b.0).abs() < 0.01, "{a:?} {b:?}");
    }
    assert_eq!(c.drawings(), kept.as_slice());
    c.set_chart_type(ChartType::HeikinAshi);
    c.set_chart_type(ChartType::Candles);
    assert_eq!(c.drawings(), kept.as_slice());
    // zoomed far out and far in nothing leaves the pane
    c.fit();
    assert!(all_inside(&c.scene()));
    c.apply(crate::keymap::Action::ZoomIn);
    for _ in 0..40 {
        c.apply(crate::keymap::Action::ZoomIn);
    }
    assert!(all_inside(&c.scene()));
}

#[test]
fn new_drawings_start_with_the_given_style() {
    let mut c = chart(300);
    let red = crate::theme::Color::parse("#F23645FF");
    let example = |kind: K, f: &dyn Fn(&mut Drawing)| {
        let n = kind.point_range().0;
        let mut d = Drawing::new(
            "x",
            kind,
            vec![
                DrawingPoint {
                    time: 0,
                    price: 0.0
                };
                n
            ],
        );
        d.style.color = red;
        d.style.text = "mine".into();
        d.style.closed = true;
        d.locked = true;
        d.visible = false;
        f(&mut d);
        d
    };
    let plan = PositionSettings {
        account_size: 500.0,
        ..PositionSettings::default()
    };
    c.set_drawing_defaults(vec![
        example(K::TrendLine, &|d| d.style.width = 99.0),
        example(K::Polyline, &|_| {}),
        example(K::Note, &|_| {}),
        example(K::LongPosition, &|d| d.position = Some(plan)),
    ]);
    // It shows while the drawing is still being made.
    c.set_drawing_tool(Some(ToolKind::Draw(K::TrendLine)));
    let p = spots(2);
    click(&mut c, mouse(p[0].0, p[0].1));
    c.pointer_move(mouse(p[1].0, p[1].1));
    assert_eq!(c.preview_drawing().unwrap().style.color, red);
    click(&mut c, mouse(p[1].0, p[1].1));
    let line = c.drawings()[0].clone();
    assert_eq!((line.style.color, line.style.width), (red, 10.0));
    assert!(line.visible && !line.locked);

    // Text and shape belong to a drawing.
    let poly = create(&mut c, K::Polyline, PointerKind::Mouse);
    assert_eq!((poly.style.color, poly.style.closed), (red, false));
    let note = create(&mut c, K::Note, PointerKind::Mouse);
    assert_eq!(note.style.text, "Text");
    let position = create(&mut c, K::LongPosition, PointerKind::Mouse);
    assert_eq!(position.position, Some(plan));

    // Other kinds and existing drawings are not touched.
    assert_eq!(
        create(&mut c, K::Ray, PointerKind::Mouse).style,
        K::Ray.default_style()
    );
    c.set_drawing_defaults(Vec::new());
    assert_eq!(c.drawings()[0], line);
    assert_eq!(
        create(&mut c, K::TrendLine, PointerKind::Mouse).style,
        K::TrendLine.default_style()
    );
}

fn at(c: &Chart, bar: usize, price: f64) -> DrawingPoint {
    DrawingPoint {
        time: c.bars()[bar].time,
        price,
    }
}

fn add(c: &mut Chart, kind: K, pts: &[(usize, f64)]) -> String {
    let points = pts.iter().map(|&(i, p)| at(c, i, p)).collect();
    c.add_drawing(Drawing::new("", kind, points)).unwrap()
}

fn texts(g: &Geom) -> Vec<&str> {
    g.labels.iter().map(|l| l.text.as_str()).collect()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn parallel_channel_keeps_its_width() {
    let mut c = chart(300);
    let id = add(
        &mut c,
        K::ParallelChannel,
        &[(250, 95.0), (270, 100.0), (260, 102.0)],
    );
    let g = geom(&c, &id);
    let width = g.handles[2].1 - g.handles[0].1;
    assert!(near(width, g.handles[3].1 - g.handles[1].1));
    // the third point lies on the second line: 4.5 above the first one there
    assert!(near(c.d_price(g.handles[2].1), 99.5));
    let (from, to) = (g.handles[1], (g.handles[1].0, g.handles[1].1 - 40.0));
    c.select_drawing(Some(&id));
    stroke(&mut c, PointerKind::Mouse, &[from, to]);
    let g2 = geom(&c, &id);
    assert!(near(g2.handles[0].1, g.handles[0].1));
    assert!(near(g2.handles[1].1, g.handles[1].1 - 40.0));
    assert!((g2.handles[2].1 - g2.handles[0].1 - width).abs() < 1e-3);
    // a corner of the second line changes the width only
    let from = g2.handles[2];
    stroke(&mut c, PointerKind::Mouse, &[from, (from.0, from.1 - 10.0)]);
    let g3 = geom(&c, &id);
    assert_eq!(g3.handles[..2], g2.handles[..2]);
    assert!((g3.handles[2].1 - from.1 + 10.0).abs() < 1e-3);
}

#[test]
fn rotated_rectangle_keeps_its_width() {
    let mut c = chart(300);
    let id = add(
        &mut c,
        K::RotatedRectangle,
        &[(250, 95.0), (270, 100.0), (262, 104.0)],
    );
    let width = |g: &Geom| {
        let (a, d) = (g.handles[0], g.handles[3]);
        (a.0 - d.0).hypot(a.1 - d.1)
    };
    let g = geom(&c, &id);
    c.select_drawing(Some(&id));
    let from = g.handles[0];
    stroke(
        &mut c,
        PointerKind::Mouse,
        &[from, (from.0 - 30.0, from.1 - 50.0)],
    );
    let g2 = geom(&c, &id);
    assert_ne!(g.handles[0], g2.handles[0]);
    assert!(
        (width(&g) - width(&g2)).abs() < 0.05,
        "{} {}",
        width(&g),
        width(&g2)
    );
    // still on the same side
    let side = |g: &Geom| {
        let (a, b, d) = (g.handles[0], g.handles[1], g.handles[3]);
        ((b.0 - a.0) * (d.1 - a.1) - (b.1 - a.1) * (d.0 - a.0)).signum()
    };
    assert_eq!(side(&g), side(&g2));
}

#[test]
fn flat_channel_has_a_horizontal_side() {
    let mut c = chart(300);
    let id = add(
        &mut c,
        K::FlatChannel,
        &[(250, 95.0), (270, 100.0), (260, 105.0)],
    );
    let g = geom(&c, &id);
    assert_eq!(g.handles[2].1, g.handles[3].1);
    assert!(near(c.d_price(g.handles[2].1), 105.0));
}

#[test]
fn regression_follows_the_closes_between_its_times() {
    let mut c = chart(0);
    let mut bars = sample_bars(100);
    for (i, b) in bars.iter_mut().enumerate() {
        // exactly on a line until bar 79, then somewhere else
        b.close = if i < 80 { 50.0 + 0.5 * i as f64 } else { 10.0 };
        b.high = b.close + 1.0;
        b.low = b.close - 1.0;
    }
    c.set_bars(bars);
    // the prices of the points do not matter, nor does their order
    let id = add(&mut c, K::RegressionTrend, &[(60, 1.0), (40, 99.0)]);
    let (reg, first) = {
        let d = c.drawing(&id).unwrap();
        c.regression_between(d.points[0].time, d.points[1].time)
            .unwrap()
    };
    assert_eq!(first, 40.0);
    assert!(near(reg.slope, 0.5) && near(reg.intercept, 70.0) && near(reg.sigma, 0.0));
    let g = geom(&c, &id);
    assert!(near(c.d_price(g.handles[0].1), 80.0));
    assert!(near(c.d_price(g.handles[1].1), 70.0));
    assert!(texts(&g).contains(&"R 1.000"));
    // one bar is no regression: a plain dashed line, no panic
    let one = add(&mut c, K::RegressionTrend, &[(60, 80.0), (60, 80.0)]);
    assert_eq!(geom(&c, &one).handles.len(), 2);
}

#[test]
fn info_line_and_ranges_show_the_numbers() {
    let mut c = chart(300);
    c.set_tick_size(Some(0.25));
    let pts = [(250, 100.0), (270, 105.0)];
    let id = add(&mut c, K::InfoLine, &pts);
    let g = geom(&c, &id);
    let change = format!("+{} (+5.00%)", c.format_price(5.0));
    let t = texts(&g);
    assert_eq!(t[..2], [change.as_str(), "20 bars, 20h"]);
    let deg = (g.handles[0].1 - g.handles[1].1)
        .atan2(g.handles[1].0 - g.handles[0].0)
        .to_degrees();
    assert_eq!(t[2], format!("{deg:.1}°"));

    let id = add(&mut c, K::PriceRange, &pts);
    assert_eq!(texts(&geom(&c, &id)), [format!("{change}, 20 ticks")]);
    let id = add(&mut c, K::DateRange, &pts);
    assert_eq!(texts(&geom(&c, &id)), ["20 bars, 20h"]);
    let id = add(&mut c, K::DatePriceRange, &pts);
    assert_eq!(texts(&geom(&c, &id)).len(), 2);
    let mut d = c.drawing(&id).unwrap().clone();
    d.style.hide_labels = true;
    assert!(c.drawing_geom(&d).unwrap().labels.is_empty());
}

#[test]
fn positions_are_created_with_a_plan_and_keep_their_sides() {
    let mut c = chart(300);
    c.set_tick_size(Some(0.5));
    for (kind, dir) in [(K::LongPosition, 1.0), (K::ShortPosition, -1.0)] {
        let d = create(&mut c, kind, PointerKind::Mouse);
        let [e, t, s] = d.points[..] else { panic!() };
        let risk = (e.price - s.price) * dir;
        assert!(risk > 0.0);
        assert!(near((t.price - e.price) * dir, 2.0 * risk));
        for p in &d.points {
            assert!(near(p.price * 2.0, (p.price * 2.0).round()), "on a tick");
        }
        assert!(t.time > e.time && t.time == s.time);
        let stats = c.drawing_position_stats(&d).unwrap();
        assert!(near(stats.ratio, 2.0));
        // 1 % of 10 000
        assert!(near(stats.loss, 100.0) && near(stats.profit, 200.0));

        // the target cannot be dragged past the entry
        let g = geom(&c, &d.id);
        let (target, stop) = (g.handles[2], g.handles[3]);
        stroke(&mut c, PointerKind::Mouse, &[target, (target.0, stop.1)]);
        let now = c.drawing(&d.id).unwrap().clone();
        assert!(near((now.points[1].price - e.price) * dir, 0.5), "one tick");
        assert_eq!(now.points[2], d.points[2]);
        // moving it keeps the distances
        let g = geom(&c, &d.id);
        let p = (
            (g.handles[0].0 + g.handles[1].0) / 2.0,
            (g.handles[0].1 + g.handles[3].1) / 2.0,
        );
        stroke(&mut c, PointerKind::Mouse, &[p, (p.0 + 20.0, p.1 + 33.0)]);
        let moved = c.drawing(&d.id).unwrap();
        let by = moved.points[0].price - now.points[0].price;
        assert!(by < 0.0);
        for (a, b) in now.points.iter().zip(&moved.points) {
            assert!(near(b.price - a.price, by));
        }
        assert!(c.delete_selected_drawing());
    }
    // it is a drawing only: no trading events
    assert!(c.take_trading_line_events().is_empty());
}

#[test]
fn fib_extension_and_levels_of_its_own() {
    let mut c = chart(300);
    let id = add(
        &mut c,
        K::FibExtension,
        &[(240, 95.0), (250, 105.0), (260, 98.0)],
    );
    let g = geom(&c, &id);
    let label = |v: &str, p: f64| format!("{v} ({})", c.format_price(p));
    let t = texts(&g);
    // C plus the move A–B times the level
    for (v, p) in [
        ("0", 98.0),
        ("0.618", 104.18),
        ("1", 108.0),
        ("1.618", 114.18),
    ] {
        assert!(t.contains(&label(v, p).as_str()), "{v}: {t:?}");
    }
    let mut d = c.drawing(&id).unwrap().clone();
    let red = crate::theme::Color::parse("#FF0000").unwrap();
    d.style.levels = Some(vec![
        FibLevel::new(0.5),
        FibLevel {
            color: Some(red),
            ..FibLevel::new(2.0)
        },
        FibLevel {
            visible: false,
            ..FibLevel::new(3.0)
        },
    ]);
    let g = c.drawing_geom(&d).unwrap();
    assert_eq!(texts(&g), [label("0.5", 103.0), label("2", 118.0)]);
    assert!(g.segs.iter().any(|s| s.color == red));
}

#[test]
fn time_zones_count_bars() {
    let mut c = chart(300);
    let id = add(&mut c, K::FibTimeZones, &[(240, 95.0), (244, 105.0)]);
    let g = geom(&c, &id);
    let xs: Vec<f64> = g
        .segs
        .iter()
        .filter(|s| s.a.0 == s.b.0 && s.a.1 != s.b.1)
        .map(|s| c.time.x_to_index(s.a.0 - c.layout.pane.x))
        .collect();
    for i in [240.0, 244.0, 248.0, 252.0, 260.0, 272.0, 292.0] {
        assert!(xs.iter().any(|x| near(*x, i)), "{i} in {xs:?}");
    }
}

#[test]
fn fans_circles_and_gann_box() {
    let mut c = chart(300);
    let pts = [(240, 95.0), (260, 105.0)];
    let on = |g: &Geom, p: Pt| {
        g.segs
            .iter()
            .any(|s| super::geom::dist_to_segment(p, s.a, s.b) < 1e-6)
    };
    let id = add(&mut c, K::FibFan, &pts);
    let g = geom(&c, &id);
    // through the 50 % price at the second point's time
    assert!(on(&g, (g.handles[1].0, c.d_y(100.0))));
    let id = add(&mut c, K::GannFan, &pts);
    let g = geom(&c, &id);
    assert!(on(&g, g.handles[1]), "1/1");
    assert!(on(&g, (g.handles[1].0, c.d_y(100.0))), "1/2");
    assert!(texts(&g).contains(&"1/1") && texts(&g).contains(&"8/1"));
    let id = add(&mut c, K::FibCircles, &pts);
    let g = geom(&c, &id);
    let (a, b) = (g.handles[0], g.handles[1]);
    let r = (a.0 - b.0).hypot(a.1 - b.1);
    assert!(
        g.strokes
            .iter()
            .any(|s| { s.pts.iter().all(|p| near((p.0 - a.0).hypot(p.1 - a.1), r)) })
    );
    let id = add(&mut c, K::GannBox, &pts);
    let g = geom(&c, &id);
    assert!(on(&g, (g.handles[0].0, c.d_y(97.5))), "a quarter in price");
    assert!(on(&g, (g.handles[0].0 + (b.0 - a.0) / 4.0, c.d_y(100.0))));
}

#[test]
fn pattern_ratios() {
    let mut c = chart(300);
    let id = add(
        &mut c,
        K::Xabcd,
        &[
            (200, 90.0),
            (220, 110.0),
            (240, 100.0),
            (260, 105.0),
            (280, 95.0),
        ],
    );
    let g = geom(&c, &id);
    // AB/XA, BC/AB, CD/BC, AD/XA
    assert_eq!(
        texts(&g),
        ["0.5", "0.5", "2", "0.75", "X", "A", "B", "C", "D"]
    );
    // labels lie outside the zigzag: above highs, below lows
    let y = |t: &str| g.labels.iter().find(|l| l.text == t).unwrap().y;
    assert!(y("A") < g.handles[1].1 && y("B") > g.handles[2].1);
    // a preview shows only what is placed
    c.set_drawing_tool(Some(ToolKind::Draw(K::Xabcd)));
    for p in spots(3) {
        click(&mut c, mouse(p.0, p.1));
    }
    c.pointer_move(mouse(400.0, 220.0));
    let g = c.drawing_geom(&c.preview_drawing().unwrap()).unwrap();
    let names: Vec<&str> = texts(&g)
        .into_iter()
        .filter(|t| t.chars().all(char::is_alphabetic))
        .collect();
    assert_eq!(names, ["X", "A", "B", "C"]);
}

#[test]
fn triangle_sides_meet() {
    let mut c = chart(300);
    let id = add(
        &mut c,
        K::TrianglePattern,
        &[(240, 110.0), (245, 90.0), (260, 105.0), (265, 95.0)],
    );
    let g = geom(&c, &id);
    let ends: Vec<Pt> = g.segs.iter().map(|s| s.b).collect();
    assert_eq!(ends.len(), 2);
    assert!(near(ends[0].0, ends[1].0) && near(ends[0].1, ends[1].1));
}

#[test]
fn paths_end_by_a_click_a_key_or_the_cap() {
    let mut c = chart(300);
    let pts = spots(4);
    let place = |c: &mut Chart, kind: K| {
        c.set_drawing_tool(Some(ToolKind::Draw(kind)));
        for p in &pts {
            click(c, mouse(p.0, p.1));
        }
    };
    assert!(!c.finish_drawing());
    place(&mut c, K::Polyline);
    let p = c.drawing_progress().unwrap();
    assert_eq!((p.placed, p.min, p.max, p.can_finish), (4, 2, 64, true));
    assert!(c.take_drawing_changes().progress);
    assert!(c.take_drawing_changes().is_empty(), "reported once");
    // on the first point: closed
    click(&mut c, mouse(pts[0].0 + 2.0, pts[0].1));
    let d = c.drawings()[0].clone();
    assert!(d.style.closed && d.points.len() == 4);
    assert!(c.take_drawing_changes().progress);

    place(&mut c, K::Path);
    assert!(c.finish_drawing());
    assert_eq!(c.drawings()[1].points.len(), 4);
    assert!(!c.drawings()[1].style.closed);

    c.set_drawing_tool(Some(ToolKind::Draw(K::Path)));
    for i in 0..MAX_POINTS {
        let y = if i % 2 == 0 { 200.0 } else { 300.0 };
        click(&mut c, mouse(80.0 + 8.0 * i as f64, y));
    }
    assert_eq!(c.drawings().len(), 3);
    assert_eq!(c.drawings()[2].points.len(), MAX_POINTS);
}

#[test]
fn brushes_are_smoothed_and_capped() {
    let mut c = chart(300);
    c.set_magnet(MagnetMode::Strong);
    c.set_drawing_tool(Some(ToolKind::Draw(K::Brush)));
    // a click is no stroke, the tool stays
    click(&mut c, mouse(300.0, 300.0));
    assert!(c.drawings().is_empty());
    assert!(c.drawing_tool().is_some());
    // a long wild scribble
    let pts: Vec<Pt> = (0..3000)
        .map(|i| {
            let t = f64::from(i) * 0.05;
            (350.0 + 200.0 * (t * 0.7).sin(), 280.0 + 120.0 * t.cos())
        })
        .collect();
    stroke(&mut c, PointerKind::Mouse, &pts);
    let d = c.drawings()[0].clone();
    assert!(d.points.len() <= MAX_POINTS && d.points.len() > 20);
    // no snapping to bars
    assert!(d.points.iter().any(|p| (p.time % HOUR) != 0));
    // a cancelled contact drops the stroke
    c.set_drawing_tool(Some(ToolKind::Draw(K::Highlighter)));
    c.pointer_down(ev(PointerKind::Touch, 300.0, 300.0, false));
    c.pointer_move(ev(PointerKind::Touch, 340.0, 320.0, false));
    c.pointer_cancel(7);
    assert_eq!(c.drawings().len(), 1);
    assert!(c.drawing_progress().is_none());
}

#[test]
fn notes_open_under_the_pointer() {
    let mut c = chart(300);
    let id = add(&mut c, K::Note, &[(280, 100.0)]);
    assert!(geom(&c, &id).labels.is_empty());
    let (x, y) = geom(&c, &id).handles[0];
    c.pointer_move(mouse(x, y - 15.0));
    assert_eq!(texts(&geom(&c, &id)), ["Text"]);
    c.pointer_move(mouse(x - 100.0, y));
    assert!(geom(&c, &id).labels.is_empty());
    c.select_drawing(Some(&id));
    assert_eq!(geom(&c, &id).labels.len(), 1);
}

#[test]
fn a_fill_turned_off_is_not_hit() {
    let mut c = chart(300);
    let id = add(&mut c, K::Ellipse, &[(240, 95.0), (270, 105.0)]);
    let g = geom(&c, &id);
    let m = (
        (g.handles[0].0 + g.handles[1].0) / 2.0,
        (g.handles[0].1 + g.handles[1].1) / 2.0,
    );
    assert!(c.hit_drawing(m.0, m.1, false).is_some());
    let mut d = c.drawing(&id).unwrap().clone();
    d.style.fill_color = crate::theme::Color::parse("#00000000");
    c.update_drawing(&id, d).unwrap();
    assert!(c.hit_drawing(m.0, m.1, false).is_none());
    assert!(c.hit_drawing(m.0, g.handles[0].1, false).is_some());
}

#[test]
fn zoom_to_a_box_and_back() {
    for mode in [
        PriceScaleMode::Normal,
        PriceScaleMode::Logarithmic,
        PriceScaleMode::Percentage,
    ] {
        let mut c = chart(300);
        c.set_price_scale_mode(mode);
        let view = |c: &Chart| {
            (
                c.time_scale().bar_spacing(),
                c.time_scale().right_offset(),
                c.price.auto_scale(),
            )
        };
        let start = view(&c);
        c.set_drawing_tool(Some(ToolKind::Zoom));
        let (a, b) = ((200.0, 150.0), (400.0, 350.0));
        let price = |c: &Chart, y: f64| c.d_price(y);
        let (top, bottom) = (price(&c, a.1), price(&c, b.1));
        let index = |c: &Chart, x: f64| c.time.x_to_index(x - c.layout.pane.x);
        let (i0, i1) = (index(&c, a.0), index(&c, b.0));
        c.pointer_down(mouse(a.0, a.1));
        c.pointer_move(mouse(b.0, b.1));
        assert!(c.zoom_box_geom().is_some());
        c.pointer_up(mouse(b.0, b.1));
        assert_eq!(c.drawing_tool(), None);
        assert!(c.drawings().is_empty() && c.zoom_box_geom().is_none());
        let r = c.drawing_rect();
        let tol = (top - bottom).abs() * 0.01;
        assert!((price(&c, r.y) - top).abs() < tol, "{mode:?}");
        assert!((price(&c, r.bottom()) - bottom).abs() < tol, "{mode:?}");
        assert!((index(&c, r.x) - i0).abs() < 0.3, "{mode:?}");
        assert!((index(&c, r.right()) - i1).abs() < 0.3, "{mode:?}");
        assert!(!c.price.auto_scale() && c.can_zoom_back());

        let zoomed = c.price.price_range();
        assert!(c.zoom_to_box(at(&c, 270, 98.0), at(&c, 275, 102.0)));
        assert!(c.zoom_back());
        let back = c.price.price_range();
        assert!(near(back.0, zoomed.0) && near(back.1, zoomed.1), "{mode:?}");
        assert!(c.zoom_back());
        let end = view(&c);
        assert!(near(end.0, start.0) && near(end.1, start.1) && end.2);
        assert!(!c.can_zoom_back() && !c.zoom_back());
    }
    let mut c = chart(300);
    // a click does not zoom and keeps the tool
    c.set_drawing_tool(Some(ToolKind::Zoom));
    stroke(
        &mut c,
        PointerKind::Mouse,
        &[(300.0, 300.0), (400.0, 301.0)],
    );
    assert!(!c.can_zoom_back() && c.drawing_tool().is_some());
    // a view the user resets has no way back
    assert!(c.zoom_to_box(at(&c, 270, 98.0), at(&c, 275, 102.0)));
    c.reset_view();
    assert!(!c.can_zoom_back());
}

#[test]
fn labels_stay_while_part_of_them_is_visible() {
    let mut c = chart(300);
    let r = c.drawing_rect();
    c.set_drawing_tool(Some(ToolKind::Draw(K::DateRange)));
    click(&mut c, mouse(r.x + 40.0, 200.0));
    click(&mut c, mouse(r.x + 80.0, 300.0));
    let id = c.drawings()[0].id.clone();
    let label = |c: &Chart| geom(c, &id).labels[0].clone();
    let shown = |c: &Chart, text: &str| {
        let scene = c.scene();
        let texts = &scene.layers[LAYER_DRAWINGS].texts;
        texts.iter().any(|t| t.text == text)
    };
    let half = crate::layout::text_width(&label(&c).text, label(&c).size) / 2.0;
    // scroll until the middle is just off the left edge, then until all of it is
    for (left, visible) in [(half * 0.5, true), (half + 20.0, false)] {
        let by = label(&c).x - (r.x - left);
        c.select_drawing(None);
        stroke(
            &mut c,
            PointerKind::Mouse,
            &[(600.0, 420.0), (600.0 - by, 420.0)],
        );
        let l = label(&c);
        assert!(l.x < r.x, "the anchor is outside: {}", l.x);
        assert_eq!(shown(&c, &l.text), visible, "{left}");
    }
}
