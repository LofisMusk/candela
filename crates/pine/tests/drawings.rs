//! Drawing objects (`line`, `label`, `box`, `table`, `linefill`, `chart.point`).
//!
//! * `tests/drawings/<name>.pine` run over `tests/data/bars.csv`; the final
//!   object set ([`Runtime::drawings`]) and the plot values are compared with
//!   `tests/drawings/<name>.json`. `type_error_*` scripts must fail to compile
//!   and their diagnostics are compared instead.
//! * The other tests check GC order, rollback on realtime ticks, revisions and
//!   runtime errors directly.
//!
//! Regenerate with `UPDATE_GOLDEN=1 cargo test -p candela-pine --test drawings`
//! and review the diff. The test scripts are written by us.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

use candela_model::Bar;
use candela_pine::drawing::{Drawings, Extend, LabelStyle, LineStyle, XLoc, YLoc};
use candela_pine::{HostContext, Limits, LineIndex, Runtime, compile};

fn dir(sub: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(sub)
}

fn bars() -> Vec<Bar> {
    let text = fs::read_to_string(dir("data").join("bars.csv")).unwrap();
    text.lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let f: Vec<f64> = l.split(',').map(|x| x.parse().unwrap()).collect();
            Bar {
                time: f[0] as i64,
                open: f[1],
                high: f[2],
                low: f[3],
                close: f[4],
                volume: f[5],
            }
        })
        .collect()
}

fn runtime(src: &str) -> Runtime {
    let prog = match compile(src) {
        Ok(p) => p,
        Err(d) => panic!("compile errors: {d:?}"),
    };
    Runtime::new(prog, HostContext::default(), Limits::default())
}

fn run(src: &str) -> Runtime {
    let mut rt = runtime(src);
    rt.run_history(&bars()).unwrap();
    rt
}

fn round(v: serde_json::Value) -> serde_json::Value {
    match v {
        serde_json::Value::Number(n) if n.is_f64() => {
            let x = n.as_f64().unwrap_or(0.0);
            let r = (x * 1e8).round() / 1e8;
            serde_json::json!(if r == 0.0 { 0.0 } else { r })
        }
        serde_json::Value::Array(a) => a.into_iter().map(round).collect(),
        serde_json::Value::Object(o) => o.into_iter().map(|(k, v)| (k, round(v))).collect(),
        v => v,
    }
}

fn compare(name: &str, actual: &str, failures: &mut Vec<String>) {
    let path = dir("drawings").join(format!("{name}.json"));
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        fs::write(&path, actual).unwrap();
        return;
    }
    match fs::read_to_string(&path) {
        Ok(expected) if expected == actual => {}
        Ok(_) => failures.push(format!(
            "{name}: output differs from {}; run with UPDATE_GOLDEN=1 and review the diff",
            path.display()
        )),
        Err(_) => failures.push(format!("{name}: missing {}", path.display())),
    }
}

