//! Runtime golden tests.
//!
//! * `tests/scripts/run_*.pine` run over the fixed bars in `tests/data/bars.csv`;
//!   their metadata and plot values are compared with `tests/expected/<name>.json`.
//! * `tests/scripts/type_error_*.pine` must fail to compile; their diagnostics
//!   are compared with `tests/expected/<name>.json`.
//!
//! Regenerate with `UPDATE_GOLDEN=1 cargo test -p candela-pine` and review the diff.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use candela_model::Bar;
use candela_pine::{
    HostContext, Limits, LineIndex, Lit, Prop, Runtime, ScriptInfo, ScriptOutput, StrategyReport,
    compile,
};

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

/// The built-in library as `(lib_<id>, source)` pairs.
fn library() -> Vec<(String, String)> {
    candela_pine::builtin_scripts()
        .iter()
        .map(|s| (format!("lib_{}", s.id), s.source.to_owned()))
        .collect()
}

fn scripts(prefix: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = fs::read_dir(dir("scripts"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "pine"))
        .filter_map(|p| {
            let name = p.file_stem()?.to_string_lossy().into_owned();
            name.starts_with(prefix)
                .then(|| (name, fs::read_to_string(&p).unwrap()))
        })
        .collect();
    out.sort();
    out
}

fn num(x: f64) -> String {
    if x.is_nan() {
        return "null".to_owned();
    }
    let r = (x * 1e8).round() / 1e8;
    serde_json::to_string(&(if r == 0.0 { 0.0 } else { r })).unwrap()
}

fn lit(l: &Lit) -> String {
    match l {
        Lit::Na => "null".to_owned(),
        Lit::Bool(b) => b.to_string(),
        Lit::Int(i) => i.to_string(),
        Lit::Float(f) => num(*f),
        Lit::Str(s) => serde_json::to_string(s).unwrap(),
        Lit::Color(c) => format!("\"#{c:08X}\""),
    }
}

fn props(p: &[Prop]) -> String {
    let parts: Vec<String> = p
        .iter()
        .map(|p| {
            format!(
                "{}: {}",
                serde_json::to_string(&p.name).unwrap(),
                lit(&p.value)
            )
        })
        .collect();
    format!("{{{}}}", parts.join(", "))
}

fn render(info: &ScriptInfo, outs: &[ScriptOutput]) -> String {
    let mut s = String::new();
    writeln!(s, "{{").unwrap();
    writeln!(
        s,
        "  \"title\": {},",
        serde_json::to_string(&info.title).unwrap()
    )
    .unwrap();
    writeln!(
        s,
        "  \"shorttitle\": {},",
        serde_json::to_string(&info.shorttitle).unwrap()
    )
    .unwrap();
    writeln!(s, "  \"overlay\": {},", info.overlay).unwrap();
    writeln!(
        s,
        "  \"precision\": {},",
        info.precision.map_or("null".to_owned(), |p| p.to_string())
    )
    .unwrap();
    writeln!(s, "  \"inputs\": [").unwrap();
    for (i, inp) in info.inputs.iter().enumerate() {
        let comma = if i + 1 < info.inputs.len() { "," } else { "" };
        writeln!(
            s,
            "    {{\"id\": {}, \"kind\": \"{:?}\", \"defval\": {}, \"props\": {}}}{comma}",
            inp.id,
            inp.kind,
            lit(&inp.defval),
            props(&inp.props)
        )
        .unwrap();
    }
    writeln!(s, "  ],").unwrap();
    writeln!(s, "  \"plots\": [").unwrap();
    for (i, p) in info.plots.iter().enumerate() {
        writeln!(s, "    {{").unwrap();
        writeln!(
            s,
            "      \"id\": {}, \"kind\": \"{}\",",
            p.id,
            p.kind.name()
        )
        .unwrap();
        writeln!(s, "      \"props\": {},", props(&p.props)).unwrap();
        let point = |o: &ScriptOutput| o.plots[i].clone();
        let nv = outs.first().map_or(0, |o| point(o).values.len());
        let nc = outs.first().map_or(0, |o| point(o).colors.len());
        let values: Vec<String> = (0..nv)
            .map(|k| {
                let xs: Vec<String> = outs.iter().map(|o| num(point(o).values[k])).collect();
                format!("        [{}]", xs.join(", "))
            })
            .collect();
        writeln!(s, "      \"values\": [\n{}\n      ],", values.join(",\n")).unwrap();
        let colors: Vec<String> = (0..nc)
            .map(|k| {
                let xs: Vec<String> = outs
                    .iter()
                    .map(|o| {
                        point(o).colors[k].map_or("null".to_owned(), |c| format!("\"#{c:08X}\""))
                    })
                    .collect();
                format!("        [{}]", xs.join(", "))
            })
            .collect();
        writeln!(s, "      \"colors\": [\n{}\n      ]", colors.join(",\n")).unwrap();
        let comma = if i + 1 < info.plots.len() { "," } else { "" };
        writeln!(s, "    }}{comma}").unwrap();
    }
    writeln!(s, "  ]").unwrap();
    writeln!(s, "}}").unwrap();
    s
}

