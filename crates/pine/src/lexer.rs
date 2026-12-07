//! Indentation-aware lexer for Pine Script v6.
//!
//! Layout rules (from the Pine user manual, "Script structure" / "Line wrapping"):
//!
//! - A local block is indented by 4 spaces or 1 tab per level (a tab advances
//!   to the next multiple of 4 columns).
//! - A line indented by a number of columns that is **not** a multiple of 4
//!   continues the previous line.
//! - Inside `(...)` or `[...]` a line also continues the previous one when it is
//!   indented deeper than the current block or starts with a closing bracket,
//!   so the common "one argument per line" style works with any indentation.
//! - Blank lines and comment-only lines are ignored for layout.
//!
//! The lexer turns this into `Newline`, `Indent` and `Dedent` tokens so the
//! parser never looks at whitespace.

use crate::ast::Annotation;
use crate::{Diagnostic, Span};

/// Token kinds produced by [`lex`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenKind {
    /// Identifier (also contextual keywords such as `type`, `method`, `to`, `in`, `series`).
    Ident,
    /// Integer literal.
    Int,
    /// Float literal.
    Float,
    /// String literal (single or double quotes).
    Str,
    /// Colour literal `#RRGGBB` / `#RRGGBBAA`.
    Color,
    /// `and`
    And,
    /// `or`
    Or,
    /// `not`
    Not,
    /// `if`
    If,
    /// `else`
    Else,
    /// `switch`
    Switch,
    /// `for`
    For,
    /// `while`
    While,
    /// `break`
    Break,
    /// `continue`
    Continue,
    /// `var`
    Var,
    /// `varip`
    Varip,
    /// `true`
    True,
    /// `false`
    False,
    /// `+`
    Plus,
    /// `-`
    Minus,
    /// `*`
    Star,
    /// `/`
    Slash,
    /// `%`
    Percent,
    /// `=`
    Assign,
    /// `:=`
    ColonAssign,
    /// `+=`
    PlusAssign,
    /// `-=`
    MinusAssign,
    /// `*=`
    StarAssign,
    /// `/=`
    SlashAssign,
    /// `%=`
    PercentAssign,
    /// `==`
    EqEq,
    /// `!=`
    NotEq,
    /// `<`
    Lt,
    /// `>`
    Gt,
    /// `<=`
    Le,
    /// `>=`
    Ge,
    /// `?`
    Question,
    /// `:`
    Colon,
    /// `,`
    Comma,
    /// `.`
    Dot,
    /// `=>`
    FatArrow,
    /// `(`
    LParen,
    /// `)`
    RParen,
    /// `[`
    LBracket,
    /// `]`
    RBracket,
    /// End of a logical line.
    Newline,
    /// Start of a deeper block.
    Indent,
    /// End of a block.
    Dedent,
    /// End of input (always the last token).
    Eof,
}

impl TokenKind {
    /// Human-readable description, used in diagnostics.
    pub fn describe(self) -> &'static str {
        use TokenKind::*;
        match self {
            Ident => "identifier",
            Int => "integer literal",
            Float => "float literal",
            Str => "string literal",
            Color => "color literal",
            And => "`and`",
            Or => "`or`",
            Not => "`not`",
            If => "`if`",
            Else => "`else`",
            Switch => "`switch`",
            For => "`for`",
            While => "`while`",
            Break => "`break`",
            Continue => "`continue`",
            Var => "`var`",
            Varip => "`varip`",
            True => "`true`",
            False => "`false`",
            Plus => "`+`",
            Minus => "`-`",
            Star => "`*`",
            Slash => "`/`",
            Percent => "`%`",
            Assign => "`=`",
            ColonAssign => "`:=`",
            PlusAssign => "`+=`",
            MinusAssign => "`-=`",
            StarAssign => "`*=`",
            SlashAssign => "`/=`",
            PercentAssign => "`%=`",
            EqEq => "`==`",
            NotEq => "`!=`",
            Lt => "`<`",
            Gt => "`>`",
            Le => "`<=`",
            Ge => "`>=`",
            Question => "`?`",
            Colon => "`:`",
            Comma => "`,`",
            Dot => "`.`",
            FatArrow => "`=>`",
            LParen => "`(`",
            RParen => "`)`",
            LBracket => "`[`",
            RBracket => "`]`",
            Newline => "end of line",
            Indent => "indentation",
            Dedent => "end of block",
            Eof => "end of file",
        }
    }

    /// `true` for `Newline`, `Indent`, `Dedent` and `Eof`.
    pub fn is_layout(self) -> bool {
        matches!(
            self,
            TokenKind::Newline | TokenKind::Indent | TokenKind::Dedent | TokenKind::Eof
        )
    }
}

