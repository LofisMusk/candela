//! Recursive-descent parser producing the AST in [`crate::ast`].
//!
//! Error recovery works per line: when a statement fails, the parser reports
//! one diagnostic, skips to the end of the logical line (and any block that
//! belongs to it) and carries on, so one file can report several errors.

use crate::ast::*;
use crate::lexer::{Token, TokenKind as K, color_value, string_value};
use crate::{Diagnostic, Span};

/// Maximum nesting of expressions and blocks. Keeps recursion bounded for the
/// small WASM stack.
const MAX_DEPTH: u32 = 128;
/// Maximum nesting of type arguments (`array<array<...>>`).
const MAX_TYPE_DEPTH: u32 = 16;

/// `None` means an error was already reported.
type P<T> = Option<T>;

pub(crate) struct Parser<'s> {
    src: &'s str,
    /// Invariant: non-empty and ends with `Eof` (guaranteed by the lexer).
    toks: Vec<Token>,
    pos: usize,
    last_end: u32,
    depth: u32,
    too_deep: bool,
    pub(crate) diags: Vec<Diagnostic>,
}

fn assign_op(k: K) -> Option<AssignOp> {
    Some(match k {
        K::ColonAssign => AssignOp::Reassign,
        K::PlusAssign => AssignOp::Add,
        K::MinusAssign => AssignOp::Sub,
        K::StarAssign => AssignOp::Mul,
        K::SlashAssign => AssignOp::Div,
        K::PercentAssign => AssignOp::Rem,
        _ => return None,
    })
}

/// Binary operators with their precedence (higher binds tighter), following
/// the operator precedence table of the Pine user manual.
fn binary_op(k: K) -> Option<(BinaryOp, u8)> {
    Some(match k {
        K::Or => (BinaryOp::Or, 1),
        K::And => (BinaryOp::And, 2),
        K::EqEq => (BinaryOp::Eq, 3),
        K::NotEq => (BinaryOp::Ne, 3),
        K::Lt => (BinaryOp::Lt, 4),
        K::Le => (BinaryOp::Le, 4),
        K::Gt => (BinaryOp::Gt, 4),
        K::Ge => (BinaryOp::Ge, 4),
        K::Plus => (BinaryOp::Add, 5),
        K::Minus => (BinaryOp::Sub, 5),
        K::Star => (BinaryOp::Mul, 6),
        K::Slash => (BinaryOp::Div, 6),
        K::Percent => (BinaryOp::Rem, 6),
        _ => return None,
    })
}

fn is_callee(e: &Expr) -> bool {
    matches!(e.kind, ExprKind::Ident(_) | ExprKind::Field { .. })
}

fn stmt(kind: StmtKind, span: Span) -> Stmt {
    Stmt { kind, span }
}

fn block_of(stmts: Vec<Stmt>, fallback: u32) -> Block {
    let span = match (stmts.first(), stmts.last()) {
        (Some(a), Some(b)) => a.span.to(b.span),
        _ => Span::empty(fallback),
    };
    Block { stmts, span }
}

impl<'s> Parser<'s> {
    pub(crate) fn new(src: &'s str, toks: Vec<Token>) -> Self {
        Self {
            src,
            toks,
            pos: 0,
            last_end: 0,
            depth: 0,
            too_deep: false,
            diags: Vec::new(),
        }
    }

    // ----- token helpers -------------------------------------------------

    fn tok(&self, i: usize) -> Token {
        self.toks[i.min(self.toks.len() - 1)]
    }

    fn peek(&self) -> Token {
        self.tok(self.pos)
    }

    fn nth(&self, n: usize) -> Token {
        self.tok(self.pos + n)
    }

    fn kind(&self) -> K {
        self.peek().kind
    }

    fn at(&self, k: K) -> bool {
        self.kind() == k
    }

    fn prev_kind(&self) -> Option<K> {
        self.pos.checked_sub(1).map(|i| self.tok(i).kind)
    }

