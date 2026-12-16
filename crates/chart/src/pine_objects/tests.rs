//! Pine object rendering without a GPU: geometry, panes, clipping, tooltips.

use std::collections::BTreeMap;

use candela_model::Bar;
use candela_pine::drawing::{LabelStyle, Position, TableObj};

use super::*;
use crate::chart::tests::{HOUR, T0, chart};
use crate::scene::{LAYER_CROSSHAIR, LAYER_INDICATORS, Scene, Vertex, tests::all_inside};

const N: usize = 300;
const LAST: usize = N - 1;

fn with(src: &str) -> Chart {
    let mut c = chart(N);
    let id = c.add_indicator(src, BTreeMap::new());
    assert!(id.is_ok(), "{:?}", id.err());
    let ind = &c.indicators()[0];
    assert!(ind.error().is_none(), "{:?}", ind.error());
    c
}

fn script(overlay: bool, body: &str) -> String {
    format!("//@version=6\nindicator(\"t\", overlay = {overlay})\n{body}\n")
}

fn tris_of(scene: &Scene, rgb: u32) -> Vec<Vertex> {
    let c = Color::hex(rgb);
    scene.layers[LAYER_INDICATORS]
        .tris
        .iter()
        .filter(|v| v.color == c)
        .copied()
        .collect()
}

fn texts_of<'a>(scene: &'a Scene, text: &str) -> Vec<&'a TextPrim> {
    scene.layers[LAYER_INDICATORS]
        .texts
        .iter()
        .filter(|t| t.text == text)
        .collect()
}

fn pane_px(c: &Chart, i: usize) -> Rect {
    let r = c.layout().panes[i].rect;
    let s = c.scale_factor;
    Rect::new(r.x * s, r.y * s, r.w * s, r.h * s)
}

fn inside(r: &Rect, v: &Vertex) -> bool {
    let (x, y) = (f64::from(v.x), f64::from(v.y));
    x >= r.x - 0.01 && x <= r.right() + 0.01 && y >= r.y - 0.01 && y <= r.bottom() + 0.01
}

#[test]
fn lines_draw_clipped_to_their_pane() {
    let c = with(&script(
        true,
        &format!(
            "if bar_index == {LAST}\n    line.new(bar_index - 20, low, bar_index, high, color = #FF0000, width = 2, extend = extend.both)\n    line.new(bar_index - 20, high, bar_index, low, color = #00FF00, style = line.style_dashed)\n    line.new(bar_index - 20, close, bar_index, close, color = #0000FF, style = line.style_arrow_both)"
        ),
    ));
    let scene = c.scene();
    let pane = pane_px(&c, 0);
    let red = tris_of(&scene, 0xFF0000);
    assert!(!red.is_empty());
    assert!(red.iter().all(|v| inside(&pane, v)));
    // extended to both pane edges (a line crossing the whole pane)
    let xs: Vec<f32> = red.iter().map(|v| v.x).collect();
    let min = xs.iter().copied().fold(f32::MAX, f32::min);
    assert!(f64::from(min) <= pane.x + 2.0, "extends left: {min}");
    // dashes are more triangles than one solid segment
    assert!(tris_of(&scene, 0x00FF00).len() > 6 * 3);
    // arrow heads: two extra triangles on top of the solid line
    assert!(tris_of(&scene, 0x0000FF).len() >= 2 * 3 + 2 * 3);
    assert!(all_inside(&scene));
}

#[test]
fn objects_go_to_the_indicator_pane_unless_forced_onto_the_price_pane() {
    let c = with(&script(
        false,
        &format!(
            "plot(close)\nif bar_index == {LAST}\n    line.new(bar_index - 10, close, bar_index, close, color = #FF0000)\n    line.new(bar_index - 10, close, bar_index, close, color = #00FF00, force_overlay = true)"
        ),
    ));
    let scene = c.scene();
    let (main, sub) = (pane_px(&c, 0), pane_px(&c, 1));
    let red = tris_of(&scene, 0xFF0000);
    let green = tris_of(&scene, 0x00FF00);
    assert!(!red.is_empty() && !green.is_empty());
    assert!(red.iter().all(|v| inside(&sub, v)));
    assert!(green.iter().all(|v| inside(&main, v)));
}