/// A token and its source span.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    /// Kind of token.
    pub kind: TokenKind,
    /// Source span (empty for `Newline`, `Dedent` and `Eof`).
    pub span: Span,
}

/// Output of [`lex`].
#[derive(Clone, Debug, Default)]
pub struct LexOutput {
    /// Tokens, always ending with [`TokenKind::Eof`].
    pub tokens: Vec<Token>,
    /// `//@` annotations, in source order.
    pub annotations: Vec<Annotation>,
    /// Lexical errors.
    pub diagnostics: Vec<Diagnostic>,
}

/// Splits `src` into tokens. Never fails: problems are reported as diagnostics.
pub fn lex(src: &str) -> LexOutput {
    Lexer {
        src,
        pos: 0,
        out: LexOutput::default(),
        open: Vec::new(),
        level: 0,
        started: false,
        last_end: 0,
    }
    .run()
}

fn keyword(word: &str) -> Option<TokenKind> {
    use TokenKind::*;
    Some(match word {
        "and" => And,
        "or" => Or,
        "not" => Not,
        "if" => If,
        "else" => Else,
        "switch" => Switch,
        "for" => For,
        "while" => While,
        "break" => Break,
        "continue" => Continue,
        "var" => Var,
        "varip" => Varip,
        "true" => True,
        "false" => False,
        _ => return None,
    })
}

fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}

fn is_ident_continue(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

struct Lexer<'s> {
    src: &'s str,
    pos: usize,
    out: LexOutput,
    /// Open brackets (`LParen` / `LBracket`).
    open: Vec<TokenKind>,
    /// Current block level (indent width / 4).
    level: usize,
    /// A non-blank line has been seen.
    started: bool,
    /// End of the last non-layout token.
    last_end: usize,
}

