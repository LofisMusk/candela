//! Pine Script v6 compatible interpreter.
//!
//! Pipeline: an indentation-aware [`lex`]er and a [`parse`]r producing a
//! span-annotated [`ast`]; [`compile`] type checks it and lowers it to a
//! [`Program`]; a [`Runtime`] executes the program bar by bar and returns a
//! [`ScriptOutput`] per bar update. See `crates/pine/AGENTS.md` for the design
//! and status.
//!
//! ```
//! let parsed = candela_pine::parse("//@version=6\nindicator(\"x\")\nplot(close)\n");
//! assert!(parsed.diagnostics.is_empty());
//! assert_eq!(parsed.script.version(), Some(6));
//! ```

#![forbid(unsafe_code)]

mod alert;
pub mod ast;
mod builtins;
mod builtins_ext;
mod check;
mod collections;

pub mod drawing;
mod dump;
mod hostfns;
mod ir;
mod lexer;
pub mod libraries;
mod library;
mod output;
mod parser;
mod request;
mod runtime;
mod span;
mod state;
mod state_ext;
mod stdlib;
pub mod strategy;
mod types;
mod upgrade;

pub use alert::{
    AlertConditionInfo, AlertEvent, AlertFreq, AlertPlaceholders, AlertPlotValue,
    format_alert_message,
};
pub use ast::ScriptKind;
pub use builtins_ext::{
    DISPLAY_ALL, DISPLAY_DATA_WINDOW, DISPLAY_PANE, DISPLAY_PINE_SCREENER, DISPLAY_PRICE_SCALE,
    DISPLAY_STATUS_LINE,
};
pub use check::Program;
pub use dump::dump;
pub use lexer::{LexOutput, Token, TokenKind, lex};
pub use libraries::{ImportRef, LibraryPath, LibraryResolver, NoLibraries, imports};
pub use library::{BuiltinScript, builtin_script, builtin_scripts};
pub use output::{
    ChartContext, ExportInfo, ExportKind, HostContext, InputInfo, InputKind, LibraryInfo, Limits,
    LogEvent, LogLevel, OutputKind, PlotInfo, PlotPoint, Prop, RuntimeError, ScriptInfo,
    ScriptOutput, SymInfo,
};
pub use request::{DataRequest, bar_close_time, request_key};
pub use runtime::{Clock, Runtime};
pub use span::{Diagnostic, LineCol, LineIndex, Span};
pub use strategy::{StrategyProps, StrategyReport};
pub use types::{Lit, QType, Qual, Ty};
pub use upgrade::{UpgradeNote, Upgraded, upgrade};

/// Result of [`parse`]: the AST (possibly partial) and all diagnostics.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parsed {
    /// The parsed script. Statements that failed to parse are left out.
    pub script: ast::Script,
    /// Lexer and parser errors, sorted by position.
    pub diagnostics: Vec<Diagnostic>,
}

/// Parses a Pine Script source. Never fails: errors are reported in
/// [`Parsed::diagnostics`] and parsing continues with the next line.
pub fn parse(src: &str) -> Parsed {
    if u32::try_from(src.len()).is_err() {
        return Parsed {
            script: ast::Script::default(),
            diagnostics: vec![Diagnostic {
                span: Span::default(),
                message: "script is too large".to_owned(),
            }],
        };
    }
    let lexed = lex(src);
    let mut parser = parser::Parser::new(src, lexed.tokens);
    let stmts = parser.parse_script();
    let mut diagnostics = lexed.diagnostics;
    diagnostics.append(&mut parser.diags);
    let script = ast::Script {
        annotations: lexed.annotations,
        stmts,
    };
    if let Some(a) = script.annotations.iter().find(|a| a.name == "version") {
        match a.value.parse::<u32>() {
            Ok(v) if v < 4 => diagnostics.push(Diagnostic {
                span: a.span,
                message: format!(
                    "Pine Script v{v} is not supported; convert the script to v4 or newer \
                     (v4 and v5 are upgraded to v6 automatically)"
                ),
            }),
            Ok(_) => {}
            Err(_) => diagnostics.push(Diagnostic {
                span: a.span,
                message: "invalid `//@version` annotation; expected e.g. `//@version=6`".to_owned(),
            }),
        }
    }
    diagnostics.sort_by_key(|d| (d.span.start, d.span.end));
    Parsed {
        script,
        diagnostics,
    }
}