#[test]
fn bar_time_and_bar_index_map_to_the_same_x() {
    let c = chart(N);
    let f = c.pine_frame_for_pane(0).unwrap();
    for i in [0i64, 150, LAST as i64, LAST as i64 + 5, -3] {
        let t = T0 + i * HOUR;
        let a = f.x(Some(i), XLoc::BarIndex).unwrap();
        let b = f.x(Some(t), XLoc::BarTime).unwrap();
        assert!((a - b).abs() < 1e-6, "bar {i}: {a} vs {b}");
    }
    // na coordinates are not drawn
    assert!(f.x(None, XLoc::BarIndex).is_none());
    assert!(f.y(f64::NAN).is_none());
}

fn label(style: LabelStyle, yloc: YLoc, text: &str) -> LabelObj {
    LabelObj {
        id: 1,
        x: Some(LAST as i64 - 5),
        y: 100.0,
        xloc: XLoc::BarIndex,
        yloc,
        style,
        color: Some(0x2962FFFF),
        text: candela_pine::drawing::TextStyle {
            text: text.to_owned(),
            color: Some(0xFFFFFFFF),
            ..Default::default()
        },
        tooltip: String::new(),
        force_overlay: false,
    }
}

#[test]
fn label_styles_place_the_bubble_around_the_anchor() {
    let c = chart(N);
    let f = c.pine_frame_for_pane(0).unwrap();
    let ax = f.x(Some(LAST as i64 - 5), XLoc::BarIndex).unwrap();
    let ay = f.y(100.0).unwrap();
    let geom = |s| label_geom(&f, &label(s, YLoc::Price, "Hi\nthere")).unwrap();

    let down = geom(LabelStyle::LabelDown).bubble.unwrap();
    assert!(down.bottom() < ay && (down.x + down.w / 2.0 - ax).abs() < 1e-9);
    let up = geom(LabelStyle::LabelUp).bubble.unwrap();
    assert!(up.y > ay);
    let left = geom(LabelStyle::LabelLeft).bubble.unwrap();
    assert!(left.x > ax);
    let right = geom(LabelStyle::LabelRight).bubble.unwrap();
    assert!(right.right() < ax);
    let ll = geom(LabelStyle::LabelLowerLeft).bubble.unwrap();
    assert!(ll.x > ax && ll.bottom() < ay);
    let ur = geom(LabelStyle::LabelUpperRight).bubble.unwrap();
    assert!(ur.right() < ax && ur.y > ay);
    let center = geom(LabelStyle::LabelCenter);
    assert!(center.pointer.is_none() && center.bubble.unwrap().contains(ax, ay));
    // two lines of text fit inside the bubble
    let g = geom(LabelStyle::LabelDown);
    assert_eq!(g.block.lines, ["Hi", "there"]);
    assert!(g.block.height <= down.h && g.block.width <= down.w);
    // text only
    let none = geom(LabelStyle::None);
    assert!(none.bubble.is_none() && none.shape.is_none() && none.hit.contains(ax, ay));
}

#[test]
fn shapes_sit_on_the_bar_with_yloc() {
    let c = chart(N);
    let f = c.pine_frame_for_pane(0).unwrap();
    let bar = c.bars()[LAST - 5];
    let above = label_geom(&f, &label(LabelStyle::TriangleDown, YLoc::AboveBar, "S")).unwrap();
    let (_, _, cy, sz) = above.shape.unwrap();
    assert!(cy + sz / 2.0 <= f.y(bar.high).unwrap(), "above the high");
    assert!(
        above.text_area.bottom() <= cy - sz / 2.0,
        "text above the shape"
    );
    let below = label_geom(&f, &label(LabelStyle::TriangleUp, YLoc::BelowBar, "B")).unwrap();
    let (_, _, cy, sz) = below.shape.unwrap();
    assert!(cy - sz / 2.0 >= f.y(bar.low).unwrap(), "below the low");
    assert!(below.text_area.y >= cy + sz / 2.0, "text below the shape");
}

