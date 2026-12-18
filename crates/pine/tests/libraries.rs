//! Pine libraries: `library()`, `export`, `import`.
//!
//! * `tests/libraries/lib/<owner>__<Name>__<version>.pine` are the libraries
//!   the test resolver serves as `owner/Name/version`.
//! * `tests/libraries/<name>.pine` run over `tests/data/bars.csv` and their
//!   plot values (plus, for libraries, the exports) are compared with
//!   `tests/libraries/<name>.json`; `type_error_*` scripts must fail to
//!   compile and their diagnostics are compared instead. Every run is also
//!   replayed tick by tick.
//! * The other tests check loading errors, cycles, spans and export rules.
//!
//! Regenerate with `UPDATE_GOLDEN=1 cargo test -p candela-pine --test libraries`
//! and review the diff. The test scripts are written by us.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use candela_model::Bar;
use candela_pine::{
    ExportKind, HostContext, LibraryPath, Limits, LineIndex, Runtime, ScriptKind, compile,
    compile_with, imports,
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

/// The libraries in `tests/libraries/lib`.
fn libs() -> HashMap<LibraryPath, String> {
    let mut out = HashMap::new();
    for e in fs::read_dir(dir("libraries").join("lib")).unwrap() {
        let p = e.unwrap().path();
        let stem = p.file_stem().unwrap().to_string_lossy().into_owned();
        let parts: Vec<&str> = stem.split("__").collect();
        let path = LibraryPath::new(parts[0], parts[1], parts[2].parse().unwrap());
        out.insert(path, fs::read_to_string(&p).unwrap());
    }
    out
}

fn round(x: f64) -> serde_json::Value {
    if x.is_nan() {
        return serde_json::Value::Null;
    }
    let r = (x * 1e8).round() / 1e8;
    serde_json::json!(if r == 0.0 { 0.0 } else { r })
}

fn diag_json(src: &str, diags: &[candela_pine::Diagnostic]) -> String {
    let idx = LineIndex::new(src);
    let lines: Vec<serde_json::Value> = diags
        .iter()
        .map(|d| {
            let lc = idx.line_col(src, d.span.start);
            serde_json::json!({ "line": lc.line, "column": lc.col, "message": d.message })
        })
        .collect();
    serde_json::to_string_pretty(&lines).unwrap() + "\n"
}

fn compare(name: &str, actual: &str, failures: &mut Vec<String>) {
    let path = dir("libraries").join(format!("{name}.json"));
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

fn runtime(src: &str) -> Runtime {
    let prog = compile_with(src, &libs()).unwrap_or_else(|d| panic!("compile errors: {d:?}"));
    Runtime::new(prog, HostContext::default(), Limits::default())
}

fn plot_values(rt: &Runtime, outs: &[candela_pine::ScriptOutput]) -> Vec<(String, Vec<f64>)> {
    (0..rt.info().plots.len())
        .map(|i| {
            (
                rt.info().plots[i].title().to_owned(),
                outs.iter().map(|o| o.plots[i].values[0]).collect(),
            )
        })
        .collect()
}

#[test]
fn golden_libraries() {
    let mut failures = Vec::new();
    let mut scripts: Vec<PathBuf> = fs::read_dir(dir("libraries"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "pine"))
        .collect();
    scripts.sort();
    assert!(scripts.len() >= 6);
    for path in scripts {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let src = fs::read_to_string(&path).unwrap();
        let actual = if name.starts_with("type_error_") {
            let diags =
                compile_with(&src, &libs()).expect_err("type_error_ scripts must not compile");
            diag_json(&src, &diags)
        } else {
            let mut rt = runtime(&src);
            let outs = rt.run_history(&bars()).unwrap();
            let plots = plot_values(&rt, &outs);
            // Tick by tick (each bar as two unconfirmed ticks, then confirmed)
            // must give the same values.
            let mut ticked = runtime(&src);
            let mut touts = Vec::new();
            for b in bars() {
                let mut t = b;
                t.close = b.open;
                ticked.update(&t, false).unwrap();
                ticked.update(&b, false).unwrap();
                touts.push(ticked.update(&b, true).unwrap());
            }
            let tplots = plot_values(&ticked, &touts);
            for ((title, a), (_, b)) in plots.iter().zip(&tplots) {
                let same = a
                    .iter()
                    .zip(b)
                    .all(|(x, y)| x == y || (x.is_nan() && y.is_nan()));
                if !same {
                    failures.push(format!(
                        "{name}: plot '{title}' differs when run tick by tick"
                    ));
                }
            }
            let mut s = String::from("{\n");
            if let Some(lib) = &rt.info().library {
                let exports: Vec<serde_json::Value> = lib
                    .exports
                    .iter()
                    .map(|e| serde_json::json!({ "kind": e.kind.as_str(), "name": e.name, "signature": e.signature, "doc": e.doc }))
                    .collect();
                s += &format!(
                    "  \"library\": {},\n",
                    serde_json::json!({ "title": lib.title, "overlay": lib.overlay, "dynamicRequests": lib.dynamic_requests, "exports": exports })
                );
            }
            s += "  \"plots\": [\n";
            let n = plots.len();
            for (i, (title, values)) in plots.iter().enumerate() {
                let vals: Vec<serde_json::Value> = values.iter().map(|v| round(*v)).collect();
                let line = serde_json::json!({ "title": title, "values": vals });
                let comma = if i + 1 < n { "," } else { "" };
                s += &format!("    {line}{comma}\n");
            }
            s + "  ]\n}\n"
        };
        compare(&name, &actual, &mut failures);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn errors(src: &str, libs: &HashMap<LibraryPath, String>) -> Vec<(u32, String)> {
    let diags = compile_with(src, libs).expect_err("must not compile");
    let idx = LineIndex::new(src);
    diags
        .iter()
        .map(|d| (idx.line_col(src, d.span.start).line, d.message.clone()))
        .collect()
}

fn lib(name: &str, body: &str) -> String {
    format!("//@version=6\nlibrary(\"{name}\")\n{body}")
}

const HEAD: &str = "//@version=6\nindicator(\"x\")\n";

#[test]
fn missing_library_is_reported_on_the_import() {
    let src = format!("{HEAD}import nobody/Missing/1 as m\nplot(m.f(close))\n");
    let e = errors(&src, &HashMap::new());
    assert_eq!(
        e,
        vec![(
            3,
            "Cannot import 'nobody/Missing/1': library not found".to_owned()
        )]
    );
    // Without a resolver every import fails.
    let d = compile(&src).unwrap_err();
    assert!(
        d[0].message.contains("libraries are not available here"),
        "{d:?}"
    );
}

#[test]
fn cycles_are_reported() {
    let libs = HashMap::from([
        (
            LibraryPath::new("a", "A", 1),
            lib("A", "import b/B/1 as b\nexport f(float x) => b.g(x)\n"),
        ),
        (
            LibraryPath::new("b", "B", 1),
            lib("B", "import a/A/1 as a\nexport g(float x) => x\n"),
        ),
    ]);
    let src = format!("{HEAD}import a/A/1 as a\nplot(a.f(close))\n");
    let e = errors(&src, &libs);
    assert_eq!(e.len(), 1, "{e:?}");
    assert_eq!(e[0].0, 3);
    assert_eq!(e[0].1, "Circular import: a/A/1 -> b/B/1 -> a/A/1");
}

#[test]
fn a_library_may_import_an_older_version_of_itself() {
    let libs = HashMap::from([
        (
            LibraryPath::new("a", "A", 1),
            lib("A", "export f(float x) => x + 1\n"),
        ),
        (
            LibraryPath::new("a", "A", 2),
            lib(
                "A",
                "import a/A/1 as old\nexport f(float x) => old.f(x) * 10\n",
            ),
        ),
    ]);
    let src = format!("{HEAD}import a/A/2 as a\nplot(a.f(1))\n");
    let mut rt = Runtime::new(
        compile_with(&src, &libs).unwrap(),
        HostContext::default(),
        Limits::default(),
    );
    let out = rt.run_history(&bars()[..1]).unwrap();
    assert_eq!(out[0].plots[0].values[0], 20.0);
}

#[test]
fn errors_inside_a_library_point_at_the_import() {
    let libs = HashMap::from([(
        LibraryPath::new("a", "Bad", 1),
        lib("Bad", "export f(float x) =>\n    x + \"text\"\n"),
    )]);
    let src = format!("{HEAD}import a/Bad/1 as bad\nplot(bad.f(close))\n");
    let e = errors(&src, &libs);
    assert_eq!(e.len(), 1, "{e:?}");
    assert_eq!(e[0].0, 3);
    assert!(
        e[0].1.starts_with("In library 'a/Bad/1', line 4:"),
        "{}",
        e[0].1
    );
    // Syntax errors too.
    let libs = HashMap::from([(
        LibraryPath::new("a", "Bad", 1),
        lib("Bad", "export f(float x) => (x\n"),
    )]);
    let e = errors(&src, &libs);
    assert!(e[0].1.starts_with("In library 'a/Bad/1', line 3:"), "{e:?}");
    assert_eq!(e[0].0, 3);
}

#[test]
fn indicators_cannot_be_imported() {
    let libs = HashMap::from([(
        LibraryPath::new("a", "Ind", 1),
        HEAD.to_owned() + "plot(close)\n",
    )]);
    let src = format!("{HEAD}import a/Ind/1 as i\nplot(close)\n");
    assert_eq!(
        errors(&src, &libs),
        vec![(
            3,
            "'a/Ind/1' is not a library: it has no 'library()' declaration".to_owned()
        )]
    );
}

#[test]
fn runtime_errors_in_library_code_point_at_the_import() {
    let libs = HashMap::from([(
        LibraryPath::new("a", "Err", 1),
        lib(
            "Err",
            "export boom(float x) =>\n    a = array.new<float>(1)\n    a.get(5) + x\n",
        ),
    )]);
    let src = format!("{HEAD}import a/Err/1 as e\nplot(e.boom(close))\n");
    let mut rt = Runtime::new(
        compile_with(&src, &libs).unwrap(),
        HostContext::default(),
        Limits::default(),
    );
    let err = rt.run_history(&bars()).unwrap_err();
    let line = LineIndex::new(&src).line_col(&src, err.span.start).line;
    assert_eq!(line, 3, "{err:?}");
}

#[test]
fn library_demo_code_is_not_imported() {
    let src = format!("{HEAD}import alice/Geo/1 as g\nplot(g.mid(high, low))\n");
    let prog = compile_with(&src, &libs()).unwrap();
    assert_eq!(prog.info().plots.len(), 1);
    assert!(prog.info().inputs.is_empty());
    assert_eq!(prog.info().kind(), ScriptKind::Indicator);
}

#[test]
fn compiled_libraries_list_their_exports() {
    let src = &libs()[&LibraryPath::new("alice", "Geo", 1)];
    let prog = compile(src).unwrap();
    let info = prog.info();
    assert_eq!(info.kind(), ScriptKind::Library);
    let lib = info.library.as_ref().unwrap();
    assert_eq!(
        (lib.title.as_str(), lib.overlay, lib.dynamic_requests),
        ("Geo", true, true)
    );
    let names: Vec<(&str, ExportKind)> = lib
        .exports
        .iter()
        .map(|e| (e.name.as_str(), e.kind))
        .collect();
    assert_eq!(
        names,
        vec![
            ("LOOKBACK", ExportKind::Constant),
            ("Level", ExportKind::Type),
            ("Dir", ExportKind::Enum),
            ("mid", ExportKind::Function),
            ("dist", ExportKind::Method),
            ("trend", ExportKind::Function),
            ("midAvg", ExportKind::Function),
        ]
    );
    assert_eq!(lib.exports[3].signature, "mid(float a, float b)");
    assert_eq!(lib.exports[3].doc, "Midpoint of two prices.");
    // The demo input and plot belong to the library's own chart run.
    assert_eq!(info.inputs.len(), 1);
    assert_eq!(info.plots.len(), 1);
}

#[test]
fn export_rules() {
    let cases: &[(&str, &str)] = &[
        (
            "export f(x) => x\n",
            "Exported functions must declare the type of every parameter; 'x' has none",
        ),
        (
            "export f(const int x) => x\n",
            "Parameters of exported functions can only be 'simple' or 'series'",
        ),
        (
            "export f(float x) => x + input.int(3)\n",
            "Library functions cannot use inputs ('input.int'); pass the value as a parameter",
        ),
        (
            "export int LIMIT = 3\nexport g(float x) => x\n",
            "Exported variables must be constants of type int, float, bool, color or string, e.g. 'export const int LIMIT = 14'",
        ),
        (
            "f(float x) => x\n",
            "A library must export at least one function, method, type, enum or constant",
        ),
        (
            "export f(float x) => x * nope\n",
            "Undeclared identifier 'nope'",
        ),
    ];
    for (body, want) in cases {
        let d = compile(&lib("L", body)).expect_err(body);
        assert!(d.iter().any(|d| d.message == *want), "{body}: {d:?}");
    }
    // Bad titles.
    let d = compile("//@version=6\nlibrary(\"My lib\")\nexport f(float x) => x\n").unwrap_err();
    assert!(d[0].message.contains("is not valid"), "{d:?}");
    // `export` outside libraries.
    let d = compile(&format!("{HEAD}export f(float x) => x\nplot(f(close))\n")).unwrap_err();
    assert_eq!(d[0].message, "'export' is only allowed in libraries");
    // A simple-only parameter use works when the parameter is unqualified.
    compile(&lib(
        "L",
        "export f(float src, int len) => ta.sma(src, len)\n",
    ))
    .unwrap();
}

#[test]
fn imports_are_listed_for_hosts() {
    let src = fs::read_to_string(dir("libraries").join("import_versions.pine")).unwrap();
    let im = imports(&src);
    let paths: Vec<String> = im
        .iter()
        .map(|i| format!("{} as {}", i.path, i.alias))
        .collect();
    assert_eq!(paths, vec!["alice/Geo/1 as v1", "alice/Geo/2 as v2"]);
}
