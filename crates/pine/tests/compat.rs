//! Compatibility corpus: `tests/compat/*.pine` are our own scripts in the style
//! of popular community indicators, plus v4/v5 variants. The second line of
//! each script says what is expected:
//!
//! * `// compat: runs`: compiles and runs over `tests/data/bars.csv` without a
//!   runtime error, and plots or draws something (a drawing object at the end);
//! * `// compat: same-as <name>`: a v4/v5 variant; after the automatic upgrade
//!   it must plot exactly what `<name>.pine` plots (values and colours), and a
//!   strategy must make the same trades;
//! * `// compat: pending <reason>`: needs a feature that is not there yet
//!   (drawing objects, collections, `request.*`). It must parse, and if it
//!   compiles it must run; otherwise its errors must name the missing feature,
//!   not some unrelated problem. When the feature lands, flip it to `runs`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};

use candela_model::Bar;
use candela_pine::{HostContext, Limits, Runtime, ScriptOutput, SymInfo, compile, parse};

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

enum Expect {
    Runs,
    SameAs(String),
    Pending(String),
}

fn corpus() -> Vec<(String, String, Expect)> {
    let mut out: Vec<_> = fs::read_dir(dir("compat"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "pine"))
        .map(|p| {
            let name = p.file_stem().unwrap().to_string_lossy().into_owned();
            let src = fs::read_to_string(&p).unwrap();
            let marker = src
                .lines()
                .find_map(|l| l.trim().strip_prefix("// compat:"))
                .unwrap_or_else(|| panic!("{name}: missing `// compat:` line"))
                .trim()
                .to_owned();
            let expect = if marker == "runs" {
                Expect::Runs
            } else if let Some(n) = marker.strip_prefix("same-as ") {
                Expect::SameAs(n.trim().to_owned())
            } else if let Some(r) = marker.strip_prefix("pending") {
                Expect::Pending(r.trim().to_owned())
            } else {
                panic!("{name}: unknown compat marker {marker:?}")
            };
            (name, src, expect)
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(out.len() >= 10, "the corpus went missing");
    out
}

struct Run {
    outputs: Vec<ScriptOutput>,
    trades: Option<(usize, f64)>,
    /// Drawing objects that exist after the last bar.
    objects: usize,
}

/// The chart: hourly bars of `X:TEST`.
fn host() -> HostContext {
    HostContext {
        syminfo: SymInfo {
            ticker: "TEST".into(),
            prefix: "X".into(),
            timezone: "Etc/UTC".into(),
            session: "24x7".into(),
            ..SymInfo::default()
        },
        timeframe: "60".into(),
        ..HostContext::default()
    }
}

/// Hourly history of a requested symbol: 60 days of synthetic warm-up bars
/// before `bars.csv` (as a host loads history before the chart's first bar),
/// then `bars.csv`. Other symbols are the same series scaled.
fn source(symbol: &str) -> Vec<Bar> {
    let chart = bars();
    let first = chart[0];
    let n = 60 * 24;
    let mut out: Vec<Bar> = (0..n)
        .map(|i| {
            let x = i as f64;
            let c = first.open * (1.0 + 0.03 * (x / 37.0).sin() + 0.01 * (x / 5.0).cos());
            let o = c * (1.0 - 0.002 * (x / 3.0).sin());
            Bar {
                time: first.time - (n - i) as i64 * 3_600_000,
                open: o,
                high: o.max(c) * 1.004,
                low: o.min(c) * 0.996,
                close: c,
                volume: 1000.0 + 500.0 * (x / 7.0).sin().abs(),
            }
        })
        .collect();
    out.extend(chart);
    let scale = if symbol == "X:TEST" { 1.0 } else { 0.5 };
    for b in &mut out {
        b.open *= scale;
        b.high *= scale;
        b.low *= scale;
        b.close *= scale;
    }
    out
}

/// Merges hourly bars into bars of a Pine timeframe (UTC-aligned).
fn resample(src: &[Bar], tf: &str) -> Vec<Bar> {
    let digits: String = tf.chars().take_while(char::is_ascii_digit).collect();
    let n: i64 = digits.parse().unwrap_or(1);
    let ms = n * match &tf[digits.len()..] {
        "" => 60_000,
        "D" => 86_400_000,
        "W" => 7 * 86_400_000,
        u => panic!("unsupported test timeframe unit {u}"),
    };
    // Weeks start on Monday (1970-01-05).
    let origin = if tf.ends_with('W') { 4 * 86_400_000 } else { 0 };
    let mut out: Vec<Bar> = Vec::new();
    for b in src {
        let t = (b.time - origin).div_euclid(ms) * ms + origin;
        match out.last_mut() {
            Some(last) if last.time == t => {
                last.high = last.high.max(b.high);
                last.low = last.low.min(b.low);
                last.close = b.close;
                last.volume += b.volume;
            }
            _ => out.push(Bar { time: t, ..*b }),
        }
    }
    out
}

fn run(name: &str, src: &str) -> Run {
    let program = compile(src).unwrap_or_else(|d| panic!("{name}: does not compile: {d:#?}"));
    let mut rt = Runtime::new(program, host(), Limits::default());
    for r in rt.requests() {
        let data = resample(&source(&r.symbol), &r.timeframe);
        rt.set_request_bars(&r.symbol, &r.timeframe, &data, false);
    }
    let outputs = rt
        .run_history(&bars())
        .unwrap_or_else(|e| panic!("{name}: runtime error: {e:?}"));
    let trades = rt
        .strategy_report()
        .map(|r| (r.trades.len(), r.performance.all.net_profit));
    let d = rt.drawings();
    let objects = d.lines.len()
        + d.labels.len()
        + d.boxes.len()
        + d.tables.len()
        + d.polylines.len()
        + d.linefills.len();
    Run {
        outputs,
        trades,
        objects,
    }
}

fn shows_something(name: &str, r: &Run) {
    let any = r
        .outputs
        .iter()
        .flat_map(|o| &o.plots)
        .flat_map(|p| &p.values)
        .any(|v| v.is_finite());
    assert!(
        any || r.objects > 0,
        "{name}: no plot ever had a value and nothing is drawn"
    );
}

fn same(a: f64, b: f64) -> bool {
    (a.is_nan() && b.is_nan()) || (a - b).abs() <= 1e-9 * a.abs().max(1.0)
}

#[test]
fn corpus_scripts_behave_as_marked() {
    let all = corpus();
    let mut pending = Vec::new();
    for (name, src, expect) in &all {
        match expect {
            Expect::Runs => shows_something(name, &run(name, src)),
            Expect::SameAs(other) => {
                let (_, v6, _) = all
                    .iter()
                    .find(|(n, _, _)| n == other)
                    .unwrap_or_else(|| panic!("{name}: no script {other}"));
                let (a, b) = (run(name, src), run(other, v6));
                assert_eq!(a.trades, b.trades, "{name}: trades differ from {other}");
                for (i, (oa, ob)) in a.outputs.iter().zip(&b.outputs).enumerate() {
                    assert_eq!(oa.plots.len(), ob.plots.len(), "{name}: plot count");
                    for (j, (pa, pb)) in oa.plots.iter().zip(&ob.plots).enumerate() {
                        let ok = pa.values.len() == pb.values.len()
                            && pa.values.iter().zip(&pb.values).all(|(x, y)| same(*x, *y));
                        assert!(
                            ok,
                            "{name}: plot {j} at bar {i}: {:?} vs {other}: {:?}",
                            pa.values, pb.values
                        );
                        assert_eq!(pa.colors, pb.colors, "{name}: plot {j} colour at bar {i}");
                    }
                }
            }
            Expect::Pending(reason) => {
                let parsed = parse(src);
                assert!(
                    parsed.diagnostics.is_empty(),
                    "{name}: pending scripts must still parse: {:?}",
                    parsed.diagnostics
                );
                match compile(src) {
                    Ok(_) => shows_something(name, &run(name, src)),
                    Err(d) => {
                        let named = d.iter().any(|d| {
                            d.message.contains("not supported yet")
                                || d.message.contains("not available")
                                || d.message.contains("drawing objects")
                                || d.message.contains("collections")
                        });
                        assert!(
                            named,
                            "{name} (pending {reason}): errors do not name the missing feature: \
                             {d:#?}"
                        );
                        pending.push(name.as_str());
                    }
                }
            }
        }
    }
    eprintln!("compat corpus: {} scripts, pending: {pending:?}", all.len());
}

#[test]
fn session_stats_logs_on_the_last_bar() {
    let src = fs::read_to_string(dir("compat").join("session_stats.pine")).unwrap();
    let r = run("session_stats", &src);
    let logs: Vec<_> = r.outputs.iter().flat_map(|o| &o.logs).collect();
    assert_eq!(logs.len(), 1, "{logs:?}");
    assert!(
        logs[0].message.starts_with("80 bars, last close "),
        "{}",
        logs[0].message
    );
    assert!(
        logs[0].message.ends_with(" at 2024-01-04 07:00"),
        "{}",
        logs[0].message
    );
}

#[test]
fn breaker_blocks_track_blocks_from_their_creating_bar() {
    let src = fs::read_to_string(dir("compat").join("breaker_blocks.pine")).unwrap();
    let r = run("breaker_blocks", &src);
    let series =
        |p: usize| -> Vec<f64> { r.outputs.iter().map(|o| o.plots[p].values[0]).collect() };
    let (blocks, breakers, age) = (series(0), series(1), series(2));
    assert!(blocks.iter().any(|&b| b > 0.0), "no block found");
    assert!(breakers.iter().any(|&b| b > 0.0), "no block ever broke");
    assert!(r.objects > 0, "no box drawn");
    // `loc` of a bull block is the pivot bar (5 bars before the bar that
    // found it), so its age is at least 5.
    assert!(
        age.iter().filter(|a| a.is_finite()).all(|&a| a >= 5.0),
        "{age:?}"
    );
}

#[test]
fn upgraded_scripts_report_original_positions() {
    let src = fs::read_to_string(dir("compat").join("squeeze_v4.pine")).unwrap();
    let up = candela_pine::upgrade(&src).unwrap();
    assert_eq!(up.from_version, 4);
    // every change points into the original source, on a real token
    for c in &up.changes {
        assert!((c.span.end as usize) <= src.len(), "{c:?}");
    }
    let iff = up
        .changes
        .iter()
        .find(|c| c.message.starts_with("`iff"))
        .unwrap();
    assert!(src[iff.span.start as usize..].starts_with("iff("));
}

/// Every snippet of `tests/data/idioms.txt` compiles and runs.
#[test]
fn idioms_compile_and_run() {
    let text = fs::read_to_string(dir("data").join("idioms.txt")).unwrap();
    let mut n = 0;
    for part in text.split("\n//# ").skip(1) {
        let (name, src) = part.split_once('\n').unwrap();
        run(name, src);
        n += 1;
    }
    assert!(n >= 50, "only {n} snippets");
}