#[test]
fn every_label_style_paints_inside_the_pane() {
    let styles = [
        "none",
        "xcross",
        "cross",
        "triangleup",
        "triangledown",
        "flag",
        "circle",
        "arrowup",
        "arrowdown",
        "label_up",
        "label_down",
        "label_left",
        "label_right",
        "label_lower_left",
        "label_lower_right",
        "label_upper_left",
        "label_upper_right",
        "label_center",
        "square",
        "diamond",
        "text_outline",
    ];
    let body: String = styles
        .iter()
        .enumerate()
        .map(|(k, s)| {
            format!(
                "    label.new(bar_index - {}, close, \"{s}\", style = label.style_{s}, color = #FF0000, textcolor = #FFFFFF)\n",
                k * 3
            )
        })
        .collect();
    let c = with(&script(true, &format!("if bar_index == {LAST}\n{body}")));
    assert_eq!(c.indicators()[0].drawings().labels.len(), styles.len());
    let scene = c.scene();
    assert!(all_inside(&scene));
    for s in styles {
        assert_eq!(texts_of(&scene, s).len(), 1, "text of {s}");
    }
    // every style except the text-only ones draws something in its colour
    assert!(tris_of(&scene, 0xFF0000).len() >= (styles.len() - 2) * 3);
}

#[test]
fn labels_off_screen_are_skipped() {
    let c = with(&script(
        true,
        "if bar_index == 10\n    label.new(bar_index, close, \"old\")",
    ));
    // the view shows the latest bars, so bar 10 is far off to the left
    assert!(texts_of(&c.scene(), "old").is_empty());
}

#[test]
fn boxes_fill_border_and_text() {
    let c = with(&script(
        true,
        &format!(
            "if bar_index == {LAST}\n    box.new(bar_index - 30, high + 5, bar_index - 5, low - 5, border_color = #FF0000, border_width = 2, bgcolor = #00FF0040, text = \"Range\", text_color = #FFFFFF)\n    box.new(bar_index - 30, high, bar_index - 5, low, border_color = #0000FF, border_style = line.style_dotted, bgcolor = na, text = \"fixed\", text_size = size.small, text_color = #FFFFFF, text_halign = text.align_left, text_valign = text.align_top)"
        ),
    ));
    let scene = c.scene();
    assert!(!tris_of(&scene, 0xFF0000).is_empty());
    let fill = pine_color(0x00FF0040);
    assert!(
        scene.layers[LAYER_INDICATORS]
            .tris
            .iter()
            .any(|v| v.color == fill)
    );
    let b = &c.indicators()[0].drawings().boxes[0];
    let f = c.pine_frame_for_pane(0).unwrap();
    let (x0, x1) = (f.x(b.left, b.xloc).unwrap(), f.x(b.right, b.xloc).unwrap());
    let (y0, y1) = (f.y(b.top).unwrap(), f.y(b.bottom).unwrap());
    let auto = texts_of(&scene, "Range");
    assert_eq!(auto.len(), 1);
    let t = auto[0];
    // auto-sized text is centred in the box and clipped to it
    assert!((f64::from(t.x) - (x0 + x1) / 2.0).abs() < 1.0);
    assert!((f64::from(t.y) - (y0 + y1) / 2.0).abs() < 1.0);
    assert!(t.size > 12.0, "grows to fill the box: {}", t.size);
    let clip = t.clip.unwrap();
    assert!(f64::from(clip[0]) >= x0 - 0.01 && f64::from(clip[2]) <= x1 + 0.01);
    // fixed size, top-left
    let fixed = texts_of(&scene, "fixed")[0];
    assert_eq!(fixed.size, 10.0);
    assert_eq!(fixed.align, crate::scene::TextAlign::Left);
    assert!(f64::from(fixed.x) < (x0 + x1) / 2.0);
    // dotted border: many small pieces
    assert!(tris_of(&scene, 0x0000FF).len() > 40 * 3);
    assert!(all_inside(&scene));
}