    fn text(&self, t: Token) -> &'s str {
        self.src
            .get(t.span.start as usize..t.span.end as usize)
            .unwrap_or("")
    }

    fn is_word(&self, t: Token, word: &str) -> bool {
        t.kind == K::Ident && self.text(t) == word
    }

    fn at_word(&self, word: &str) -> bool {
        self.is_word(self.peek(), word)
    }

    fn bump(&mut self) -> Token {
        let t = self.peek();
        if t.kind != K::Eof {
            self.pos += 1;
        }
        if !t.kind.is_layout() {
            self.last_end = t.span.end;
        }
        t
    }

    fn eat(&mut self, k: K) -> Option<Token> {
        self.at(k).then(|| self.bump())
    }

    fn found(&self) -> String {
        let t = self.peek();
        match t.kind {
            K::Ident => format!("`{}`", self.text(t)),
            K::Int | K::Float | K::Color => format!("{} `{}`", t.kind.describe(), self.text(t)),
            k => k.describe().to_owned(),
        }
    }

    fn error(&mut self, span: Span, message: impl Into<String>) {
        self.diags.push(Diagnostic {
            span,
            message: message.into(),
        });
    }

    fn error_here(&mut self, message: impl Into<String>) {
        let span = self.peek().span;
        self.error(span, message);
    }

    fn expect(&mut self, k: K, what: &str) -> P<Token> {
        if self.at(k) {
            return Some(self.bump());
        }
        self.error_here(format!("expected {what}, found {}", self.found()));
        None
    }

    fn expect_word(&mut self, word: &str) -> P<Token> {
        if self.at_word(word) {
            return Some(self.bump());
        }
        self.error_here(format!("expected `{word}`, found {}", self.found()));
        None
    }

    fn ident(&mut self, what: &str) -> P<Ident> {
        let t = self.expect(K::Ident, what)?;
        Some(Ident {
            name: self.text(t).to_owned(),
            span: t.span,
        })
    }

    fn span_from(&self, start: u32) -> Span {
        Span {
            start,
            end: self.last_end.max(start),
        }
    }

    fn enter(&mut self) -> bool {
        if self.depth >= MAX_DEPTH {
            if !self.too_deep {
                self.too_deep = true;
                self.error_here("code is nested too deeply");
            }
            return false;
        }
        self.depth += 1;
        true
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    // ----- recovery and layout -------------------------------------------

    /// Skips the rest of the current logical line, plus any indented block
    /// (and `else` branches) that belong to it.
    fn recover(&mut self) {
        let mut depth = 0usize;
        loop {
            match self.kind() {
                K::Eof => return,
                K::Newline => {
                    self.bump();
                    if depth == 0 && !self.at(K::Indent) {
                        return;
                    }
                }
                K::Indent => {
                    self.bump();
                    depth += 1;
                }
                K::Dedent => {
                    if depth == 0 {
                        return;
                    }
                    self.bump();
                    depth -= 1;
                    if depth == 0 && !self.at(K::Else) {
                        return;
                    }
                }
                _ => {
                    self.bump();
                }
            }
        }
    }

    /// Consumes the end of a logical line after an item.
    fn end_line(&mut self) {
        if matches!(self.prev_kind(), Some(K::Dedent | K::Newline)) {
            return;
        }
        match self.kind() {
            K::Newline => {
                self.bump();
            }
            K::Eof | K::Dedent => {}
            _ => {
                self.error_here(format!("expected end of line, found {}", self.found()));
                self.recover();
            }
        }
    }

    /// Parses the whole token stream.
    pub(crate) fn parse_script(&mut self) -> Vec<Stmt> {
        let mut stmts = Vec::new();
        loop {
            match self.kind() {
                K::Eof => break,
                K::Newline | K::Dedent => {
                    self.bump();
                }
                K::Indent => {
                    self.error_here("unexpected indentation");
                    self.recover();
                }
                _ => match self.parse_line() {
                    Some(mut line) => {
                        stmts.append(&mut line);
                        self.end_line();
                    }
                    None => self.recover(),
                },
            }
        }
        stmts
    }

    /// Parses `Newline Indent item* Dedent`, one item per line.
    fn parse_items<T>(&mut self, what: &str, mut item: impl FnMut(&mut Self) -> P<T>) -> P<Vec<T>> {
        self.expect(K::Newline, "end of line")?;
        let mut items = Vec::new();
        if !self.at(K::Indent) {
            self.error_here(format!("expected an indented block of {what}"));
            return Some(items);
        }
        self.bump();
        loop {
            match self.kind() {
                K::Eof => break,
                K::Dedent => {
                    self.bump();
                    break;
                }
                K::Newline => {
                    self.bump();
                }
                K::Indent => {
                    self.error_here("unexpected indentation");
                    self.recover();
                }
                _ => match item(self) {
                    Some(it) => {
                        items.push(it);
                        self.end_line();
                    }
                    None => self.recover(),
                },
            }
        }
        Some(items)
    }

    fn parse_block(&mut self) -> P<Block> {
        let lines = self.parse_items("statements", Self::parse_line)?;
        Some(block_of(
            lines.into_iter().flatten().collect(),
            self.last_end,
        ))
    }

    /// A body after `=>`: an indented block, or statements on the same line.
    fn parse_body(&mut self) -> P<Block> {
        if self.at(K::Newline) {
            return self.parse_block();
        }
        let stmts = self.parse_line()?;
        Some(block_of(stmts, self.last_end))
    }

    /// One or more comma-separated statements on one line.
    fn parse_line(&mut self) -> P<Vec<Stmt>> {
        let mut stmts = vec![self.parse_stmt()?];
        while self.eat(K::Comma).is_some() {
            stmts.push(self.parse_stmt()?);
        }
        Some(stmts)
    }

    // ----- statements ----------------------------------------------------

    fn parse_stmt(&mut self) -> P<Stmt> {
        let t = self.peek();
        let start = t.span.start;
        match t.kind {
            K::Break | K::Continue => {
                self.bump();
                let kind = if t.kind == K::Break {
                    StmtKind::Break
                } else {
                    StmtKind::Continue
                };
                Some(stmt(kind, t.span))
            }
            K::Var | K::Varip => self.parse_var_decl(start, false),
            K::LBracket if self.is_tuple_decl() => self.parse_tuple_decl(start),
            K::Ident => {
                let next = self.nth(1);
                if self.is_word(t, "import") && next.kind == K::Ident {
                    return self.parse_import(start);
                }
                if self.is_word(t, "export") && matches!(next.kind, K::Ident | K::Var | K::Varip) {
                    self.bump();
                    return self.parse_exported(start);
                }
                if let Some(s) = self.parse_definition(start, false) {
                    return s;
                }
                if self.is_decl_head(self.pos) {
                    return self.parse_var_decl(start, false);
                }
                self.parse_expr_or_assign(start)
            }
            _ => self.parse_expr_or_assign(start),
        }
    }

    /// Parses a `method`, `type`, `enum` or function definition if one starts
    /// here. The outer `None` means "not a definition".
    fn parse_definition(&mut self, start: u32, export: bool) -> Option<P<Stmt>> {
        let t = self.peek();
        let next = self.nth(1);
        if next.kind != K::Ident && next.kind != K::LParen {
            return None;
        }
        if next.kind == K::Ident {
            if self.is_word(t, "method") {
                return Some(self.parse_fn_def(start, export, true));
            }
            if self.is_word(t, "type") {
                return Some(self.parse_type_def(start, export));
            }
            if self.is_word(t, "enum") {
                return Some(self.parse_enum_def(start, export));
            }
            return None;
        }
        self.is_fn_def(self.pos + 1)
            .then(|| self.parse_fn_def(start, export, false))
    }

    fn parse_exported(&mut self, start: u32) -> P<Stmt> {
        if let Some(s) = self.parse_definition(start, true) {
            return s;
        }
        if matches!(self.kind(), K::Var | K::Varip) || self.is_decl_head(self.pos) {
            return self.parse_var_decl(start, true);
        }
        self.error_here("expected a function, method, type, enum or constant after `export`");
        None
    }

    /// `[` ident, ... `]` `=`
    fn is_tuple_decl(&self) -> bool {
        let mut i = self.pos + 1;
        loop {
            match self.tok(i).kind {
                K::Ident | K::Comma => i += 1,
                K::RBracket => return self.tok(i + 1).kind == K::Assign,
                _ => return false,
            }
        }
    }

    /// `i` points at `(`; true if the matching `)` is followed by `=>`.
    fn is_fn_def(&self, mut i: usize) -> bool {
        let mut depth = 0usize;
        loop {
            match self.tok(i).kind {
                K::LParen | K::LBracket => depth += 1,
                K::RParen | K::RBracket => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return self.tok(i + 1).kind == K::FatArrow;
                    }
                }
                k if k.is_layout() => return false,
                _ => {}
            }
            i += 1;
        }
    }

    /// Scans a type starting at token `i`; returns the index after it.
    fn scan_type(&self, i: usize, depth: u32) -> Option<usize> {
        if depth > MAX_TYPE_DEPTH || self.tok(i).kind != K::Ident {
            return None;
        }
        let mut i = i + 1;
        while self.tok(i).kind == K::Dot && self.tok(i + 1).kind == K::Ident {
            i += 2;
        }
        if self.tok(i).kind == K::Lt {
            i = self.scan_type_args(i, depth + 1)?;
        }
        if self.tok(i).kind == K::LBracket && self.tok(i + 1).kind == K::RBracket {
            i += 2;
        }
        Some(i)
    }

    /// Scans `<type, ...>` starting at the `<` at index `i`.
    fn scan_type_args(&self, mut i: usize, depth: u32) -> Option<usize> {
        i += 1;
        loop {
            i = self.scan_type(i, depth)?;
            match self.tok(i).kind {
                K::Comma => i += 1,
                K::Gt => return Some(i + 1),
                _ => return None,
            }
        }
    }

    /// `[qualifier] [type] name =` starting at token `i`.
    fn is_decl_head(&self, i: usize) -> bool {
        let t = self.tok(i);
        if t.kind != K::Ident {
            return false;
        }
        let next = self.tok(i + 1);
        if next.kind == K::Assign {
            return true;
        }
        let mut j = i;
        if Qualifier::from_word(self.text(t)).is_some() && next.kind == K::Ident {
            if self.tok(i + 2).kind == K::Assign {
                return true;
            }
            j = i + 1;
        }
        matches!(self.scan_type(j, 0), Some(k)
            if self.tok(k).kind == K::Ident && self.tok(k + 1).kind == K::Assign)
    }

    fn parse_type(&mut self) -> P<TypeRef> {
        if !self.enter() {
            return None;
        }
        let ty = self.parse_type_inner();
        self.leave();
        ty
    }

    fn parse_type_inner(&mut self) -> P<TypeRef> {
        let first = self.ident("a type")?;
        let start = first.span.start;
        let mut path = vec![first];
        while self.at(K::Dot) && self.nth(1).kind == K::Ident {
            self.bump();
            path.push(self.ident("a type name")?);
        }
        let args = if self.at(K::Lt) {
            self.parse_type_args()?
        } else {
            Vec::new()
        };
        let array = self.at(K::LBracket) && self.nth(1).kind == K::RBracket;
        if array {
            self.bump();
            self.bump();
        }
        Some(TypeRef {
            path,
            args,
            array,
            span: self.span_from(start),
        })
    }

    fn parse_type_args(&mut self) -> P<Vec<TypeRef>> {
        self.expect(K::Lt, "`<`")?;
        let mut args = vec![self.parse_type()?];
        while self.eat(K::Comma).is_some() {
            args.push(self.parse_type()?);
        }
        self.expect(K::Gt, "`>` or `,`")?;
        Some(args)
    }

    /// `[qualifier] [type] name`
    fn parse_head(&mut self) -> P<(Option<Qualifier>, Option<TypeRef>, Ident)> {
        let mut qualifier = None;
        if self.at(K::Ident)
            && self.nth(1).kind == K::Ident
            && let Some(q) = Qualifier::from_word(self.text(self.peek()))
        {
            qualifier = Some(q);
            self.bump();
        }
        let ty = match self.scan_type(self.pos, 0) {
            Some(j) if self.tok(j).kind == K::Ident => Some(self.parse_type()?),
            _ => None,
        };
        let name = self.ident("a name")?;
        Some((qualifier, ty, name))
    }

    fn parse_var_decl(&mut self, start: u32, export: bool) -> P<Stmt> {
        let mode = match self.kind() {
            K::Var => Some(DeclMode::Var),
            K::Varip => Some(DeclMode::Varip),
            _ => None,
        };
        if mode.is_some() {
            self.bump();
        }
        let (qualifier, ty, name) = self.parse_head()?;
        self.expect(K::Assign, "`=`")?;
        let init = self.parse_rhs()?;
        let decl = VarDecl {
            export,
            mode,
            qualifier,
            ty,
            name,
            init,
        };
        Some(stmt(
            StmtKind::VarDecl(Box::new(decl)),
            self.span_from(start),
        ))
    }

    fn parse_tuple_decl(&mut self, start: u32) -> P<Stmt> {
        self.bump(); // `[`
        let mut names = vec![self.ident("a variable name")?];
        while self.eat(K::Comma).is_some() {
            names.push(self.ident("a variable name")?);
        }
        self.expect(K::RBracket, "`]` or `,`")?;
        self.expect(K::Assign, "`=`")?;
        let init = self.parse_rhs()?;
        Some(stmt(
            StmtKind::TupleDecl(Box::new(TupleDecl { names, init })),
            self.span_from(start),
        ))
    }

    fn parse_import(&mut self, start: u32) -> P<Stmt> {
        self.bump(); // `import`
        let path_start = self.peek().span.start;
        let mut path_end = path_start;
        while !matches!(self.kind(), K::Comma) && !self.kind().is_layout() && !self.at_word("as") {
            path_end = self.bump().span.end;
        }
        let path_span = Span {
            start: path_start,
            end: path_end,
        };
        let raw: String = self
            .src
            .get(path_start as usize..path_end as usize)
            .unwrap_or("")
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let parts: Vec<&str> = raw.split('/').collect();
        let parsed = match parts.as_slice() {
            [owner, library, version] if !owner.is_empty() && !library.is_empty() => version
                .parse::<u32>()
                .ok()
                .map(|v| (owner.to_string(), library.to_string(), v)),
            _ => None,
        };
        let Some((owner, library, version)) = parsed else {
            self.error(
                path_span,
                "expected a library path like `username/library/1`",
            );
            return None;
        };
        let alias = if self.at_word("as") {
            self.bump();
            Some(self.ident("an alias name")?)
        } else {
            None
        };
        let import = Import {
            owner,
            library,
            version,
            alias,
        };
        Some(stmt(
            StmtKind::Import(Box::new(import)),
            self.span_from(start),
        ))
    }

    fn parse_fn_def(&mut self, start: u32, export: bool, method: bool) -> P<Stmt> {
        if method {
            self.bump();
        }
        let name = self.ident("a function name")?;
        self.expect(K::LParen, "`(`")?;
        let mut params = Vec::new();
        if !self.at(K::RParen) {
            loop {
                params.push(self.parse_param()?);
                if self.eat(K::Comma).is_none() {
                    break;
                }
            }
        }
        self.expect(K::RParen, "`)` or `,`")?;
        self.expect(K::FatArrow, "`=>`")?;
        let body = self.parse_body()?;
        let def = FnDef {
            export,
            method,
            name,
            params,
            body,
        };
        Some(stmt(StmtKind::FnDef(Box::new(def)), self.span_from(start)))
    }

    fn parse_param(&mut self) -> P<Param> {
        let start = self.peek().span.start;
        let (qualifier, ty, name) = self.parse_head()?;
        let default = if self.eat(K::Assign).is_some() {
            Some(self.parse_expr()?)
        } else {
            None
        };
        Some(Param {
            qualifier,
            ty,
            name,
            default,
            span: self.span_from(start),
        })
    }

    fn parse_type_def(&mut self, start: u32, export: bool) -> P<Stmt> {
        self.bump(); // `type`
        let name = self.ident("a type name")?;
        let fields = self.parse_items("fields", Self::parse_field)?;
        let def = TypeDef {
            export,
            name,
            fields,
        };
        Some(stmt(
            StmtKind::TypeDef(Box::new(def)),
            self.span_from(start),
        ))
    }

    fn parse_field(&mut self) -> P<FieldDef> {
        let start = self.peek().span.start;
        let varip = self.eat(K::Varip).is_some();
        if !matches!(self.scan_type(self.pos, 0), Some(j) if self.tok(j).kind == K::Ident) {
            self.error_here(format!(
                "expected a field like `float price = 0.0`, found {}",
                self.found()
            ));
            return None;
        }
        let ty = self.parse_type()?;
        let name = self.ident("a field name")?;
        let default = if self.eat(K::Assign).is_some() {
            Some(self.parse_expr()?)
        } else {
            None
        };
        Some(FieldDef {
            varip,
            ty,
            name,
            default,
            span: self.span_from(start),
        })
    }

    fn parse_enum_def(&mut self, start: u32, export: bool) -> P<Stmt> {
        self.bump(); // `enum`
        let name = self.ident("an enum name")?;
        let variants = self.parse_items("enum fields", |p| {
            let start = p.peek().span.start;
            let name = p.ident("an enum field name")?;
            let title = if p.eat(K::Assign).is_some() {
                Some(p.parse_expr()?)
            } else {
                None
            };
            Some(EnumVariant {
                name,
                title,
                span: p.span_from(start),
            })
        })?;
        let def = EnumDef {
            export,
            name,
            variants,
        };
        Some(stmt(
            StmtKind::EnumDef(Box::new(def)),
            self.span_from(start),
        ))
    }

    fn parse_expr_or_assign(&mut self, start: u32) -> P<Stmt> {
        let target = self.parse_rhs()?;
        if let Some(op) = assign_op(self.kind()) {
            self.bump();
            if !is_callee(&target) {
                self.error(target.span, "only variables and fields can be assigned to");
            }
            let value = self.parse_rhs()?;
            let assign = Assign { target, op, value };
            return Some(stmt(
                StmtKind::Assign(Box::new(assign)),
                self.span_from(start),
            ));
        }
        if self.at(K::Assign) {
            self.error_here("`=` declares a new variable; use `:=` to assign to an existing one");
            return None;
        }
        Some(stmt(StmtKind::Expr(target), self.span_from(start)))
    }

    // ----- structured expressions ----------------------------------------

    /// An expression that may also be an `if`, `switch`, `for` or `while`
    /// (allowed at the start of a statement and after `=`, `:=` and `=>`).
    fn parse_rhs(&mut self) -> P<Expr> {
        if !self.enter() {
            return None;
        }
        let e = match self.kind() {
            K::If => self.parse_if(),
            K::Switch => self.parse_switch(),
            K::For => self.parse_for(),
            K::While => self.parse_while(),
            _ => self.parse_expr(),
        };
        self.leave();
        e
    }

    fn parse_if(&mut self) -> P<Expr> {
        let start = self.bump().span.start;
        let cond = self.parse_expr()?;
        let body = self.parse_block()?;
        let mut branches = vec![IfBranch { cond, body }];
        let mut else_body = None;
        while self.eat(K::Else).is_some() {
            if self.eat(K::If).is_some() {
                let cond = self.parse_expr()?;
                let body = self.parse_block()?;
                branches.push(IfBranch { cond, body });
            } else {
                else_body = Some(self.parse_block()?);
                break;
            }
        }
        Some(Expr::new(
            ExprKind::If {
                branches,
                else_body,
            },
            self.span_from(start),
        ))
    }

    fn parse_switch(&mut self) -> P<Expr> {
        let start = self.bump().span.start;
        let subject = if self.at(K::Newline) {
            None
        } else {
            Some(Box::new(self.parse_expr()?))
        };
        let arms = self.parse_items("switch cases", |p| {
            let start = p.peek().span.start;
            let pattern = if p.at(K::FatArrow) {
                None
            } else {
                Some(p.parse_expr()?)
            };
            p.expect(K::FatArrow, "`=>`")?;
            let body = p.parse_body()?;
            Some(SwitchArm {
                pattern,
                body,
                span: p.span_from(start),
            })
        })?;
        Some(Expr::new(
            ExprKind::Switch { subject, arms },
            self.span_from(start),
        ))
    }

    fn parse_for(&mut self) -> P<Expr> {
        let start = self.bump().span.start;
        if self.at(K::LBracket) || (self.at(K::Ident) && self.is_word(self.nth(1), "in")) {
            let pattern = if self.eat(K::LBracket).is_some() {
                let a = self.ident("a variable name")?;
                self.expect(K::Comma, "`,`")?;
                let b = self.ident("a variable name")?;
                self.expect(K::RBracket, "`]`")?;
                ForInPattern::Pair(a, b)
            } else {
                ForInPattern::Single(self.ident("a variable name")?)
            };
            self.expect_word("in")?;
            let iterable = Box::new(self.parse_expr()?);
            let body = self.parse_block()?;
            return Some(Expr::new(
                ExprKind::ForIn {
                    pattern,
                    iterable,
                    body,
                },
                self.span_from(start),
            ));
        }
        let var = self.ident("a loop variable")?;
        self.expect(K::Assign, "`=`")?;
        let from = Box::new(self.parse_expr()?);
        self.expect_word("to")?;
        let to = Box::new(self.parse_expr()?);
        let step = if self.at_word("by") {
            self.bump();
            Some(Box::new(self.parse_expr()?))
        } else {
            None
        };
        let body = self.parse_block()?;
        Some(Expr::new(
            ExprKind::For {
                var,
                from,
                to,
                step,
                body,
            },
            self.span_from(start),
        ))
    }

    fn parse_while(&mut self) -> P<Expr> {
        let start = self.bump().span.start;
        let cond = Box::new(self.parse_expr()?);
        let body = self.parse_block()?;
        Some(Expr::new(
            ExprKind::While { cond, body },
            self.span_from(start),
        ))
    }

    // ----- expressions ---------------------------------------------------

    fn parse_expr(&mut self) -> P<Expr> {
        if !self.enter() {
            return None;
        }
        let e = self.parse_ternary();
        self.leave();
        e
    }

    fn parse_ternary(&mut self) -> P<Expr> {
        let cond = self.parse_binary(1)?;
        if self.eat(K::Question).is_none() {
            return Some(cond);
        }
        let then = self.parse_expr()?;
        self.expect(K::Colon, "`:`")?;
        let otherwise = self.parse_expr()?;
        let span = cond.span.to(otherwise.span);
        Some(Expr::new(
            ExprKind::Ternary {
                cond: Box::new(cond),
                then: Box::new(then),
                otherwise: Box::new(otherwise),
            },
            span,
        ))
    }

    /// Precedence climbing; all binary operators are left-associative.
    fn parse_binary(&mut self, min: u8) -> P<Expr> {
        let mut lhs = self.parse_unary()?;
        while let Some((op, prec)) = binary_op(self.kind()) {
            if prec < min {
                break;
            }
            self.bump();
            let rhs = self.parse_binary(prec + 1)?;
            let span = lhs.span.to(rhs.span);
            lhs = Expr::new(
                ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            );
        }
        Some(lhs)
    }

    fn parse_unary(&mut self) -> P<Expr> {
        let op = match self.kind() {
            K::Minus => UnaryOp::Neg,
            K::Plus => UnaryOp::Plus,
            K::Not => UnaryOp::Not,
            _ => return self.parse_postfix(),
        };
        if !self.enter() {
            return None;
        }
        let start = self.bump().span.start;
        let operand = self.parse_unary();
        self.leave();
        let operand = operand?;
        let span = self.span_from(start);
        Some(Expr::new(
            ExprKind::Unary {
                op,
                operand: Box::new(operand),
            },
            span,
        ))
    }

    fn parse_postfix(&mut self) -> P<Expr> {
        let mut e = self.parse_primary()?;
        loop {
            let start = e.span.start;
            match self.kind() {
                K::Dot => {
                    self.bump();
                    let field = self.ident("a field or method name")?;
                    let span = e.span.to(field.span);
                    e = Expr::new(
                        ExprKind::Field {
                            base: Box::new(e),
                            field,
                        },
                        span,
                    );
                }
                K::LParen if is_callee(&e) => {
                    let args = self.parse_args()?;
                    e = Expr::new(
                        ExprKind::Call {
                            callee: Box::new(e),
                            type_args: Vec::new(),
                            args,
                        },
                        self.span_from(start),
                    );
                }
                K::Lt
                    if is_callee(&e)
                        && matches!(self.scan_type_args(self.pos, 0),
                            Some(j) if self.tok(j).kind == K::LParen) =>
                {
                    let type_args = self.parse_type_args()?;
                    let args = self.parse_args()?;
                    e = Expr::new(
                        ExprKind::Call {
                            callee: Box::new(e),
                            type_args,
                            args,
                        },
                        self.span_from(start),
                    );
                }
                K::LBracket => {
                    self.bump();
                    let offset = self.parse_expr()?;
                    self.expect(K::RBracket, "`]`")?;
                    e = Expr::new(
                        ExprKind::Index {
                            base: Box::new(e),
                            offset: Box::new(offset),
                        },
                        self.span_from(start),
                    );
                }
                _ => return Some(e),
            }
        }
    }

    fn parse_args(&mut self) -> P<Vec<Arg>> {
        self.expect(K::LParen, "`(`")?;
        let mut args = Vec::new();
        if !self.at(K::RParen) {
            loop {
                let start = self.peek().span.start;
                let name = if self.at(K::Ident) && self.nth(1).kind == K::Assign {
                    let name = self.ident("an argument name")?;
                    self.bump(); // `=`
                    Some(name)
                } else {
                    None
                };
                let value = self.parse_expr()?;
                args.push(Arg {
                    name,
                    value,
                    span: self.span_from(start),
                });
                if self.eat(K::Comma).is_none() {
                    break;
                }
            }
        }
        self.expect(K::RParen, "`)` or `,`")?;
        Some(args)
    }

    fn parse_primary(&mut self) -> P<Expr> {
        let t = self.peek();
        let text = self.text(t);
        let kind = match t.kind {
            K::Int => match text.parse::<i64>() {
                Ok(v) => ExprKind::Int(v),
                Err(_) => {
                    // Malformed literals were already reported by the lexer.
                    if text.bytes().all(|b| b.is_ascii_digit()) {
                        self.error(t.span, "integer literal is too large");
                    }
                    ExprKind::Int(0)
                }
            },
            K::Float => ExprKind::Float(text.parse().unwrap_or(0.0)),
            K::Str => ExprKind::Str(string_value(text)),
            K::Color => ExprKind::Color(color_value(text)),
            K::True => ExprKind::Bool(true),
            K::False => ExprKind::Bool(false),
            K::Ident if text == "na" && self.nth(1).kind != K::LParen => ExprKind::Na,
            K::Ident => ExprKind::Ident(text.to_owned()),
            K::LParen => {
                self.bump();
                let inner = self.parse_expr()?;
                self.expect(K::RParen, "`)`")?;
                return Some(Expr::new(inner.kind, self.span_from(t.span.start)));
            }
            K::LBracket => {
                self.bump();
                let mut items = vec![self.parse_expr()?];
                while self.eat(K::Comma).is_some() {
                    items.push(self.parse_expr()?);
                }
                self.expect(K::RBracket, "`]` or `,`")?;
                return Some(Expr::new(
                    ExprKind::Tuple(items),
                    self.span_from(t.span.start),
                ));
            }
            K::If | K::Switch | K::For | K::While => {
                self.error_here(format!(
                    "{} must start a statement or come right after `=`, `:=` or `=>`",
                    t.kind.describe()
                ));
                return None;
            }
            K::Else => {
                self.error_here("`else` without a matching `if`");
                return None;
            }
            _ => {
                self.error_here(format!("expected an expression, found {}", self.found()));
                return None;
            }
        };
        self.bump();
        Some(Expr::new(kind, t.span))
    }
}
