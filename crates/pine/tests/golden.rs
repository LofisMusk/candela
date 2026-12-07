//! Parser golden tests: `tests/scripts/*.pine` → `tests/expected/*.ast`.
//!
//! Regenerate with `UPDATE_GOLDEN=1 cargo test -p candela-pine --test golden`
//! and review the diff. Scripts named `error_*` must produce diagnostics; all
//! others must parse cleanly.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};

fn scripts() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/scripts");
    let mut paths: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "pine"))
        .collect();
    paths.sort();
    paths
}

#[test]
fn golden_ast_dumps() {
    let expected_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/expected");
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    let mut failures = Vec::new();
    let scripts = scripts();
    assert!(!scripts.is_empty(), "no golden scripts found");
    for path in scripts {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let src = fs::read_to_string(&path).unwrap();
        let parsed = candela_pine::parse(&src);
        let is_error_case = name.starts_with("error_");
        if is_error_case && parsed.diagnostics.is_empty() {
            failures.push(format!("{name}: expected diagnostics, got none"));
        }
        if !is_error_case && !parsed.diagnostics.is_empty() {
            failures.push(format!(
                "{name}: unexpected diagnostics: {:?}",
                parsed.diagnostics
            ));
        }
        let actual = candela_pine::dump(&src, &parsed);
        let expected_path = expected_dir.join(format!("{name}.ast"));
        if update {
            fs::write(&expected_path, &actual).unwrap();
            continue;
        }
        match fs::read_to_string(&expected_path) {
            Ok(expected) if expected == actual => {}
            Ok(expected) => {
                let line = expected
                    .lines()
                    .zip(actual.lines())
                    .position(|(a, b)| a != b)
                    .unwrap_or_else(|| expected.lines().count().min(actual.lines().count()));
                failures.push(format!(
                    "{name}: AST dump differs from {} (first difference at line {}); \
                     run with UPDATE_GOLDEN=1 and review the diff",
                    expected_path.display(),
                    line + 1
                ));
            }
            Err(_) => failures.push(format!(
                "{name}: missing {}; run with UPDATE_GOLDEN=1",
                expected_path.display()
            )),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The editor parses on every keystroke, so every prefix of a script must
/// parse without panicking or looping.
#[test]
fn prefixes_never_panic() {
    for path in scripts() {
        let src = fs::read_to_string(&path).unwrap();
        for end in (0..=src.len())
            .filter(|i| src.is_char_boundary(*i))
            .step_by(3)
        {
            let _ = candela_pine::parse(&src[..end]);
        }
    }
}

#[test]
fn deep_nesting_is_an_error_not_a_crash() {
    for src in [
        format!("x = {}1", "(".repeat(5000)),
        format!("x = {}1", "-".repeat(5000)),
        format!("x = {}", "a ? b : ".repeat(5000) + "c"),
        format!(
            "x = array.new<{}float{}>()",
            "array<".repeat(500),
            ">".repeat(500)
        ),
    ] {
        let parsed = candela_pine::parse(&src);
        assert!(!parsed.diagnostics.is_empty());
    }
    let mut nested = String::new();
    for level in 0..400 {
        nested.push_str(&"    ".repeat(level));
        nested.push_str("if a\n");
    }
    assert!(!candela_pine::parse(&nested).diagnostics.is_empty());
}

#[test]
fn script_metadata() {
    let parsed = candela_pine::parse("//@version=6\nstrategy(\"s\")\n");
    assert_eq!(parsed.script.version(), Some(6));
    assert_eq!(
        parsed.script.kind(),
        Some(candela_pine::ast::ScriptKind::Strategy)
    );
}

#[test]
fn tabs_and_crlf() {
    let src = "//@version=6\r\nindicator(\"t\")\r\nif close > open\r\n\tx = 1\r\n\tif x > 0\r\n\t\tplot(x)\r\n";
    let parsed = candela_pine::parse(src);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.script.stmts.len(), 2);
}