#[test]
fn linefills_and_polylines_fill_between_points() {
    let c = with(&script(
        true,
        &format!(
            "if bar_index == {LAST}\n    a = line.new(bar_index - 20, high, bar_index, high + 3, color = #FF0000)\n    b = line.new(bar_index, low - 3, bar_index - 20, low, color = #FF0000)\n    linefill.new(a, b, color = #00FF0080)"
        ),
    ));
    let scene = c.scene();
    let fill = pine_color(0x00FF0080);
    let n = scene.layers[LAYER_INDICATORS]
        .tris
        .iter()
        .filter(|v| v.color == fill)
        .count();
    // a quadrilateral: two triangles (lines with opposite directions are reordered)
    assert_eq!(n, 2 * 3);
}

#[test]
fn ear_clipping_handles_concave_polygons() {
    // an L shape (concave), area 3
    let l = [
        (0.0, 0.0),
        (2.0, 0.0),
        (2.0, 1.0),
        (1.0, 1.0),
        (1.0, 2.0),
        (0.0, 2.0),
    ];
    let tris = triangulate(&l);
    assert_eq!(tris.len(), l.len() - 2);
    let area: f64 = tris
        .iter()
        .map(|[a, b, c]| {
            let (a, b, c) = (l[*a], l[*b], l[*c]);
            ((b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)).abs() / 2.0
        })
        .sum();
    assert!((area - 3.0).abs() < 1e-9, "{area}");
    // clockwise works too
    let mut cw = l;
    cw.reverse();
    assert_eq!(triangulate(&cw).len(), 4);
    assert!(triangulate(&l[..2]).is_empty());
}

#[test]
fn curves_pass_through_their_points() {
    let pts = [(0.0, 0.0), (10.0, 5.0), (20.0, 0.0), (30.0, 5.0)];
    let c = curve(&pts, false);
    for p in pts {
        assert!(
            c.iter()
                .any(|q| (q.0 - p.0).abs() < 1e-9 && (q.1 - p.1).abs() < 1e-9)
        );
    }
    let closed = curve(&pts, true);
    assert_eq!(closed.first(), closed.last());
}

#[test]
fn polylines_render_lines_fills_and_curves() {
    use candela_pine::drawing::{PolyPoint, PolylineObj};
    let mut c = chart(N);
    let pts = |dy: f64| {
        (0..5)
            .map(|k| PolyPoint {
                x: Some(LAST as i64 - 20 + k * 4),
                y: 100.0 + dy + if k % 2 == 0 { 0.0 } else { 4.0 },
            })
            .collect::<Vec<_>>()
    };
    let pl = |id, curved, closed, dy| PolylineObj {
        id,
        points: pts(dy),
        curved,
        closed,
        xloc: XLoc::BarIndex,
        line_color: Some(0xFF0000FF),
        fill_color: closed.then_some(0x00FF0080),
        line_style: LineStyle::Solid,
        line_width: 2,
        force_overlay: false,
    };
    let f = c.pine_frame_for_pane(0).unwrap();
    let mut layer = Layer::default();
    let p = Painter { s: 1.0 };
    let rect = f.rect;
    pen(&mut layer, &p, rect).polyline(&f, &pl(1, false, false, 0.0));
    let straight = layer.tris.len();
    assert!(straight > 0);
    let mut layer = Layer::default();
    pen(&mut layer, &p, rect).polyline(&f, &pl(2, true, true, 0.0));
    let fill = pine_color(0x00FF0080);
    assert!(layer.tris.iter().any(|v| v.color == fill));
    assert!(layer.tris.len() > straight * 4, "curves have more segments");
    c.set_bars(vec![]);
}

fn table_obj(position: Position) -> TableObj {
    use candela_pine::drawing::{CellMerge, TextStyle};
    let cell = |column, row, text: &str, tooltip: &str| TableCell {
        column,
        row,
        text: TextStyle {
            text: text.to_owned(),
            color: Some(0xFFFFFFFF),
            ..Default::default()
        },
        width: 0.0,
        height: 0.0,
        bgcolor: Some(0x333333FF),
        tooltip: tooltip.to_owned(),
    };
    TableObj {
        id: 1,
        position,
        columns: 2,
        rows: 3,
        bgcolor: Some(0x000000FF),
        frame_color: Some(0xFF0000FF),
        frame_width: 2,
        border_color: Some(0x00FF00FF),
        border_width: 1,
        cells: vec![
            cell(0, 0, "Name", ""),
            cell(1, 0, "Value", "the value"),
            cell(0, 1, "RSI", ""),
            cell(1, 1, "55.2", ""),
            cell(0, 2, "a merged footer cell", "footer"),
        ],
        merges: vec![CellMerge {
            start_column: 0,
            start_row: 2,
            end_column: 1,
            end_row: 2,
        }],
        force_overlay: false,
    }
}

