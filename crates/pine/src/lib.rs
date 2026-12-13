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
mod check;
mod dump;
mod ir;
mod lexer;
mod library;
mod output;
mod parser;
mod runtime;
mod span;
mod state;
mod stdlib;
pub mod strategy;
mod types;

pub use alert::{
    AlertConditionInfo, AlertEvent, AlertFreq, AlertPlaceholders, AlertPlotValue,
    format_alert_message,
};
pub use ast::ScriptKind;
pub use check::Program;
pub use dump::dump;
pub use lexer::{LexOutput, Token, TokenKind, lex};
pub use library::{BuiltinScript, builtin_script, builtin_scripts};
pub use output::{
    HostContext, InputInfo, InputKind, Limits, OutputKind, PlotInfo, PlotPoint, Prop, RuntimeError,
    ScriptInfo, ScriptOutput, SymInfo,
};
pub use runtime::{Clock, Runtime};
pub use span::{Diagnostic, LineCol, LineIndex, Span};
pub use strategy::{StrategyProps, StrategyReport};
pub use types::{Lit, QType, Qual, Ty};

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
            Ok(v) if v < 5 => diagnostics.push(Diagnostic {
                span: a.span,
                message: format!(
                    "Pine Script v{v} is not supported; convert the script to v6 \
                     (v5 scripts are accepted where their semantics match v6)"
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
pub fn compile(src: &str) -> Result<Program, Vec<Diagnostic>> {
    let parsed = parse(src);
    if !parsed.diagnostics.is_empty() {
        return Err(parsed.diagnostics);
    }
    match check::check(src, &parsed.script) {
        (Some(p), _) => Ok(p),
        (None, d) => Err(d),
    }
}