#[test]
fn golden_drawings() {
    let mut failures = Vec::new();
    let mut scripts: Vec<PathBuf> = fs::read_dir(dir("drawings"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "pine"))
        .collect();
    scripts.sort();
    assert!(scripts.len() >= 5);
    for path in scripts {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let src = fs::read_to_string(&path).unwrap();
        let actual = if name.starts_with("type_error_") {
            let diags = compile(&src).expect_err("type_error_ scripts must not compile");
            let idx = LineIndex::new(&src);
            let lines: Vec<serde_json::Value> = diags
                .iter()
                .map(|d| {
                    let lc = idx.line_col(&src, d.span.start);
                    serde_json::json!({ "line": lc.line, "column": lc.col, "message": d.message })
                })
                .collect();
            serde_json::to_string_pretty(&lines).unwrap() + "\n"
        } else {
            let mut rt = runtime(&src);
            let outs = rt.run_history(&bars()).unwrap();
            let mut s = String::from("{\n  \"plots\": [\n");
            let n = rt.info().plots.len();
            for i in 0..n {
                let values: Vec<f64> = outs.iter().map(|o| o.plots[i].values[0]).collect();
                let line = serde_json::json!({
                    "title": rt.info().plots[i].title(),
                    "values": round(serde_json::json!(values)),
                });
                let comma = if i + 1 < n { "," } else { "" };
                s += &format!("    {line}{comma}\n");
            }
            let drawings = serde_json::to_string_pretty(&round(serde_json::json!(rt.drawings())))
                .unwrap()
                .replace('\n', "\n  ");
            s + &format!("  ],\n  \"drawings\": {drawings}\n}}\n")
        };
        compare(&name, &actual, &mut failures);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn gc_deletes_oldest_first() {
    let src = "//@version=6\nindicator(\"gc\", max_lines_count = 3, max_labels_count = 2)\n\
               line.new(bar_index, close, bar_index + 1, close)\n\
               label.new(bar_index, close, str.tostring(bar_index))\n";
    let d = run(src).drawings();
    let xs: Vec<Option<i64>> = d.lines.iter().map(|l| l.x1).collect();
    assert_eq!(xs, vec![Some(77), Some(78), Some(79)]);
    let texts: Vec<&str> = d.labels.iter().map(|l| l.text.text.as_str()).collect();
    assert_eq!(texts, vec!["78", "79"]);
    // ids are global and in creation order
    assert!(d.lines[1].id < d.labels[0].id && d.labels[0].id < d.lines[2].id);
}

#[test]
fn default_limit_is_50_and_capped_at_500() {
    let src = "//@version=6\nindicator(\"gc\")\nline.new(bar_index, close, bar_index + 1, close)\n";
    assert_eq!(run(src).drawings().lines.len(), 50);
    let src = "//@version=6\nindicator(\"gc\", max_boxes_count = 5000)\n\
               box.new(bar_index, high, bar_index + 1, low)\n";
    assert_eq!(run(src).drawings().boxes.len(), 80);
}

#[test]
fn defaults_and_constants() {
    let src = "//@version=6\nindicator(\"d\", overlay = true)\n\
               if bar_index == 0\n    line.new(0, 1, 1, 2)\n    label.new(0, 1)\n\
               if bar_index == 1\n    line.new(chart.point.from_time(time, 5), chart.point.now(), xloc.bar_time, extend.left, color.red, line.style_dotted, 4, true)\n";
    let d = run(src).drawings();
    let l = &d.lines[0];
    assert_eq!(
        (l.xloc, l.extend, l.color, l.style, l.width, l.force_overlay),
        (
            XLoc::BarIndex,
            Extend::None,
            Some(0x2196F3FF),
            LineStyle::Solid,
            1,
            false
        )
    );
    let b = bars();
    let l = &d.lines[1];
    assert_eq!(
        (l.x1, l.y1, l.x2, l.y2),
        (Some(b[1].time), 5.0, Some(b[1].time), b[1].close)
    );
    assert_eq!(
        (l.xloc, l.extend, l.style, l.width, l.force_overlay),
        (XLoc::BarTime, Extend::Left, LineStyle::Dotted, 4, true)
    );
    let lb = &d.labels[0];
    assert_eq!(
        (
            lb.style,
            lb.yloc,
            lb.text.text.as_str(),
            lb.tooltip.as_str()
        ),
        (LabelStyle::LabelDown, YLoc::Price, "", "")
    );
}

#[test]
fn deleted_and_na_handles() {
    let src = "//@version=6\nindicator(\"del\")\n\
               var line l = line.new(0, 1, 1, 1)\nline n = na\n\
               if bar_index == 5\n    line.delete(l)\n    line.delete(n)\n\
               l.set_x2(bar_index)\nn.set_x2(bar_index)\n\
               plot(l.get_x2())\nplot(line.get_x2(n))\nplot(na(l) ? 1 : 0)\n";
    let mut rt = runtime(src);
    let outs = rt.run_history(&bars()).unwrap();
    assert_eq!(outs[4].plots[0].values[0], 4.0);
    assert!(outs[5].plots[0].values[0].is_nan());
    assert!(outs[0].plots[1].values[0].is_nan());
    // a deleted handle is not na
    assert_eq!(outs[79].plots[2].values[0], 0.0);
    assert!(rt.drawings().lines.is_empty());
}

#[test]
fn realtime_ticks_roll_back_objects() {
    let src = "//@version=6\nindicator(\"rt\", overlay = true)\n\
               var line l = line.new(0, close, 0, close)\nl.set_xy2(bar_index, close)\n\
               label.new(bar_index, close, \"tick\")\n";
    let all = bars();
    let (hist, last) = all.split_at(all.len() - 1);
    let mut rt = runtime(src);
    rt.run_history(hist).unwrap();
    let before = rt.drawings();
    let rev = rt.drawings_revision();
    for k in 0..3 {
        let mut tick = last[0];
        tick.close = last[0].close + f64::from(k);
        rt.update(&tick, false).unwrap();
        let d = rt.drawings();
        // one more label (rolled back on each tick), the line follows the tick
        assert_eq!(d.labels.len(), (before.labels.len() + 1).min(50));
        assert_eq!(d.lines[0].y2, tick.close);
        assert_eq!(d.lines[0].x2, Some(79));
        assert!(rt.drawings_revision() > rev);
    }
    rt.update(&last[0], true).unwrap();
    assert_eq!(rt.drawings(), run(src).drawings());
}

/// Every golden script fed tick by tick (two unconfirmed ticks, then the
/// confirmed bar) ends with the same objects and plots as the historical run:
/// ticks never leak objects, arrays from `*.all` or `polyline.new` points.
#[test]
fn goldens_survive_realtime_ticks() {
    for e in fs::read_dir(dir("drawings")).unwrap() {
        let path = e.unwrap().path();
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        if path.extension().is_none_or(|e| e != "pine") || name.starts_with("type_error_") {
            continue;
        }
        let src = fs::read_to_string(&path).unwrap();
        let mut hist = runtime(&src);
        let want = hist.run_history(&bars()).unwrap();
        let mut rt = runtime(&src);
        let mut got = Vec::new();
        for bar in bars() {
            for k in [1.0, -1.0] {
                let mut tick = bar;
                tick.close += k;
                tick.high = tick.high.max(tick.close);
                tick.low = tick.low.min(tick.close);
                rt.update(&tick, false).unwrap();
            }
            got.push(rt.update(&bar, true).unwrap());
        }
        assert_eq!(rt.drawings(), hist.drawings(), "{name}: objects differ");
        let bits = |o: &candela_pine::ScriptOutput| -> Vec<Vec<u64>> {
            let v = o
                .plots
                .iter()
                .map(|p| p.values.iter().map(|x| x.to_bits()).collect());
            v.collect()
        };
        for (i, (a, b)) in got.iter().zip(&want).enumerate() {
            assert_eq!(bits(a), bits(b), "{name}: plots differ at bar {i}");
        }
    }
}

#[test]
fn arrays_of_every_object_type() {
    let src = "//@version=6\nindicator(\"arrays\", overlay = true)\n\
               var ls = array.new_line()\nvar lb = array.new_label()\n\
               var bx = array.new_box()\nvar tb = array.new_table()\n\
               var lf = array.new_linefill()\nvar pl = array.new<polyline>()\n\
               var pts = array.new<chart.point>(0)\n\
               if barstate.isfirst\n\
               \x20   l1 = line.new(0, 1, 1, 1)\n\
               \x20   l2 = line.new(0, 2, 1, 2)\n\
               \x20   ls.push(l1), ls.push(l2)\n\
               \x20   lb.push(label.new(0, 1))\n\
               \x20   bx.push(box.new(0, 2, 1, 1))\n\
               \x20   tb.push(table.new(position.top_right, 1, 1))\n\
               \x20   lf.push(linefill.new(l1, l2, color.red))\n\
               \x20   pts.push(chart.point.from_index(0, 1)), pts.push(chart.point.from_index(1, 2))\n\
               \x20   pl.push(polyline.new(pts))\n\
               plot(ls.size() + lb.size() + bx.size() + tb.size() + lf.size() + pl.size(), \"n\")\n\
               plot(ls.get(1).get_y1(), \"y\")\n";
    let mut rt = runtime(src);
    let outs = rt.run_history(&bars()).unwrap();
    let last = outs.last().unwrap();
    assert_eq!(last.plots[0].values[0], 7.0);
    assert_eq!(last.plots[1].values[0], 2.0);
    let d = rt.drawings();
    assert_eq!(d.polylines[0].points.len(), 2);
    assert_eq!(d.linefills.len(), 1);
}

#[test]
fn revision_only_changes_with_objects() {
    let src = "//@version=6\nindicator(\"rev\")\nif bar_index == 3\n    label.new(bar_index, close)\nplot(close)\n";
    let all = bars();
    let mut rt = runtime(src);
    let mut revs = Vec::new();
    for b in &all[..6] {
        rt.update(b, true).unwrap();
        revs.push(rt.drawings_revision());
    }
    assert_eq!(revs, vec![0, 0, 0, 1, 1, 1]);
}

#[test]
fn objects_in_functions_and_loops() {
    let src = "//@version=6\nindicator(\"fn\", overlay = true)\n\
               mark(float y, string txt) =>\n    label.new(bar_index, y, txt)\n\
               if bar_index == 79\n    for i = 0 to 2\n        mark(close + i, str.tostring(i))\n";
    let d = run(src).drawings();
    let texts: Vec<&str> = d.labels.iter().map(|l| l.text.text.as_str()).collect();
    assert_eq!(texts, vec!["0", "1", "2"]);
}

#[test]
fn runtime_errors() {
    let cases = [
        (
            "line.new(bar_index, close, bar_index + 501, close)",
            "line.new: objects positioned with xloc.bar_index cannot be drawn more than 500 bars into the future",
        ),
        (
            "t = table.new(position.top_left, 2, 2)\ntable.cell(t, 2, 0, \"x\")",
            "table.cell: the cell (column 2, row 0) is outside the table (2 columns x 2 rows)",
        ),
        (
            "table.new(position.top_left, 0, 2)",
            "table.new: a table needs 1 to 1000 columns and rows, got 0 x 2",
        ),
        (
            "line.new(0, 1, 2, 3, xloc = \"nope\")",
            "line.new: invalid xloc \"nope\"; use xloc.bar_index or xloc.bar_time",
        ),
    ];
    for (body, want) in cases {
        let src = format!("//@version=6\nindicator(\"err\")\n{body}\n");
        let mut rt = runtime(&src);
        let err = rt.run_history(&bars()).unwrap_err();
        assert!(
            err.message.starts_with(want),
            "{body}: got {:?}",
            err.message
        );
        assert_eq!(err.bar_index, 0);
    }
    // xloc.bar_time has no future limit
    let src = "//@version=6\nindicator(\"t\")\nline.new(time, close, time + 86400000 * 1000, close, xloc.bar_time)\n";
    assert_eq!(run(src).drawings().lines.len(), 50);
}

#[test]
fn snapshot_serializes_for_hosts() {
    let src = "//@version=6\nindicator(\"json\")\nif bar_index == 0\n    line.new(0, na, 1, 2, color = #FF000080)\n";
    let d: Drawings = run(src).drawings();
    let j = serde_json::to_value(&d).unwrap();
    assert_eq!(j["lines"][0]["y1"], serde_json::Value::Null);
    assert_eq!(j["lines"][0]["color"], "#FF000080");
    assert_eq!(j["lines"][0]["xloc"], "bar_index");
    assert_eq!(j["lines"][0]["forceOverlay"], false);
    assert_eq!(j["tables"], serde_json::json!([]));
}