#[test]
fn tables_are_anchored_by_position_and_merge_cells() {
    let pane = Rect::new(0.0, 0.0, 700.0, 500.0);
    let t = table_obj(Position::TopRight);
    let g = table_geom(pane, &t).unwrap();
    assert!((g.outer.right() - (pane.right() - TABLE_MARGIN)).abs() < 1e-9);
    assert!((g.outer.y - TABLE_MARGIN).abs() < 1e-9);
    assert_eq!(g.cells.len(), 5);
    // the merged footer spans both columns, which grew to fit it
    let (footer, _, b) = g.cells.iter().find(|(_, c, _)| c.row == 2).unwrap();
    assert!((footer.x - g.cols[0].0).abs() < 1e-9);
    assert!((footer.right() - (g.cols[1].0 + g.cols[1].1)).abs() < 1e-9);
    assert!(b.width <= footer.w);
    // frame and borders are part of the size
    let inner: f64 = g.cols.iter().map(|c| c.1).sum::<f64>() + 1.0;
    assert!((g.outer.w - (inner + 4.0)).abs() < 1e-9);

    let t = table_obj(Position::BottomCenter);
    let g = table_geom(pane, &t).unwrap();
    assert!((g.outer.bottom() - (pane.bottom() - TABLE_MARGIN)).abs() < 1e-9);
    assert!((g.outer.x + g.outer.w / 2.0 - pane.w / 2.0).abs() < 1e-9);
    let t = table_obj(Position::MiddleLeft);
    let g = table_geom(pane, &t).unwrap();
    assert!((g.outer.x - TABLE_MARGIN).abs() < 1e-9);
    assert!((g.outer.y + g.outer.h / 2.0 - pane.h / 2.0).abs() < 1e-9);
    // cells with a width in percent of the pane
    let mut t = table_obj(Position::TopLeft);
    t.cells[0].width = 20.0;
    let g = table_geom(pane, &t).unwrap();
    assert!((g.cols[0].1 - 140.0).abs() < 1e-9);
    // empty tables are not drawn
    let mut t = table_obj(Position::TopLeft);
    t.cells.clear();
    assert!(table_geom(pane, &t).is_none());
}

#[test]
fn tables_from_scripts_render_cells() {
    let c = with(&script(
        false,
        "plot(close)\nvar t = table.new(position.top_right, 2, 2, bgcolor = #000000, border_color = #00FF00, border_width = 1)\nif bar_index == 299\n    table.cell(t, 0, 0, \"Close\", text_color = #FFFFFF)\n    table.cell(t, 1, 0, str.tostring(close), text_color = #FFFFFF, bgcolor = #FF0000)",
    ));
    let scene = c.scene();
    let sub = pane_px(&c, 1);
    assert_eq!(texts_of(&scene, "Close").len(), 1);
    let red = tris_of(&scene, 0xFF0000);
    assert!(!red.is_empty() && red.iter().all(|v| inside(&sub, v)));
    assert!(all_inside(&scene));
}