impl Lexer<'_> {
    fn byte(&self, i: usize) -> Option<u8> {
        self.src.as_bytes().get(i).copied()
    }

    fn peek(&self) -> Option<u8> {
        self.byte(self.pos)
    }

    fn peek_char(&self) -> Option<char> {
        self.src.get(self.pos..).and_then(|s| s.chars().next())
    }

    fn push(&mut self, kind: TokenKind, start: usize, end: usize) {
        self.out.tokens.push(Token {
            kind,
            span: Span::new(start, end),
        });
        if !kind.is_layout() {
            self.last_end = end;
        }
        match kind {
            TokenKind::LParen | TokenKind::LBracket => self.open.push(kind),
            TokenKind::RParen | TokenKind::RBracket => {
                let want = if kind == TokenKind::RParen {
                    TokenKind::LParen
                } else {
                    TokenKind::LBracket
                };
                if let Some(i) = self.open.iter().rposition(|k| *k == want) {
                    self.open.truncate(i);
                }
            }
            _ => {}
        }
    }

    fn error(&mut self, start: usize, end: usize, message: impl Into<String>) {
        self.out.diagnostics.push(Diagnostic {
            span: Span::new(start, end),
            message: message.into(),
        });
    }

    fn run(mut self) -> LexOutput {
        if self.src.starts_with('\u{feff}') {
            self.pos = '\u{feff}'.len_utf8();
        }
        let mut line_start = true;
        while let Some(b) = self.peek() {
            if line_start {
                line_start = false;
                self.indentation();
                continue;
            }
            match b {
                b'\n' => {
                    self.pos += 1;
                    line_start = true;
                }
                b' ' | b'\t' | b'\r' => self.pos += 1,
                b'/' if self.byte(self.pos + 1) == Some(b'/') => self.comment(),
                b'"' | b'\'' => self.string(b),
                b'#' => self.color(),
                b'0'..=b'9' => self.number(),
                b'.' if self.byte(self.pos + 1).is_some_and(|c| c.is_ascii_digit()) => {
                    self.number()
                }
                _ if self.peek_char().is_some_and(is_ident_start) => self.ident(),
                _ => self.operator(),
            }
        }
        if self.started {
            self.push(TokenKind::Newline, self.last_end, self.last_end);
        }
        let end = self.src.len();
        for _ in 0..self.level {
            self.push(TokenKind::Dedent, end, end);
        }
        self.push(TokenKind::Eof, end, end);
        self.out
    }

    /// Handles the start of a physical line: measures indentation and emits
    /// `Newline` / `Indent` / `Dedent` unless the line is blank or continues
    /// the previous one.
    fn indentation(&mut self) {
        let start = self.pos;
        let mut width = 0usize;
        while let Some(b) = self.peek() {
            match b {
                b' ' => width += 1,
                b'\t' => width = (width / 4 + 1) * 4,
                _ => break,
            }
            self.pos += 1;
        }
        let rest = &self.src[self.pos..];
        if rest.is_empty()
            || rest.starts_with('\n')
            || rest.starts_with("\r\n")
            || rest.starts_with("//")
        {
            return;
        }
        if self.started {
            let continues = !width.is_multiple_of(4)
                || (!self.open.is_empty()
                    && (width > self.level * 4 || matches!(self.peek(), Some(b')' | b']'))));
            if continues {
                return;
            }
            // An unclosed bracket ends at a line that starts a new statement;
            // the parser reports the missing bracket.
            self.open.clear();
            self.push(TokenKind::Newline, self.last_end, self.last_end);
        }
        self.started = true;
        let level = width / 4;
        if level > self.level {
            for _ in self.level..level {
                self.push(TokenKind::Indent, start, self.pos);
            }
        } else {
            for _ in level..self.level {
                self.push(TokenKind::Dedent, self.pos, self.pos);
            }
        }
        self.level = level;
    }

    fn comment(&mut self) {
        let start = self.pos;
        let end = self.src[start..]
            .find('\n')
            .map_or(self.src.len(), |i| start + i);
        let text = self.src[start + 2..end].trim_end_matches('\r');
        if let Some(rest) = text.strip_prefix('@') {
            let name_len = rest
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                .count();
            if name_len > 0 {
                let after = &rest[name_len..];
                let value = after.strip_prefix('=').unwrap_or(after).trim();
                self.out.annotations.push(Annotation {
                    name: rest[..name_len].to_owned(),
                    value: value.to_owned(),
                    span: Span::new(start, start + 2 + text.len()),
                });
            }
        }
        self.pos = end;
    }

    fn string(&mut self, quote: u8) {
        let start = self.pos;
        self.pos += 1;
        loop {
            match self.peek() {
                None | Some(b'\n') => {
                    self.error(start, self.pos, "unterminated string literal");
                    break;
                }
                Some(b'\r') if self.byte(self.pos + 1) == Some(b'\n') => {
                    self.error(start, self.pos, "unterminated string literal");
                    break;
                }
                Some(b'\\') => {
                    self.pos += 1;
                    // Escaped byte; continuation bytes of a multi-byte char are
                    // skipped by the default arm, so this never splits a char badly.
                    if !matches!(self.peek(), None | Some(b'\n' | b'\r')) {
                        self.pos += 1;
                    }
                }
                Some(c) if c == quote => {
                    self.pos += 1;
                    break;
                }
                Some(_) => self.pos += 1,
            }
        }
        self.push(TokenKind::Str, start, self.pos);
    }

    fn color(&mut self) {
        let start = self.pos;
        self.pos += 1;
        while self.peek().is_some_and(|b| b.is_ascii_alphanumeric()) {
            self.pos += 1;
        }
        let digits = &self.src[start + 1..self.pos];
        if !matches!(digits.len(), 6 | 8) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            self.error(
                start,
                self.pos,
                "invalid color literal: expected `#RRGGBB` or `#RRGGBBAA`",
            );
        }
        self.push(TokenKind::Color, start, self.pos);
    }

    fn digits(&mut self) {
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.pos += 1;
        }
    }

    fn number(&mut self) {
        let start = self.pos;
        let mut float = false;
        self.digits();
        if self.peek() == Some(b'.') {
            let next = self.byte(self.pos + 1);
            if next.is_some_and(|b| b.is_ascii_digit()) {
                float = true;
                self.pos += 1;
                self.digits();
            } else if !self.src[self.pos + 1..]
                .chars()
                .next()
                .is_some_and(is_ident_start)
            {
                // `1.` is a float; `1.foo` is `1` followed by a member access.
                float = true;
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let save = self.pos;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if self.peek().is_some_and(|b| b.is_ascii_digit()) {
                float = true;
                self.digits();
            } else {
                self.pos = save;
            }
        }
        if self.peek_char().is_some_and(is_ident_continue) {
            while let Some(c) = self.peek_char().filter(|c| is_ident_continue(*c)) {
                self.pos += c.len_utf8();
            }
            self.error(start, self.pos, "invalid numeric literal");
        }
        let kind = if float {
            TokenKind::Float
        } else {
            TokenKind::Int
        };
        self.push(kind, start, self.pos);
    }

    fn ident(&mut self) {
        let start = self.pos;
        while let Some(c) = self.peek_char().filter(|c| is_ident_continue(*c)) {
            self.pos += c.len_utf8();
        }
        let kind = keyword(&self.src[start..self.pos]).unwrap_or(TokenKind::Ident);
        self.push(kind, start, self.pos);
    }

    fn operator(&mut self) {
        use TokenKind::*;
        let start = self.pos;
        let next = self.byte(self.pos + 1);
        let eq = next == Some(b'=');
        let (kind, len) = match self.peek() {
            Some(b'+') if eq => (PlusAssign, 2),
            Some(b'+') => (Plus, 1),
            Some(b'-') if eq => (MinusAssign, 2),
            Some(b'-') => (Minus, 1),
            Some(b'*') if eq => (StarAssign, 2),
            Some(b'*') => (Star, 1),
            Some(b'/') if eq => (SlashAssign, 2),
            Some(b'/') => (Slash, 1),
            Some(b'%') if eq => (PercentAssign, 2),
            Some(b'%') => (Percent, 1),
            Some(b'=') if eq => (EqEq, 2),
            Some(b'=') if next == Some(b'>') => (FatArrow, 2),
            Some(b'=') => (Assign, 1),
            Some(b'!') if eq => (NotEq, 2),
            Some(b'<') if eq => (Le, 2),
            Some(b'<') => (Lt, 1),
            Some(b'>') if eq => (Ge, 2),
            Some(b'>') => (Gt, 1),
            Some(b':') if eq => (ColonAssign, 2),
            Some(b':') => (Colon, 1),
            Some(b'?') => (Question, 1),
            Some(b',') => (Comma, 1),
            Some(b'.') => (Dot, 1),
            Some(b'(') => (LParen, 1),
            Some(b')') => (RParen, 1),
            Some(b'[') => (LBracket, 1),
            Some(b']') => (RBracket, 1),
            _ => {
                let c = self.peek_char().unwrap_or('\u{fffd}');
                self.pos += c.len_utf8().max(1);
                let message = if c == '!' {
                    "unexpected character `!`; use `not` for logical negation".to_owned()
                } else {
                    format!("unexpected character `{c}`")
                };
                self.error(start, self.pos, message);
                return;
            }
        };
        self.pos += len;
        self.push(kind, start, self.pos);
    }
}

