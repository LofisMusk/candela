//! Stable, human-readable AST dump used by the golden tests.
//!
//! One node per line, two spaces of indentation per level, each line ending
//! with the node's span as `@line:col..line:col`. Child roles are shown as a
//! `label:` prefix. Diagnostics follow the tree.

use crate::ast::*;
use crate::{LineIndex, Parsed, Span};

/// Renders `parsed` (parsed from `src`) as text.
pub fn dump(src: &str, parsed: &Parsed) -> String {
    let mut d = Dumper {
        src,
        lines: LineIndex::new(src),
        out: String::new(),
        depth: 0,
    };
    for a in &parsed.script.annotations {
        d.line("", &format!("Annotation {} {:?}", a.name, a.value), a.span);
    }
    for s in &parsed.script.stmts {
        d.stmt("", s);
    }
    if !parsed.diagnostics.is_empty() {
        d.out.push_str("-- diagnostics --\n");
        for diag in &parsed.diagnostics {
            let span = d.span(diag.span);
            d.out
                .push_str(&format!("error @{span}: {}\n", diag.message));
        }
    }
    d.out
}

struct Dumper<'a> {
    src: &'a str,
    lines: LineIndex,
    out: String,
    depth: usize,
}

fn words(parts: &[Option<String>]) -> String {
    parts
        .iter()
        .flatten()
        .cloned()
        .collect::<Vec<_>>()
        .join(" ")
}