/// What the script declares itself to be, from its first top-level
/// `indicator()`, `strategy()` or `library()` call. Works on scripts that do
/// not compile (editors, script lists); `None` if no declaration statement
/// parsed. Comments and `//@` annotations before the declaration are ignored,
/// and so are `strategy.*` calls.
///
/// ```
/// use candela_pine::{ScriptKind, script_kind};
/// let src = "//@version=6\n// a comment\nstrategy(\"s\")\nplot(nope)\n";
/// assert_eq!(script_kind(src), Some(ScriptKind::Strategy));
/// ```
pub fn script_kind(src: &str) -> Option<ScriptKind> {
    parse(src).script.kind()
}

/// Parses and type checks a script, returning every diagnostic (syntax
/// errors first; type errors are reported only for scripts that parse).
pub fn check(src: &str) -> Vec<Diagnostic> {
    match compile(src) {
        Ok(_) => Vec::new(),
        Err(d) => d,
    }
}

/// Parses, type checks and lowers a script to a runnable [`Program`].
///
/// Pine v4 and v5 scripts are first upgraded to v6 with [`upgrade`];
/// diagnostics, runtime errors and output spans then refer to the original
/// source. `import` statements fail; use [`compile_with`] for scripts that
/// import libraries.
pub fn compile(src: &str) -> Result<Program, Vec<Diagnostic>> {
    compile_with(src, &NoLibraries)
}

/// [`compile`] with the libraries the script imports, supplied by
/// `resolver` (see [`libraries`]). Libraries are loaded transitively; errors
/// inside a library are reported on the `import` statement that loaded it.
///
/// ```
/// use std::collections::HashMap;
/// use candela_pine::{LibraryPath, compile_with};
/// let lib = "//@version=6\nlibrary(\"Util\")\nexport twice(float x) => x * 2\n";
/// let libs = HashMap::from([(LibraryPath::new("alice", "Util", 1), lib.to_owned())]);
/// let src = "//@version=6\nindicator(\"x\")\nimport alice/Util/1 as u\nplot(u.twice(close))\n";
/// assert!(compile_with(src, &libs).is_ok());
/// ```
pub fn compile_with(src: &str, resolver: &dyn LibraryResolver) -> Result<Program, Vec<Diagnostic>> {
    match upgrade::declared_version(src) {
        Some((4 | 5, _)) => {}
        _ => return compile_v6_with(src, resolver),
    }
    let up = upgrade::upgrade_with(src, resolver)?;
    let mut prog = compile_v6_with(&up.source, resolver).map_err(|ds| {
        let mut ds: Vec<Diagnostic> = ds
            .into_iter()
            .map(|d| Diagnostic {
                span: up.map.span(d.span),
                message: d.message,
            })
            .collect();
        ds.sort_by_key(|d| (d.span.start, d.span.end));
        ds
    })?;
    for p in &mut prog.info.plots {
        p.span = up.map.span(p.span);
    }
    for a in &mut prog.info.alert_conditions {
        a.span = up.map.span(a.span);
    }
    prog.map = Some(up.map);
    Ok(prog)
}

/// [`compile_with`] without the v4/v5 upgrade.
pub(crate) fn compile_v6_with(
    src: &str,
    resolver: &dyn LibraryResolver,
) -> Result<Program, Vec<Diagnostic>> {
    let parsed = parse(src);
    if !parsed.diagnostics.is_empty() {
        return Err(parsed.diagnostics);
    }
    let libs = libraries::load(&parsed.script, src.len(), resolver)?;
    let virt;
    let checked_src = if libs.libs.is_empty() {
        src
    } else {
        virt = libs.virtual_source(src);
        &virt
    };
    match check::check(checked_src, src.len(), &parsed.script, &libs) {
        (Some(p), _) => Ok(p),
        (None, d) => Err(d),
    }
}