fn compare(name: &str, actual: &str, failures: &mut Vec<String>) {
    let path = dir("expected").join(format!("{name}.json"));
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        fs::write(&path, actual).unwrap();
        return;
    }
    match fs::read_to_string(&path) {
        Ok(expected) if expected == actual => {}
        Ok(expected) => {
            let line = expected
                .lines()
                .zip(actual.lines())
                .position(|(a, b)| a != b)
                .unwrap_or(0);
            failures.push(format!(
                "{name}: output differs from {} at line {}; run with UPDATE_GOLDEN=1 and review the diff",
                path.display(),
                line + 1
            ));
        }
        Err(_) => failures.push(format!(
            "{name}: missing {}; run with UPDATE_GOLDEN=1",
            path.display()
        )),
    }
}

fn run(src: &str, host: HostContext) -> (ScriptInfo, Vec<ScriptOutput>) {
    let (info, outs, _) = run_with_report(src, host);
    (info, outs)
}

fn run_with_report(
    src: &str,
    host: HostContext,
) -> (ScriptInfo, Vec<ScriptOutput>, Option<StrategyReport>) {
    let prog = compile(src).unwrap_or_else(|d| panic!("compile errors: {d:?}"));
    let mut rt = Runtime::new(prog, host, Limits::default());
    let outs = rt.run_history(&bars()).unwrap();
    (rt.info().clone(), outs, rt.strategy_report())
}

/// Appends `"key": value` as the last member of the rendered object.
fn append_member(s: &mut String, key: &str, value: &str) {
    s.truncate(s.len() - "}\n".len());
    s.truncate(s.trim_end().len());
    writeln!(s, ",\n  \"{key}\": {value}").unwrap();
    writeln!(s, "}}").unwrap();
}

/// Alert conditions (metadata, then the bars where each one is true) and
/// `alert()` events, for scripts that use them.
fn render_alerts(s: &mut String, info: &ScriptInfo, outs: &[ScriptOutput]) {
    if !info.alert_conditions.is_empty() {
        let conds: Vec<String> = info
            .alert_conditions
            .iter()
            .map(|c| {
                let bars: Vec<String> = outs
                    .iter()
                    .filter(|o| o.alert_conditions[c.id as usize])
                    .map(|o| o.bar_index.to_string())
                    .collect();
                format!(
                    "    {{\"id\": {}, \"title\": {}, \"message\": {}, \"trueOnBars\": [{}]}}",
                    c.id,
                    serde_json::to_string(&c.title).unwrap(),
                    serde_json::to_string(&c.message).unwrap(),
                    bars.join(", ")
                )
            })
            .collect();
        append_member(
            s,
            "alertConditions",
            &format!("[\n{}\n  ]", conds.join(",\n")),
        );
    }
    let events: Vec<String> = outs
        .iter()
        .flat_map(|o| {
            o.alerts.iter().map(move |e| {
                format!(
                    "    {{\"bar\": {}, \"freq\": \"{}\", \"at\": {}, \"message\": {}}}",
                    o.bar_index,
                    e.freq.as_str(),
                    e.span.start,
                    serde_json::to_string(&e.message).unwrap()
                )
            })
        })
        .collect();
    if !events.is_empty() {
        append_member(s, "alerts", &format!("[\n{}\n  ]", events.join(",\n")));
    }
}

/// `render` plus alerts and, for strategies, the whole strategy report.
fn render_with_report(
    info: &ScriptInfo,
    outs: &[ScriptOutput],
    report: Option<&StrategyReport>,
) -> String {
    let mut s = render(info, outs);
    render_alerts(&mut s, info, outs);
    if let Some(report) = report {
        s.truncate(s.len() - "}\n".len());
        s.truncate(s.trim_end().len());
        let json = serde_json::to_string_pretty(report).unwrap();
        writeln!(s, ",\n  \"strategy\": {}", json.replace('\n', "\n  ")).unwrap();
        writeln!(s, "}}").unwrap();
    }
    s
}