impl Dumper<'_> {
    fn span(&self, span: Span) -> String {
        let a = self.lines.line_col(self.src, span.start);
        let b = self.lines.line_col(self.src, span.end);
        format!("{}:{}..{}:{}", a.line, a.col, b.line, b.col)
    }

    fn line(&mut self, label: &str, text: &str, span: Span) {
        for _ in 0..self.depth {
            self.out.push_str("  ");
        }
        if !label.is_empty() {
            self.out.push_str(label);
            self.out.push_str(": ");
        }
        self.out.push_str(text);
        self.out.push_str(" @");
        let span = self.span(span);
        self.out.push_str(&span);
        self.out.push('\n');
    }

    fn nested(&mut self, f: impl FnOnce(&mut Self)) {
        self.depth += 1;
        f(self);
        self.depth -= 1;
    }

    fn block(&mut self, label: &str, b: &Block) {
        self.line(label, "Block", b.span);
        self.nested(|d| {
            for s in &b.stmts {
                d.stmt("", s);
            }
        });
    }

    fn stmt(&mut self, label: &str, s: &Stmt) {
        match &s.kind {
            StmtKind::VarDecl(v) => {
                let text = words(&[
                    Some("VarDecl".into()),
                    v.export.then(|| "export".into()),
                    v.mode.map(|m| m.to_string()),
                    v.qualifier.map(|q| q.to_string()),
                    v.ty.as_ref().map(ToString::to_string),
                    Some(v.name.name.clone()),
                ]);
                self.line(label, &text, s.span);
                self.nested(|d| d.expr("init", &v.init));
            }
            StmtKind::TupleDecl(t) => {
                let names: Vec<_> = t.names.iter().map(|n| n.name.as_str()).collect();
                self.line(label, &format!("TupleDecl [{}]", names.join(", ")), s.span);
                self.nested(|d| d.expr("init", &t.init));
            }
            StmtKind::Assign(a) => {
                self.line(label, &format!("Assign {}", a.op), s.span);
                self.nested(|d| {
                    d.expr("target", &a.target);
                    d.expr("value", &a.value);
                });
            }
            StmtKind::FnDef(f) => {
                let text = words(&[
                    Some("FnDef".into()),
                    f.export.then(|| "export".into()),
                    f.method.then(|| "method".into()),
                    Some(f.name.name.clone()),
                ]);
                self.line(label, &text, s.span);
                self.nested(|d| {
                    for p in &f.params {
                        let text = words(&[
                            Some("Param".into()),
                            p.qualifier.map(|q| q.to_string()),
                            p.ty.as_ref().map(ToString::to_string),
                            Some(p.name.name.clone()),
                        ]);
                        d.line("param", &text, p.span);
                        if let Some(default) = &p.default {
                            d.nested(|d| d.expr("default", default));
                        }
                    }
                    d.block("body", &f.body);
                });
            }
            StmtKind::TypeDef(t) => {
                let text = words(&[
                    Some("TypeDef".into()),
                    t.export.then(|| "export".into()),
                    Some(t.name.name.clone()),
                ]);
                self.line(label, &text, s.span);
                self.nested(|d| {
                    for f in &t.fields {
                        let text = words(&[
                            Some("Field".into()),
                            f.varip.then(|| "varip".into()),
                            Some(f.ty.to_string()),
                            Some(f.name.name.clone()),
                        ]);
                        d.line("field", &text, f.span);
                        if let Some(default) = &f.default {
                            d.nested(|d| d.expr("default", default));
                        }
                    }
                });
            }
            StmtKind::EnumDef(e) => {
                let text = words(&[
                    Some("EnumDef".into()),
                    e.export.then(|| "export".into()),
                    Some(e.name.name.clone()),
                ]);
                self.line(label, &text, s.span);
                self.nested(|d| {
                    for v in &e.variants {
                        d.line("variant", &format!("Variant {}", v.name.name), v.span);
                        if let Some(title) = &v.title {
                            d.nested(|d| d.expr("title", title));
                        }
                    }
                });
            }
            StmtKind::Import(i) => {
                let mut text = format!("Import {}/{}/{}", i.owner, i.library, i.version);
                if let Some(alias) = &i.alias {
                    text.push_str(" as ");
                    text.push_str(&alias.name);
                }
                self.line(label, &text, s.span);
            }
            StmtKind::Break => self.line(label, "Break", s.span),
            StmtKind::Continue => self.line(label, "Continue", s.span),
            StmtKind::Expr(e) => self.expr(label, e),
        }
    }

    fn expr(&mut self, label: &str, e: &Expr) {
        let span = e.span;
        match &e.kind {
            ExprKind::Na => self.line(label, "Na", span),
            ExprKind::Bool(b) => self.line(label, &format!("Bool {b}"), span),
            ExprKind::Int(v) => self.line(label, &format!("Int {v}"), span),
            ExprKind::Float(v) => self.line(label, &format!("Float {v:?}"), span),
            ExprKind::Str(s) => self.line(label, &format!("Str {s:?}"), span),
            ExprKind::Color(c) => self.line(label, &format!("Color #{c:08x}"), span),
            ExprKind::Ident(name) => self.line(label, &format!("Ident {name}"), span),
            ExprKind::Field { base, field } => {
                self.line(label, &format!("Field {}", field.name), span);
                self.nested(|d| d.expr("base", base));
            }
            ExprKind::Call {
                callee,
                type_args,
                args,
            } => {
                let text = if type_args.is_empty() {
                    "Call".to_owned()
                } else {
                    let args: Vec<_> = type_args.iter().map(ToString::to_string).collect();
                    format!("Call<{}>", args.join(", "))
                };
                self.line(label, &text, span);
                self.nested(|d| {
                    d.expr("callee", callee);
                    for a in args {
                        match &a.name {
                            Some(name) => d.expr(&format!("arg {}", name.name), &a.value),
                            None => d.expr("arg", &a.value),
                        }
                    }
                });
            }
            ExprKind::Index { base, offset } => {
                self.line(label, "Index", span);
                self.nested(|d| {
                    d.expr("base", base);
                    d.expr("offset", offset);
                });
            }
            ExprKind::Unary { op, operand } => {
                self.line(label, &format!("Unary {op}"), span);
                self.nested(|d| d.expr("operand", operand));
            }
            ExprKind::Binary { op, lhs, rhs } => {
                self.line(label, &format!("Binary {op}"), span);
                self.nested(|d| {
                    d.expr("lhs", lhs);
                    d.expr("rhs", rhs);
                });
            }
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => {
                self.line(label, "Ternary", span);
                self.nested(|d| {
                    d.expr("cond", cond);
                    d.expr("then", then);
                    d.expr("else", otherwise);
                });
            }
            ExprKind::Tuple(items) => {
                self.line(label, "Tuple", span);
                self.nested(|d| {
                    for item in items {
                        d.expr("item", item);
                    }
                });
            }
            ExprKind::If {
                branches,
                else_body,
            } => {
                self.line(label, "If", span);
                self.nested(|d| {
                    for b in branches {
                        d.expr("cond", &b.cond);
                        d.block("then", &b.body);
                    }
                    if let Some(body) = else_body {
                        d.block("else", body);
                    }
                });
            }
            ExprKind::Switch { subject, arms } => {
                self.line(label, "Switch", span);
                self.nested(|d| {
                    if let Some(subject) = subject {
                        d.expr("subject", subject);
                    }
                    for arm in arms {
                        match &arm.pattern {
                            Some(p) => {
                                d.line("case", "Case", arm.span);
                                d.nested(|d| {
                                    d.expr("pattern", p);
                                    d.block("body", &arm.body);
                                });
                            }
                            None => {
                                d.line("case", "Default", arm.span);
                                d.nested(|d| d.block("body", &arm.body));
                            }
                        }
                    }
                });
            }
            ExprKind::For {
                var,
                from,
                to,
                step,
                body,
            } => {
                self.line(label, &format!("For {}", var.name), span);
                self.nested(|d| {
                    d.expr("from", from);
                    d.expr("to", to);
                    if let Some(step) = step {
                        d.expr("by", step);
                    }
                    d.block("body", body);
                });
            }
            ExprKind::ForIn {
                pattern,
                iterable,
                body,
            } => {
                let text = match pattern {
                    ForInPattern::Single(x) => format!("ForIn {}", x.name),
                    ForInPattern::Pair(a, b) => format!("ForIn [{}, {}]", a.name, b.name),
                };
                self.line(label, &text, span);
                self.nested(|d| {
                    d.expr("in", iterable);
                    d.block("body", body);
                });
            }
            ExprKind::While { cond, body } => {
                self.line(label, "While", span);
                self.nested(|d| {
                    d.expr("cond", cond);
                    d.block("body", body);
                });
            }
        }
    }
}
