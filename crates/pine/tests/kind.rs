//! Declaration kind (`indicator` / `strategy` / `library`): `script_kind` on
//! source text and `ScriptInfo::kind` on compiled programs.
//!
//! The golden test lists the kind of every `tests/scripts/*.pine` in
//! `tests/expected/kinds.txt`; update it with `UPDATE_GOLDEN=1`.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use candela_pine::{ScriptKind, builtin_scripts, compile, script_kind};

const INDICATOR: Option<ScriptKind> = Some(ScriptKind::Indicator);
const STRATEGY: Option<ScriptKind> = Some(ScriptKind::Strategy);
const LIBRARY: Option<ScriptKind> = Some(ScriptKind::Library);

#[test]
fn every_script_kind_matches_the_golden() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut names: Vec<_> = fs::read_dir(root.join("scripts"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "pine"))
        .collect();
    names.sort();
    let mut actual = String::new();
    for path in &names {
        let src = fs::read_to_string(path).unwrap();
        let kind = script_kind(&src).map_or("none", ScriptKind::as_str);
        let name = path.file_stem().unwrap().to_string_lossy();
        writeln!(actual, "{name}: {kind}").unwrap();
    }
    let expected_path = root.join("expected/kinds.txt");
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        fs::write(&expected_path, &actual).unwrap();
        return;
    }
    let expected = fs::read_to_string(&expected_path).unwrap_or_default();
    assert_eq!(
        actual, expected,
        "kinds changed; review and run with UPDATE_GOLDEN=1"
    );
}

#[test]
fn kind_comes_from_the_declaration_call() {
    let cases: &[(&str, &str, Option<ScriptKind>)] = &[
        (
            "indicator",
            "//@version=6\nindicator(\"RSI\")\nplot(close)\n",
            INDICATOR,
        ),
        (
            "strategy",
            "//@version=6\nstrategy(\"MA cross\", overlay = true)\n",
            STRATEGY,
        ),
        (
            "library",
            "//@version=6\nlibrary(\"Helpers\")\nexport add(a, b) => a + b\n",
            LIBRARY,
        ),
        (
            "comments and annotations first",
            "// Copyright: us\n//@version=6\n//@description Breakout strategy\n\n// strategy settings below\nstrategy(\"B\")\n",
            STRATEGY,
        ),
        (
            "commented-out declaration",
            "//@version=6\n// strategy(\"old\")\nindicator(\"new\")\n",
            INDICATOR,
        ),
        (
            "declaration text in a string",
            "//@version=6\nindicator(\"strategy(\\\"x\\\")\")\nplot(close)\n",
            INDICATOR,
        ),
        (
            "strategy.* calls in an indicator",
            "//@version=6\nindicator(\"y\")\nstrategy.entry(\"L\", strategy.long)\n",
            INDICATOR,
        ),
        (
            "spaces, blank lines and CRLF",
            "//@version=6\r\n  \r\n\r\nstrategy ( \"spaced\" )\r\n",
            STRATEGY,
        ),
        (
            "no //@version header",
            "indicator(\"bare\")\nplot(close)\n",
            INDICATOR,
        ),
        (
            "wrapped arguments",
            "//@version=6\nstrategy(\"w\",\n     overlay = true,\n     initial_capital = 1000)\n",
            STRATEGY,
        ),
        ("no declaration", "//@version=6\nplot(close)\n", None),
        ("empty", "", None),
        ("only comments", "//@version=6\n// nothing here\n", None),
    ];
    for (name, src, want) in cases {
        assert_eq!(script_kind(src), *want, "{name}");
    }
}

#[test]
fn kind_survives_errors_elsewhere() {
    // Type error after the declaration.
    let src = "//@version=6\nstrategy(\"s\")\nplot(nope)\n";
    assert!(compile(src).is_err());
    assert_eq!(script_kind(src), STRATEGY);
    // Syntax error after the declaration.
    let src = "//@version=6\nstrategy(\"s\")\nx = (1 +\nplot(close)\n";
    assert!(compile(src).is_err());
    assert_eq!(script_kind(src), STRATEGY);
    // Libraries compile; with an error, their kind is still known.
    let src = "//@version=6\nlibrary(\"L\")\nexport f() => 1\n";
    assert_eq!(
        compile(src).unwrap().info().kind(),
        candela_pine::ScriptKind::Library
    );
    let src = "//@version=6\nlibrary(\"L\")\nexport f() => nope\n";
    assert!(compile(src).is_err());
    assert_eq!(script_kind(src), LIBRARY);
}

#[test]
fn compiled_info_reports_the_kind() {
    let ind = compile("//@version=6\n// header\nindicator(\"i\")\nplot(close)\n").unwrap();
    assert_eq!(ind.info().kind(), ScriptKind::Indicator);
    let strat = compile(
        "//@version=6\n// header\nstrategy(\"s\")\nif close > open\n    strategy.entry(\"L\", strategy.long)\n",
    )
    .unwrap();
    assert_eq!(strat.info().kind(), ScriptKind::Strategy);
}

#[test]
fn builtin_library_kinds_match_their_category() {
    for s in builtin_scripts() {
        let want = if s.category == "Strategies" {
            ScriptKind::Strategy
        } else {
            ScriptKind::Indicator
        };
        assert_eq!(script_kind(s.source), Some(want), "{}", s.id);
        let program = compile(s.source).unwrap();
        assert_eq!(program.info().kind(), want, "{}", s.id);
    }
}

#[test]
fn names_match_the_declaration_functions() {
    assert_eq!(ScriptKind::Indicator.as_str(), "indicator");
    assert_eq!(ScriptKind::Strategy.as_str(), "strategy");
    assert_eq!(ScriptKind::Library.as_str(), "library");
}