#[test]
fn golden_runs() {
    let mut failures = Vec::new();
    let scripts = scripts("run_");
    assert!(!scripts.is_empty());
    for (name, src) in scripts.into_iter().chain(library()) {
        let (info, outs, report) = run_with_report(&src, HostContext::default());
        compare(
            &name,
            &render_with_report(&info, &outs, report.as_ref()),
            &mut failures,
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn golden_type_errors() {
    let mut failures = Vec::new();
    let scripts = scripts("type_error_");
    assert!(!scripts.is_empty());
    for (name, src) in scripts {
        let diags = match compile(&src) {
            Ok(_) => {
                failures.push(format!("{name}: expected type errors, got none"));
                continue;
            }
            Err(d) => d,
        };
        let idx = LineIndex::new(&src);
        let mut s = String::from("{\n  \"diagnostics\": [\n");
        let lines: Vec<String> = diags
            .iter()
            .map(|d| {
                let lc = idx.line_col(&src, d.span.start);
                format!(
                    "    {{\"line\": {}, \"col\": {}, \"message\": {}}}",
                    lc.line,
                    lc.col,
                    serde_json::to_string(&d.message).unwrap()
                )
            })
            .collect();
        s.push_str(&lines.join(",\n"));
        s.push_str("\n  ]\n}\n");
        compare(&name, &s, &mut failures);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Recalculating the forming bar on every tick must give exactly the same
/// confirmed results as a plain historical run.
#[test]
fn realtime_ticks_roll_back() {
    let bars = bars();
    for (name, src) in scripts("run_").into_iter().chain(library()) {
        let (_, history) = run(&src, HostContext::default());
        let mut rt = Runtime::new(
            compile(&src).unwrap(),
            HostContext::default(),
            Limits::default(),
        );
        for (i, bar) in bars.iter().enumerate() {
            let partial = Bar {
                high: bar.open.max(bar.close),
                low: bar.open.min(bar.close),
                close: bar.open,
                volume: bar.volume / 2.0,
                ..*bar
            };
            rt.update(&partial, false).unwrap();
            rt.update(&partial, false).unwrap();
            let tick = rt.update(bar, false).unwrap();
            if rt.strategy_props().is_some() {
                // Strategies without `calc_on_every_tick` wait for the close.
                assert!(
                    tick.plots
                        .iter()
                        .flat_map(|p| &p.values)
                        .all(|v| v.is_nan()),
                    "{name}: a strategy ran on a tick"
                );
            } else {
                assert_eq!(
                    format!("{:?}", tick.plots),
                    format!("{:?}", history[i].plots),
                    "{name}: unconfirmed bar {i} differs from history"
                );
                assert_eq!(
                    tick.alert_conditions, history[i].alert_conditions,
                    "{name}: unconfirmed alert conditions of bar {i} differ from history"
                );
            }
            // `alert()` events are not rolled back (a fired alert was sent),
            // so they are compared separately in `tests/alerts.rs`.
            let done = rt.update(bar, true).unwrap();
            let strip = |o: &ScriptOutput| ScriptOutput {
                alerts: Vec::new(),
                ..o.clone()
            };
            assert_eq!(
                format!("{:?}", strip(&done)),
                format!("{:?}", strip(&history[i])),
                "{name}: confirmed bar {i} differs from history"
            );
        }
    }
}

#[test]
fn new_bar_confirms_pending_one() {
    let bars = bars();
    let src = "//@version=6\nindicator(\"c\")\nvar int n = 0\nn += 1\nplot(n)\n";
    let mut rt = Runtime::new(
        compile(src).unwrap(),
        HostContext::default(),
        Limits::default(),
    );
    rt.update(&bars[0], false).unwrap();
    let out = rt.update(&bars[1], false).unwrap();
    assert_eq!(out.bar_index, 1);
    assert_eq!(out.plots[0].values, vec![2.0]);
    assert!(
        rt.update(&bars[0], true).is_err(),
        "older bars are rejected"
    );
}

#[test]
fn varip_keeps_intrabar_updates() {
    let bars = bars();
    let src = "//@version=6\nindicator(\"v\")\nvarip int ticks = 0\nvar int bars = 0\nticks += 1\nbars += 1\nplot(ticks)\nplot(bars)\n";
    let mut rt = Runtime::new(
        compile(src).unwrap(),
        HostContext::default(),
        Limits::default(),
    );
    rt.update(&bars[0], true).unwrap();
    rt.update(&bars[1], false).unwrap();
    rt.update(&bars[1], false).unwrap();
    let out = rt.update(&bars[1], true).unwrap();
    assert_eq!(out.plots[0].values, vec![4.0]);
    assert_eq!(out.plots[1].values, vec![2.0]);
}

#[test]
fn host_inputs_and_context() {
    let src = "//@version=6\nindicator(\"i\")\nlen = input.int(3, \"Len\")\nsrc = input.source(close, \"Src\")\nplot(ta.sma(src, len))\nplot(timeframe.isintraday ? 1 : 0)\nplot(str.length(syminfo.tickerid))\n";
    let mut inputs = BTreeMap::new();
    inputs.insert(0, Lit::Int(1));
    inputs.insert(1, Lit::Str("open".to_owned()));
    let mut host = HostContext {
        inputs,
        timeframe: "60".to_owned(),
        ..HostContext::default()
    };
    host.syminfo.prefix = "BINANCE".to_owned();
    host.syminfo.ticker = "BTCUSDT".to_owned();
    let (info, outs) = run(src, host);
    assert_eq!(info.inputs.len(), 2);
    assert_eq!(info.inputs[0].title(), "Len");
    let b = bars();
    assert_eq!(outs[5].plots[0].values, vec![b[5].open]);
    assert_eq!(outs[0].plots[1].values, vec![1.0]);
    assert_eq!(outs[0].plots[2].values, vec![15.0]);
}

#[test]
fn safety_limits() {
    let b = bars();
    let src = "//@version=6\nindicator(\"l\")\nx = 0\nwhile true\n    x += 1\nplot(x)\n";
    let limits = Limits {
        max_loop_iterations: 1000,
        ..Limits::default()
    };
    let mut rt = Runtime::new(compile(src).unwrap(), HostContext::default(), limits);
    let err = rt.update(&b[0], true).unwrap_err();
    assert!(err.message.contains("1000 iterations"), "{}", err.message);

    let src = "//@version=6\nindicator(\"l\")\nplot(close[10])\n";
    let limits = Limits {
        max_bars_back: 5,
        ..Limits::default()
    };
    let mut rt = Runtime::new(compile(src).unwrap(), HostContext::default(), limits);
    assert!(rt.update(&b[0], true).is_err());

    let src = "//@version=6\nindicator(\"t\")\nx = 0.0\nfor i = 0 to 50000\n    x += i\nplot(x)\n";
    let mut rt = Runtime::new(
        compile(src).unwrap(),
        HostContext::default(),
        Limits::default(),
    );
    let mut t = 0.0;
    rt.set_clock(Box::new(move || {
        t += 100.0;
        t
    }));
    let err = rt.update(&b[0], true).unwrap_err();
    assert!(err.message.contains("time budget"), "{}", err.message);
}

#[test]
fn input_bound_output_props_are_resolved() {
    let src = "//@version=6\nindicator(\"p\")\nlw = input.int(2, \"Width\")\nst = input.string(\"Histogram\", \"Style\", options = [\"Line\", \"Histogram\"])\nstyle = st == \"Line\" ? plot.style_line : plot.style_histogram\nplot(close, \"C\", linewidth = lw, style = style)\nhline(input.float(50, \"Level\"), \"L\", linewidth = lw)\n";
    let program = compile(src).unwrap();
    let mut inputs = BTreeMap::new();
    inputs.insert(0, Lit::Int(3));
    let mut rt = Runtime::new(
        program,
        HostContext {
            inputs,
            ..HostContext::default()
        },
        Limits::default(),
    );
    let get = |plots: &[candela_pine::PlotInfo], id: usize, name: &str| {
        plots[id]
            .props
            .iter()
            .find(|p| p.name == name)
            .map(|p| p.value.clone())
    };
    // before the first bar only compile-time props exist
    assert_eq!(get(&rt.plots(), 0, "linewidth"), None);
    assert_eq!(get(&rt.plots(), 0, "title"), Some(Lit::Str("C".into())));
    rt.update(&bars()[0], true).unwrap();
    let plots = rt.plots();
    assert_eq!(get(&plots, 0, "linewidth"), Some(Lit::Int(3)));
    assert_eq!(get(&plots, 0, "style"), Some(Lit::Str("histogram".into())));
    assert_eq!(get(&plots, 1, "linewidth"), Some(Lit::Int(3)));
    assert_eq!(
        rt.input_values(),
        vec![Lit::Int(3), Lit::Str("Histogram".into()), Lit::Float(50.0)]
    );
}