/// The value of a string literal token (`raw` includes the quotes).
///
/// Supported escapes: `\n`, `\t`, `\\`, `\"`, `\'`. Any other backslash
/// sequence is kept verbatim (so regex patterns such as `"\d+"` survive).
pub(crate) fn string_value(raw: &str) -> String {
    let mut chars = raw.chars();
    let Some(quote) = chars.next() else {
        return String::new();
    };
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(c @ ('\\' | '"' | '\'')) => out.push(c),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            },
            c if c == quote => break,
            c => out.push(c),
        }
    }
    out
}

/// The value of a colour literal token as `0xRRGGBBAA` (0 if invalid).
pub(crate) fn color_value(raw: &str) -> u32 {
    let hex = raw.get(1..).unwrap_or("");
    match (hex.len(), u32::from_str_radix(hex, 16)) {
        (6, Ok(v)) => (v << 8) | 0xff,
        (8, Ok(v)) => v,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::TokenKind::*;
    use super::*;

    fn kinds(src: &str) -> Vec<TokenKind> {
        lex(src).tokens.iter().map(|t| t.kind).collect()
    }

    #[test]
    fn blocks_emit_indent_and_dedent() {
        assert_eq!(
            kinds("if a\n    b\nc"),
            [
                If, Ident, Newline, Indent, Ident, Newline, Dedent, Ident, Newline, Eof
            ]
        );
    }

    #[test]
    fn tabs_count_as_one_level() {
        assert_eq!(
            kinds("if a\n\tb\n"),
            [If, Ident, Newline, Indent, Ident, Newline, Dedent, Eof]
        );
    }

    #[test]
    fn non_multiple_of_four_continues_the_line() {
        assert_eq!(
            kinds("x = a +\n  b\ny = 1"),
            [
                Ident, Assign, Ident, Plus, Ident, Newline, Ident, Assign, Int, Newline, Eof
            ]
        );
    }

    #[test]
    fn brackets_allow_block_width_continuation() {
        assert_eq!(
            kinds("f(a,\n    b\n)\n"),
            [Ident, LParen, Ident, Comma, Ident, RParen, Newline, Eof]
        );
    }

    #[test]
    fn unclosed_bracket_ends_at_next_statement() {
        assert_eq!(
            kinds("f(a\nb = 1"),
            [
                Ident, LParen, Ident, Newline, Ident, Assign, Int, Newline, Eof
            ]
        );
    }

    #[test]
    fn crlf_blank_lines_and_comments_are_ignored() {
        assert_eq!(
            kinds("a = 1\r\n\r\n    // note\r\nb = 2\r\n"),
            [
                Ident, Assign, Int, Newline, Ident, Assign, Int, Newline, Eof
            ]
        );
    }

    #[test]
    fn annotations_are_collected() {
        let out = lex("//@version=6\n//@param len The length\n// plain\n");
        let got: Vec<_> = out
            .annotations
            .iter()
            .map(|a| (a.name.as_str(), a.value.as_str()))
            .collect();
        assert_eq!(got, [("version", "6"), ("param", "len The length")]);
    }

    #[test]
    fn numbers() {
        assert_eq!(
            kinds("1 1.5 .5 1. 1e3 2.5E-2 a.b"),
            [
                Int, Float, Float, Float, Float, Float, Ident, Dot, Ident, Newline, Eof
            ]
        );
        assert_eq!(kinds("1.abs"), [Int, Dot, Ident, Newline, Eof]);
    }

    #[test]
    fn literal_values() {
        assert_eq!(string_value(r#""a\n\"b\" \d""#), "a\n\"b\" \\d");
        assert_eq!(string_value(r"'it\'s'"), "it's");
        assert_eq!(color_value("#FF0000"), 0xff00_00ff);
        assert_eq!(color_value("#00ff0080"), 0x00ff_0080);
    }

    #[test]
    fn errors_are_reported() {
        let out = lex("\"abc\n#12345 2x $ !a");
        let messages: Vec<_> = out.diagnostics.iter().map(|d| d.message.as_str()).collect();
        assert_eq!(messages.len(), 5, "{messages:?}");
    }
}
