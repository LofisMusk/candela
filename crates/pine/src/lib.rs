//! Pine Script v6 compatible interpreter.
//!
//! This crate currently provides the front-end: an indentation-aware
//! [`lex`]er and a [`parse`]r producing a span-annotated [`ast`]. Type checking
//! and the runtime come next; see `crates/pine/AGENTS.md` for the design and
//! status.
//!
//! ```
//! let parsed = candela_pine::parse("//@version=6\nindicator(\"x\")\nplot(close)\n");
//! assert!(parsed.diagnostics.is_empty());
//! assert_eq!(parsed.script.version(), Some(6));
//! ```

#![forbid(unsafe_code)]

pub mod ast;
mod dump;
mod lexer;
mod parser;
mod span;

pub use dump::dump;
pub use lexer::{LexOutput, Token, TokenKind, lex};
pub use span::{Diagnostic, LineCol, LineIndex, Span};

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