#[test]
fn tooltips_show_on_hover_and_tap() {
    let mut c = with(&script(
        true,
        &format!(
            "if bar_index == {LAST}\n    label.new(bar_index - 5, close, \"L\", style = label.style_label_center, tooltip = \"hello\\nworld\")\n    label.new(bar_index - 30, close, \"plain\")"
        ),
    ));
    let l = &c.indicators()[0].drawings().labels[0];
    let f = c.pine_frame_for_pane(0).unwrap();
    let hit = label_geom(&f, l).unwrap().hit;
    let (x, y) = (hit.x + hit.w / 2.0, hit.y + hit.h / 2.0);
    assert_eq!(c.pine_tooltip_at(x, y).as_deref(), Some("hello\nworld"));
    assert_eq!(c.pine_tooltip_at(x, y + 200.0), None);
    let tip_texts = |c: &Chart| {
        c.scene().layers[LAYER_CROSSHAIR]
            .texts
            .iter()
            .filter(|t| t.text == "hello" || t.text == "world")
            .count()
    };
    assert_eq!(tip_texts(&c), 0);
    // mouse hover
    c.set_crosshair(x, y);
    assert_eq!(tip_texts(&c), 2);
    c.hide_crosshair();
    assert_eq!(tip_texts(&c), 0);
    // tap (touch): stays until a tap elsewhere
    c.pine_tap(x, y);
    assert_eq!(tip_texts(&c), 2);
    c.pine_tap(x, y + 200.0);
    assert_eq!(tip_texts(&c), 0);
}

#[test]
fn hidden_indicators_draw_no_objects() {
    let mut c = with(&script(
        true,
        &format!(
            "if bar_index == {LAST}\n    line.new(bar_index - 5, close, bar_index, close, color = #FF0000)"
        ),
    ));
    let id = c.indicators()[0].id();
    assert!(!tris_of(&c.scene(), 0xFF0000).is_empty());
    c.set_indicator_visible(id, false);
    assert!(tris_of(&c.scene(), 0xFF0000).is_empty());
}

#[test]
fn realtime_ticks_move_objects_and_a_new_bar_confirms_them() {
    let mut c = with(&script(
        true,
        "var l = label.new(bar_index, close, \"last\")\nlabel.set_xy(l, bar_index, close)\nline.new(bar_index, close, bar_index + 1, close)",
    ));
    let last = *c.bars().last().unwrap();
    let ys = |c: &Chart| c.indicators()[0].drawings().labels[0].y;
    assert_eq!(ys(&c), last.close);
    // a tick on the last bar moves the label; the line of the previous tick is rolled back
    let lines = c.indicators()[0].drawings().lines.len();
    c.update_last_bar(Bar {
        close: last.close + 7.0,
        high: last.close + 7.0,
        ..last
    });
    assert_eq!(ys(&c), last.close + 7.0);
    assert_eq!(lines, 50);
    assert_eq!(c.indicators()[0].drawings().lines.len(), lines);
    // a new bar
    c.update_last_bar(Bar {
        time: last.time + HOUR,
        open: 1.0,
        high: 2.0,
        low: 0.5,
        close: 1.5,
        volume: 1.0,
    });
    assert_eq!(ys(&c), 1.5);
    let d = c.indicators()[0].drawings();
    assert_eq!(d.labels[0].x, Some(N as i64));
    assert_eq!(d.lines.len(), 50);
}

#[test]
fn runtime_errors_keep_the_objects_drawn_so_far() {
    let c = chart(N);
    let mut c = c;
    let id = c
        .add_indicator(
            &script(
                true,
                "if bar_index == 100\n    label.new(bar_index, close, \"kept\")\nif bar_index == 200\n    label.new(bar_index + 1000, close)",
            ),
            BTreeMap::new(),
        )
        .unwrap();
    let ind = c.indicator(id).unwrap();
    assert!(ind.error().is_some());
    assert_eq!(ind.drawings().labels.len(), 1);
}

#[test]
fn hundreds_of_objects_build_a_scene() {
    let c = with(&format!(
        "//@version=6\nindicator(\"t\", overlay = true, max_lines_count = 500, max_labels_count = 500, max_boxes_count = 500)\n{}\n",
        "line.new(bar_index - 1, close[1], bar_index, close, color = #FF0000)\nlabel.new(bar_index, high, str.tostring(bar_index), style = label.style_label_down)\nbox.new(bar_index - 2, high, bar_index, low, bgcolor = #00FF0020)",
    ));
    let d = c.indicators()[0].drawings();
    assert_eq!((d.lines.len(), d.labels.len(), d.boxes.len()), (N, N, N));
    let scene = c.scene();
    assert!(all_inside(&scene));
    assert!(texts_of(&scene, &LAST.to_string()).len() == 1);
}
