//! Automatic upgrade of Pine Script v4 and v5 sources to v6.
//!
//! Scripts are parsed with the v6 parser (the syntax of v4 and v5 is a subset
//! for everything we convert) and rewritten as text edits on the original
//! source, so untouched code keeps its formatting and comments. The edits form
//! a [`SourceMap`] that maps positions in the upgraded text back to the
//! original, so diagnostics, runtime errors and output spans point at the code
//! the user wrote.
//!
//! What is converted (from the public v4→v5 and v5→v6 migration guides):
//! - `//@version=4|5` → `//@version=6`;
//! - `study()` → `indicator()`, `security()` → `request.security()`,
//!   `resolution` → `timeframe` arguments;
//! - un-namespaced functions and variables (`sma` → `ta.sma`, `abs` →
//!   `math.abs`, `tostring` → `str.tostring`, `tr` → `ta.tr`, …);
//! - `iff(c, a, b)` → `(c ? a : b)`, `offset(x, n)` → `(x)[n]`;
//! - `input(…, type = input.integer)` → `input.int(…)` (and the other types),
//!   with positional arguments that moved named;
//! - `transp` → `color.new(color, transp)`;
//! - v4 `strategy.entry/order(id, long)` → `direction` (`strategy.long/short`);
//! - `when = cond` on `strategy.*` statements → an `if cond` block;
//! - v5 `const int / const int` (integer division) → `int(a / b)` for literals;
//! - numbers used as conditions or with `and`/`or`/`not` → `bool(x)`, found by
//!   compiling the upgraded text (v4/v5 converted `na` and `0` to `false`, as
//!   `bool()` does).
//!
//! Constructs that cannot be converted produce diagnostics with the location
//! in the original source.

use std::collections::HashSet;

use crate::ast::{Arg, Block, Expr, ExprKind, Stmt, StmtKind, UnaryOp};
use crate::{Diagnostic, Span, ast};

/// The result of [`upgrade`]: the v6 source and what was changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Upgraded {
    /// The upgraded source (the input itself for v6 scripts).
    pub source: String,
    /// The `//@version` the script declared (6 when it has none).
    pub from_version: u32,
    /// One note per conversion, with the span in the original source.
    pub changes: Vec<UpgradeNote>,
    pub(crate) map: SourceMap,
}

impl Upgraded {
    /// Whether the source was rewritten.
    pub fn changed(&self) -> bool {
        self.from_version < 6
    }

    /// Maps a span of [`Upgraded::source`] to the original source.
    pub fn original_span(&self, span: Span) -> Span {
        self.map.span(span)
    }
}

/// One conversion made by [`upgrade`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpgradeNote {
    /// Where in the original source.
    pub span: Span,
    /// What was done, e.g. "`study` → `indicator`".
    pub message: String,
}

/// The `//@version` a source declares, if any (numeric).
pub(crate) fn declared_version(src: &str) -> Option<(u32, Span)> {
    let lexed = crate::lex(src);
    let a = lexed.annotations.iter().find(|a| a.name == "version")?;
    Some((a.value.parse().ok()?, a.span))
}

/// Upgrades a Pine Script v4 or v5 source to v6. v6 sources (and sources
/// without `//@version`) are returned unchanged. Versions below 4 and
/// constructs that cannot be converted are errors with their location.
pub fn upgrade(src: &str) -> Result<Upgraded, Vec<Diagnostic>> {
    upgrade_with(src, &crate::libraries::NoLibraries)
}

/// [`upgrade`] with the libraries the script imports, so the repair loop can
/// type check calls into them.
pub(crate) fn upgrade_with(
    src: &str,
    resolver: &dyn crate::libraries::LibraryResolver,
) -> Result<Upgraded, Vec<Diagnostic>> {
    let unchanged = |v| Upgraded {
        source: src.to_owned(),
        from_version: v,
        changes: Vec::new(),
        map: SourceMap::default(),
    };
    let Some((version, vspan)) = declared_version(src) else {
        return Ok(unchanged(6));
    };
    if version >= 6 {
        return Ok(unchanged(version));
    }
    if version < 4 {
        return Err(vec![Diagnostic {
            span: vspan,
            message: format!(
                "Pine Script v{version} is not supported; convert the script to v4 or newer \
                 (v4 and v5 are upgraded to v6 automatically)"
            ),
        }]);
    }
    let parsed = crate::parse(src);
    if !parsed.diagnostics.is_empty() {
        return Err(parsed.diagnostics);
    }
    let mut shadow = HashSet::new();
    for s in &parsed.script.stmts {
        collect_names(s, &mut shadow);
    }
    let mut rw = Rewriter::new(src, version, &shadow);
    rw.replace(vspan, "//@version=6".to_owned());
    rw.note(vspan, format!("`//@version={version}` → `//@version=6`"));
    for s in &parsed.script.stmts {
        rw.stmt(s);
    }
    if version == 5 || version == 4 {
        rw.strategy_margin_note(&parsed.script);
    }
    if !rw.errors.is_empty() {
        rw.errors.sort_by_key(|d| (d.span.start, d.span.end));
        return Err(rw.errors);
    }
    let mut edits = rw.edits;
    let mut notes = rw.notes;
    let mut seq = rw.seq;
    let mut repaired: HashSet<(u32, u32)> = HashSet::new();
    let mut out = render(src, &edits, 0, src.len())?;
    // Type-directed repair: v6 no longer converts numbers to `bool`.
    for _ in 0..16 {
        let Err(diags) = crate::compile_v6_with(&out.0, resolver) else {
            break;
        };
        let mut added = false;
        for d in diags.iter().filter(|d| is_bool_diag(&d.message)) {
            // For `cond = x` wrap the value only.
            let text = &out.0[d.span.start as usize..d.span.end as usize];
            let start = d.span.start + named_value_offset(text);
            let (Some(a), Some(b)) = (out.1.exact(start), out.1.exact(d.span.end)) else {
                continue;
            };
            if a >= b || !repaired.insert((a, b)) {
                continue;
            }
            for (pos, text) in [(a, "bool("), (b, ")")] {
                seq += 1;
                edits.push(Edit {
                    start: pos,
                    end: pos,
                    text: text.to_owned(),
                    seq,
                });
            }
            notes.push(UpgradeNote {
                span: Span { start: a, end: b },
                message: "numbers are no longer conditions in v6: wrapped in `bool()`".to_owned(),
            });
            added = true;
        }
        if !added {
            break;
        }
        out = render(src, &edits, 0, src.len())?;
    }
    notes.sort_by_key(|n| (n.span.start, n.span.end));
    Ok(Upgraded {
        source: out.0,
        from_version: version,
        changes: notes,
        map: out.1,
    })
}

fn is_bool_diag(m: &str) -> bool {
    (m.starts_with("Cannot use a value of type '") && m.contains("as a condition"))
        || m.starts_with("Cannot apply 'and' to")
        || m.starts_with("Cannot apply 'or' to")
        || m.starts_with("Cannot apply 'not' to")
        || (m.starts_with("Cannot call '")
            && ["int", "float"]
                .iter()
                .any(|t| m.contains(&format!(" {t}' type was used but a ")))
            && m.ends_with(" bool' is expected"))
}

/// Where the value starts in an argument (`condition = x` → `x`).
fn named_value_offset(arg: &str) -> u32 {
    let Some((name, value)) = arg.split_once('=') else {
        return 0;
    };
    let name = name.trim_end();
    if name.is_empty()
        || value.starts_with('=')
        || !name.chars().all(|c| c.is_alphanumeric() || c == '_')
    {
        return 0;
    }
    (arg.len() - value.trim_start().len()) as u32
}

// ---------- source map ----------

/// Replaced regions: original `[os, oe)` became upgraded `[ns, ne)`.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SourceMap {
    edits: Vec<(u32, u32, u32, u32)>,
}

impl SourceMap {
    /// Original offset of an upgraded offset, and whether it maps exactly
    /// (outside every replacement text).
    fn pos(&self, p: u32, end: bool) -> (u32, bool) {
        let mut delta: i64 = 0;
        for &(os, oe, ns, ne) in &self.edits {
            if p <= ns {
                break;
            }
            if p < ne {
                return (if end { oe } else { os }, false);
            }
            delta = i64::from(ne) - i64::from(oe);
        }
        let o = (i64::from(p) - delta).max(0);
        (u32::try_from(o).unwrap_or(u32::MAX), true)
    }

    fn exact(&self, p: u32) -> Option<u32> {
        match self.pos(p, false) {
            (o, true) => Some(o),
            _ => None,
        }
    }

    /// Maps a span of the upgraded source to the original source.
    pub(crate) fn span(&self, s: Span) -> Span {
        if self.edits.is_empty() {
            return s;
        }
        let start = self.pos(s.start, false).0;
        let end = self.pos(s.end, true).0.max(start);
        Span { start, end }
    }
}

#[derive(Clone, Debug)]
struct Edit {
    start: u32,
    end: u32,
    text: String,
    seq: u32,
}

/// Applies the edits inside `[lo, hi)` to that slice of `src`.
fn render(
    src: &str,
    edits: &[Edit],
    lo: usize,
    hi: usize,
) -> Result<(String, SourceMap), Vec<Diagnostic>> {
    let mut sorted: Vec<&Edit> = edits
        .iter()
        .filter(|e| e.start as usize >= lo && e.end as usize <= hi)
        .collect();
    sorted.sort_by_key(|e| (e.start, e.end, e.seq));
    let mut out = String::with_capacity(hi - lo + 64);
    let mut map = SourceMap::default();
    let mut pos = lo;
    for e in sorted {
        let (s, t) = (e.start as usize, e.end as usize);
        if s < pos {
            return Err(vec![Diagnostic {
                span: Span {
                    start: e.start,
                    end: e.end.max(e.start),
                },
                message: "this code could not be upgraded to v6 automatically \
                          (overlapping conversions); convert it by hand"
                    .to_owned(),
            }]);
        }
        out.push_str(&src[pos..s]);
        let ns = out.len();
        out.push_str(&e.text);
        map.edits.push((
            e.start,
            e.end,
            u32::try_from(ns).unwrap_or(u32::MAX),
            u32::try_from(out.len()).unwrap_or(u32::MAX),
        ));
        pos = t;
    }
    out.push_str(&src[pos..hi]);
    Ok((out, map))
}

// ---------- names ----------

fn collect_names(s: &Stmt, out: &mut HashSet<String>) {
    match &s.kind {
        StmtKind::VarDecl(d) => {
            out.insert(d.name.name.clone());
            collect_expr(&d.init, out);
        }
        StmtKind::TupleDecl(d) => {
            out.extend(d.names.iter().map(|n| n.name.clone()));
            collect_expr(&d.init, out);
        }
        StmtKind::Assign(a) => collect_expr(&a.value, out),
        StmtKind::FnDef(f) => {
            out.insert(f.name.name.clone());
            out.extend(f.params.iter().map(|p| p.name.name.clone()));
            collect_block(&f.body, out);
        }
        StmtKind::Expr(e) => collect_expr(e, out),
        _ => {}
    }
}

fn collect_block(b: &Block, out: &mut HashSet<String>) {
    for s in &b.stmts {
        collect_names(s, out);
    }
}

fn collect_expr(e: &Expr, out: &mut HashSet<String>) {
    match &e.kind {
        ExprKind::If {
            branches,
            else_body,
        } => {
            for b in branches {
                collect_block(&b.body, out);
            }
            if let Some(b) = else_body {
                collect_block(b, out);
            }
        }
        ExprKind::Switch { arms, .. } => {
            for a in arms {
                collect_block(&a.body, out);
            }
        }
        ExprKind::For { var, body, .. } => {
            out.insert(var.name.clone());
            collect_block(body, out);
        }
        ExprKind::ForIn { pattern, body, .. } => {
            match pattern {
                ast::ForInPattern::Single(a) => {
                    out.insert(a.name.clone());
                }
                ast::ForInPattern::Pair(a, b) => {
                    out.insert(a.name.clone());
                    out.insert(b.name.clone());
                }
            }
            collect_block(body, out);
        }
        ExprKind::While { body, .. } => collect_block(body, out),
        _ => {}
    }
}

/// v4 functions that moved into a namespace in v5.
fn namespaced_fn(name: &str) -> Option<String> {
    const TA: &[&str] = &[
        "alma",
        "atr",
        "barssince",
        "bb",
        "bbw",
        "cci",
        "change",
        "cmo",
        "cog",
        "correlation",
        "cross",
        "crossover",
        "crossunder",
        "cum",
        "dev",
        "dmi",
        "ema",
        "falling",
        "highest",
        "highestbars",
        "hma",
        "kc",
        "kcw",
        "linreg",
        "lowest",
        "lowestbars",
        "macd",
        "median",
        "mfi",
        "mode",
        "mom",
        "percentile_linear_interpolation",
        "percentile_nearest_rank",
        "percentrank",
        "pivothigh",
        "pivotlow",
        "range",
        "rising",
        "rma",
        "roc",
        "rsi",
        "sar",
        "sma",
        "stdev",
        "stoch",
        "supertrend",
        "swma",
        "tr",
        "tsi",
        "valuewhen",
        "variance",
        "vwap",
        "vwma",
        "wma",
        "wpr",
    ];
    const MATH: &[&str] = &[
        "abs",
        "acos",
        "asin",
        "atan",
        "avg",
        "ceil",
        "cos",
        "exp",
        "floor",
        "log",
        "log10",
        "max",
        "min",
        "pow",
        "round",
        "sign",
        "sin",
        "sqrt",
        "sum",
        "tan",
        "todegrees",
        "toradians",
    ];
    const REQUEST: &[&str] = &[
        "security",
        "financial",
        "quandl",
        "splits",
        "dividends",
        "earnings",
    ];
    const TICKER: &[&str] = &["heikinashi", "renko", "linebreak", "kagi", "pointfigure"];
    Some(match name {
        n if TA.contains(&n) => format!("ta.{n}"),
        n if MATH.contains(&n) => format!("math.{n}"),
        n if REQUEST.contains(&n) => format!("request.{n}"),
        n if TICKER.contains(&n) => format!("ticker.{n}"),
        "tostring" => "str.tostring".to_owned(),
        "tonumber" => "str.tonumber".to_owned(),
        "tickerid" => "ticker.new".to_owned(),
        _ => return None,
    })
}

/// v4 (and v3) variables that moved into a namespace.
fn namespaced_var(name: &str) -> Option<&'static str> {
    Some(match name {
        "tr" => "ta.tr",
        "vwap" => "ta.vwap",
        "obv" => "ta.obv",
        "accdist" => "ta.accdist",
        "iii" => "ta.iii",
        "nvi" => "ta.nvi",
        "pvi" => "ta.pvi",
        "pvt" => "ta.pvt",
        "wad" => "ta.wad",
        "wvad" => "ta.wvad",
        "period" => "timeframe.period",
        "interval" => "timeframe.multiplier",
        "isintraday" => "timeframe.isintraday",
        "isdaily" => "timeframe.isdaily",
        "isweekly" => "timeframe.isweekly",
        "ismonthly" => "timeframe.ismonthly",
        "isdwm" => "timeframe.isdwm",
        "tickerid" => "syminfo.tickerid",
        "n" => "bar_index",
        _ => return None,
    })
}

/// The dotted name of a callee (`ta.sma`, `strategy.entry`), if it is one.
fn path(e: &Expr) -> Option<String> {
    match &e.kind {
        ExprKind::Ident(n) => Some(n.clone()),
        ExprKind::Field { base, field } => Some(format!("{}.{}", path(base)?, field.name)),
        _ => None,
    }
}

fn is_int_lit(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(_) => true,
        ExprKind::Unary {
            op: UnaryOp::Neg | UnaryOp::Plus,
            operand,
        } => is_int_lit(operand),
        _ => false,
    }
}

// ---------- rewriter ----------

struct Rewriter<'a> {
    src: &'a str,
    version: u32,
    shadow: &'a HashSet<String>,
    edits: Vec<Edit>,
    notes: Vec<UpgradeNote>,
    errors: Vec<Diagnostic>,
    seq: u32,
}

/// Positional parameter names of v4/v5 functions whose positional order
/// differs from v6 (used to turn positional arguments into named ones).
struct CallInfo<'b> {
    args: &'b [Arg],
    /// `Some(i)` for positional argument `i`, `None` for named ones.
    pos: Vec<Option<usize>>,
}

impl<'b> CallInfo<'b> {
    fn new(args: &'b [Arg]) -> Self {
        let mut i = 0;
        let pos = args
            .iter()
            .map(|a| {
                if a.name.is_some() {
                    None
                } else {
                    i += 1;
                    Some(i - 1)
                }
            })
            .collect();
        Self { args, pos }
    }

    /// The argument for parameter `name` (named, or at positional `index`).
    fn find(&self, name: &str, index: Option<usize>) -> Option<usize> {
        self.args
            .iter()
            .position(|a| a.name.as_ref().is_some_and(|n| n.name == name))
            .or_else(|| index.and_then(|i| self.pos.iter().position(|p| *p == Some(i))))
    }
}

impl<'a> Rewriter<'a> {
    fn new(src: &'a str, version: u32, shadow: &'a HashSet<String>) -> Self {
        Self {
            src,
            version,
            shadow,
            edits: Vec::new(),
            notes: Vec::new(),
            errors: Vec::new(),
            seq: 0,
        }
    }

    fn text(&self, s: Span) -> &'a str {
        &self.src[s.start as usize..s.end as usize]
    }

    fn replace(&mut self, s: Span, text: String) {
        self.seq += 1;
        self.edits.push(Edit {
            start: s.start,
            end: s.end,
            text,
            seq: self.seq,
        });
    }

    fn insert(&mut self, pos: u32, text: impl Into<String>) {
        self.replace(
            Span {
                start: pos,
                end: pos,
            },
            text.into(),
        );
    }

    fn note(&mut self, s: Span, message: String) {
        self.notes.push(UpgradeNote { span: s, message });
    }

    fn error(&mut self, s: Span, message: String) {
        self.errors.push(Diagnostic { span: s, message });
    }

    fn shadowed(&self, name: &str) -> bool {
        self.shadow.contains(name)
    }

    /// The text of `e` with its own conversions applied (for moved code).
    fn rendered(&mut self, e: &Expr) -> String {
        let mut sub = Rewriter::new(self.src, self.version, self.shadow);
        sub.seq = self.seq;
        sub.expr(e);
        self.seq = sub.seq;
        self.notes.append(&mut sub.notes);
        self.errors.append(&mut sub.errors);
        match render(
            self.src,
            &sub.edits,
            e.span.start as usize,
            e.span.end as usize,
        ) {
            Ok((t, _)) => t,
            Err(mut d) => {
                self.errors.append(&mut d);
                self.text(e.span).to_owned()
            }
        }
    }

    /// Removes argument `i` together with the comma before it (or after it,
    /// for the first argument).
    fn remove_arg(&mut self, args: &[Arg], i: usize) {
        let span = if i > 0 {
            Span {
                start: args[i - 1].span.end,
                end: args[i].span.end,
            }
        } else if let Some(next) = args.get(1) {
            Span {
                start: args[0].span.start,
                end: next.span.start,
            }
        } else {
            args[0].span
        };
        self.replace(span, String::new());
    }

    /// Names positional arguments from `from` on after the v4/v5 order `names`.
    fn name_positional(&mut self, c: &CallInfo, from: usize, names: &[&str]) {
        for (i, a) in c.args.iter().enumerate() {
            if let Some(p) = c.pos[i]
                && p >= from
            {
                match names.get(p) {
                    // `when` is moved or removed by the caller.
                    Some(&"when") => {}
                    Some(n) => self.insert(a.span.start, format!("{n} = ")),
                    None => self.error(
                        a.span,
                        "too many positional arguments for an automatic upgrade; \
                         name this argument"
                            .to_owned(),
                    ),
                }
            }
        }
    }

    fn rename_arg(&mut self, args: &[Arg], from: &str, to: &str) {
        for a in args {
            if let Some(n) = &a.name
                && n.name == from
            {
                self.replace(n.span, to.to_owned());
                self.note(n.span, format!("argument `{from}` → `{to}`"));
            }
        }
    }

    // ---------- walk ----------

    fn block(&mut self, b: &Block) {
        for s in &b.stmts {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            StmtKind::VarDecl(d) => self.expr(&d.init),
            StmtKind::TupleDecl(d) => self.expr(&d.init),
            StmtKind::Assign(a) => {
                self.expr(&a.target);
                self.expr(&a.value);
            }
            StmtKind::FnDef(f) => {
                for p in &f.params {
                    if let Some(d) = &p.default {
                        self.expr(d);
                    }
                }
                self.block(&f.body);
            }
            StmtKind::TypeDef(t) => {
                for f in &t.fields {
                    if let Some(d) = &f.default {
                        self.expr(d);
                    }
                }
            }
            StmtKind::EnumDef(_) | StmtKind::Import(_) | StmtKind::Break | StmtKind::Continue => {}
            StmtKind::Expr(e) => match &e.kind {
                ExprKind::Call { callee, args, .. } => self.call(e, callee, args, Some(s)),
                _ => self.expr(e),
            },
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Ident(n) => {
                if let Some(to) = namespaced_var(n)
                    && !self.shadowed(n)
                {
                    self.replace(e.span, to.to_owned());
                    self.note(e.span, format!("`{n}` → `{to}`"));
                }
            }
            ExprKind::Field { base, .. } => {
                // Namespaces (`color.red`) are left alone; method bases are walked.
                let to = match path(e).as_deref() {
                    None => return self.expr(base),
                    Some("label.style_labelup") => "label.style_label_up",
                    Some("label.style_labeldown") => "label.style_label_down",
                    Some(_) => return,
                };
                self.replace(e.span, to.to_owned());
                self.note(e.span, format!("old label style name → `{to}`"));
            }
            ExprKind::Call { callee, args, .. } => self.call(e, callee, args, None),
            ExprKind::Index { base, offset } => {
                self.expr(base);
                self.expr(offset);
            }
            ExprKind::Unary { operand, .. } => self.expr(operand),
            ExprKind::Binary { op, lhs, rhs } => {
                if *op == ast::BinaryOp::Div && is_int_lit(lhs) && is_int_lit(rhs) {
                    self.insert(e.span.start, "int(");
                    self.insert(e.span.end, ")");
                    self.note(
                        e.span,
                        "integer division of constants truncated in v4/v5: wrapped in `int()`"
                            .to_owned(),
                    );
                }
                self.expr(lhs);
                self.expr(rhs);
            }
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => {
                self.expr(cond);
                self.expr(then);
                self.expr(otherwise);
            }
            ExprKind::Tuple(xs) => {
                for x in xs {
                    self.expr(x);
                }
            }
            ExprKind::If {
                branches,
                else_body,
            } => {
                for b in branches {
                    self.expr(&b.cond);
                    self.block(&b.body);
                }
                if let Some(b) = else_body {
                    self.block(b);
                }
            }
            ExprKind::Switch { subject, arms } => {
                if let Some(s) = subject {
                    self.expr(s);
                }
                for a in arms {
                    if let Some(p) = &a.pattern {
                        self.expr(p);
                    }
                    self.block(&a.body);
                }
            }
            ExprKind::For {
                from,
                to,
                step,
                body,
                ..
            } => {
                self.expr(from);
                self.expr(to);
                if let Some(s) = step {
                    self.expr(s);
                }
                self.block(body);
            }
            ExprKind::ForIn { iterable, body, .. } => {
                self.expr(iterable);
                self.block(body);
            }
            ExprKind::While { cond, body } => {
                self.expr(cond);
                self.block(body);
            }
            ExprKind::Na
            | ExprKind::Bool(_)
            | ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Str(_)
            | ExprKind::Color(_) => {}
        }
    }

    fn call(&mut self, e: &Expr, callee: &Expr, args: &[Arg], stmt: Option<&Stmt>) {
        let name = path(callee).unwrap_or_default();
        let c = CallInfo::new(args);
        let mut skip = vec![false; args.len()];
        let user = matches!(callee.kind, ExprKind::Ident(_)) && self.shadowed(&name);
        match name.as_str() {
            _ if user => {}
            "study" => {
                self.replace(callee.span, "indicator".to_owned());
                self.note(callee.span, "`study` → `indicator`".to_owned());
                self.rename_arg(args, "resolution", "timeframe");
                self.rename_arg(args, "resolution_gaps", "timeframe_gaps");
            }
            "iff" => {
                if args.len() != 3 || args.iter().any(|a| a.name.is_some()) {
                    self.error(
                        e.span,
                        "`iff()` needs three positional arguments to be upgraded; \
                         rewrite it as `cond ? a : b`"
                            .to_owned(),
                    );
                } else {
                    self.replace(
                        Span {
                            start: callee.span.start,
                            end: args[0].span.start,
                        },
                        "(".to_owned(),
                    );
                    self.replace(
                        Span {
                            start: args[0].span.end,
                            end: args[1].span.start,
                        },
                        " ? ".to_owned(),
                    );
                    self.replace(
                        Span {
                            start: args[1].span.end,
                            end: args[2].span.start,
                        },
                        " : ".to_owned(),
                    );
                    self.note(e.span, "`iff(c, a, b)` → `(c ? a : b)`".to_owned());
                }
            }
            "offset" => {
                if args.len() != 2 || args.iter().any(|a| a.name.is_some()) {
                    self.error(
                        e.span,
                        "`offset()` needs two positional arguments to be upgraded; \
                         rewrite it as `x[n]`"
                            .to_owned(),
                    );
                } else {
                    self.replace(
                        Span {
                            start: callee.span.start,
                            end: args[0].span.start,
                        },
                        "(".to_owned(),
                    );
                    self.replace(
                        Span {
                            start: args[0].span.end,
                            end: args[1].span.start,
                        },
                        ")[".to_owned(),
                    );
                    self.replace(
                        Span {
                            start: args[1].span.end,
                            end: e.span.end,
                        },
                        "]".to_owned(),
                    );
                    self.note(e.span, "`offset(x, n)` → `(x)[n]`".to_owned());
                }
            }
            "input" => self.input(callee, &c, &mut skip),
            "plot" | "plotshape" | "plotchar" | "plotarrow" | "bgcolor" | "fill" => {
                self.transp(&name, e, &c, &mut skip);
            }
            "strategy.entry"
            | "strategy.order"
            | "strategy.exit"
            | "strategy.close"
            | "strategy.close_all"
            | "strategy.cancel"
            | "strategy.cancel_all" => {
                self.strategy_call(&name, e, &c, stmt, &mut skip);
            }
            n if matches!(callee.kind, ExprKind::Ident(_)) => {
                if let Some(to) = namespaced_fn(n) {
                    self.replace(callee.span, to.clone());
                    self.note(callee.span, format!("`{n}` → `{to}`"));
                    if n == "security" {
                        self.rename_arg(args, "resolution", "timeframe");
                    }
                }
            }
            _ => {}
        }
        if let ExprKind::Field { base, .. } = &callee.kind
            && path(callee).is_none()
        {
            self.expr(base);
        }
        for (i, a) in args.iter().enumerate() {
            if !skip[i] {
                self.expr(&a.value);
            }
        }
    }

    /// `input(…, type = input.integer)` → `input.int(…)`.
    fn input(&mut self, callee: &Expr, c: &CallInfo, skip: &mut [bool]) {
        let v4 = self.version == 4;
        let type_arg = c.find("type", if v4 { Some(2) } else { None });
        let ty = match type_arg {
            Some(i) => {
                let v = &c.args[i].value;
                let t = match path(v).as_deref() {
                    Some("input.integer") => "int",
                    Some("input.float") => "float",
                    Some("input.bool") => "bool",
                    Some("input.string") => "string",
                    Some("input.symbol") => "symbol",
                    Some("input.resolution") => "timeframe",
                    Some("input.session") => "session",
                    Some("input.source") => "source",
                    Some("input.color") => "color",
                    Some("input.time") => "time",
                    _ => {
                        if c.args[i].name.is_some() || v4 {
                            self.error(
                                v.span,
                                "unknown input type; use one of input.integer, input.float, \
                                 input.bool, input.string, input.symbol, input.resolution, \
                                 input.session, input.source, input.color, input.time"
                                    .to_owned(),
                            );
                        }
                        return;
                    }
                };
                Some(t)
            }
            None => c.find("defval", Some(0)).and_then(|i| {
                let v = &c.args[i].value;
                Some(match &v.kind {
                    ExprKind::Bool(_) => "bool",
                    ExprKind::Float(_) => "float",
                    ExprKind::Str(_) => "string",
                    ExprKind::Color(_) => "color",
                    _ if is_int_lit(v) => "int",
                    ExprKind::Ident(n)
                        if matches!(
                            n.as_str(),
                            "open"
                                | "high"
                                | "low"
                                | "close"
                                | "volume"
                                | "hl2"
                                | "hlc3"
                                | "ohlc4"
                                | "hlcc4"
                        ) && !self.shadowed(n) =>
                    {
                        "source"
                    }
                    _ => return None,
                })
            }),
        };
        let Some(ty) = ty else {
            return;
        };
        self.replace(callee.span, format!("input.{ty}"));
        self.note(callee.span, format!("`input()` → `input.{ty}()`"));
        if let Some(i) = type_arg {
            self.remove_arg(c.args, i);
            skip[i] = true;
        }
        if v4 {
            self.name_positional(
                c,
                3,
                &[
                    "defval", "title", "type", "minval", "maxval", "confirm", "step", "options",
                ],
            );
        } else {
            self.name_positional(
                c,
                2,
                &["defval", "title", "tooltip", "inline", "group", "display"],
            );
        }
    }

    /// `transp` → `color.new(color, transp)`.
    fn transp(&mut self, f: &str, e: &Expr, c: &CallInfo, skip: &mut [bool]) {
        // v4 positional index of `transp`; v5 had no `transp` parameter.
        let pos = match f {
            "plot" => 5,
            "plotshape" | "plotchar" => 5,
            "plotarrow" => 4,
            "bgcolor" => 1,
            _ => 3, // fill
        };
        let Some(ti) = c.find("transp", (self.version == 4).then_some(pos)) else {
            return;
        };
        let t = self.rendered(&c.args[ti].value);
        self.remove_arg(c.args, ti);
        skip[ti] = true;
        let colors: &[(&str, usize)] = match f {
            "plot" => &[("color", 2)],
            "plotshape" | "plotchar" => &[("color", 4)],
            "plotarrow" => &[("colorup", 2), ("colordown", 3)],
            "bgcolor" => &[("color", 0)],
            _ => &[("color", 2)],
        };
        let mut found = false;
        for &(name, idx) in colors {
            if let Some(i) = c.find(name, Some(idx)) {
                found = true;
                let v = &c.args[i].value;
                if matches!(v.kind, ExprKind::Na) {
                    continue;
                }
                self.insert(v.span.start, "color.new(");
                self.insert(v.span.end, format!(", {t})"));
            }
        }
        let span = c.args[ti].span;
        if !found {
            let default = match f {
                "plot" | "plotshape" | "plotchar" => Some("color.blue"),
                "fill" => Some("color.gray"),
                _ => None,
            };
            match (default, c.args.last()) {
                (Some(d), Some(last)) => {
                    self.insert(last.span.end, format!(", color = color.new({d}, {t})"));
                }
                _ => {
                    self.note(
                        span,
                        "`transp` dropped (no colour to apply it to)".to_owned(),
                    );
                    return;
                }
            }
        }
        self.note(span, "`transp` → `color.new(color, transp)`".to_owned());
        let _ = e;
    }

    /// v4 `long` → `direction`; `when` → an `if` block.
    fn strategy_call(
        &mut self,
        f: &str,
        e: &Expr,
        c: &CallInfo,
        stmt: Option<&Stmt>,
        skip: &mut [bool],
    ) {
        let (from, names): (usize, &[&str]) = match f {
            "strategy.entry" | "strategy.order" => (
                8,
                &["", "", "", "", "", "", "", "", "when", "alert_message"],
            ),
            "strategy.close" => (
                1,
                &[
                    "id",
                    "when",
                    "comment",
                    "qty",
                    "qty_percent",
                    "alert_message",
                ],
            ),
            "strategy.close_all" => (0, &["when", "comment", "alert_message"]),
            "strategy.cancel" => (1, &["id", "when"]),
            "strategy.cancel_all" => (0, &["when"]),
            _ => (
                13,
                &[
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "",
                    "when",
                    "alert_message",
                ],
            ),
        };
        if c.pos.iter().any(|p| p.is_some_and(|p| p >= from)) {
            self.name_positional(c, from, names);
        }
        if self.version == 4
            && matches!(f, "strategy.entry" | "strategy.order")
            && let Some(i) = c.find("long", Some(1))
        {
            let a = &c.args[i];
            if let Some(n) = &a.name {
                self.replace(n.span, "direction".to_owned());
            }
            let v = &a.value;
            match &v.kind {
                ExprKind::Bool(b) => {
                    let d = if *b {
                        "strategy.long"
                    } else {
                        "strategy.short"
                    };
                    self.replace(v.span, d.to_owned());
                    skip[i] = true;
                }
                _ if matches!(path(v).as_deref(), Some("strategy.long" | "strategy.short")) => {}
                _ => {
                    self.insert(v.span.start, "(");
                    self.insert(v.span.end, ") ? strategy.long : strategy.short");
                }
            }
            self.note(a.span, "`long` → `direction`".to_owned());
        }
        let when = c
            .args
            .iter()
            .position(|a| a.name.as_ref().is_some_and(|n| n.name == "when"));
        let when = when.or_else(|| {
            names
                .iter()
                .position(|n| *n == "when")
                .and_then(|w| c.pos.iter().position(|p| *p == Some(w)))
        });
        let Some(wi) = when else {
            return;
        };
        let arg = &c.args[wi];
        skip[wi] = true;
        if matches!(arg.value.kind, ExprKind::Bool(true)) {
            self.remove_arg(c.args, wi);
            self.note(
                arg.span,
                "`when = true` removed (v6 has no `when`)".to_owned(),
            );
            return;
        }
        let at_line_start = stmt.is_some_and(|s| {
            let ls = self.src[..s.span.start as usize]
                .rfind('\n')
                .map_or(0, |i| i + 1);
            self.src[ls..s.span.start as usize]
                .chars()
                .all(|ch| ch == ' ' || ch == '\t')
        });
        let Some(s) = stmt.filter(|_| at_line_start) else {
            self.error(
                arg.span,
                "`when` was removed in Pine v6 and can only be converted for a call on its \
                 own line; wrap the call in `if <condition>`"
                    .to_owned(),
            );
            return;
        };
        let cond = self.rendered(&arg.value);
        let cond = if cond.contains('\n') {
            format!("({cond})")
        } else {
            cond
        };
        let ls = self.src[..s.span.start as usize]
            .rfind('\n')
            .map_or(0, |i| i + 1);
        let indent = &self.src[ls..s.span.start as usize];
        self.remove_arg(c.args, wi);
        self.insert(s.span.start, format!("if {cond}\n{indent}    "));
        let body = self.text(s.span);
        let starts: Vec<u32> = body
            .match_indices('\n')
            .map(|(i, _)| s.span.start + i as u32 + 1)
            .collect();
        for p in starts {
            self.insert(p, "    ");
        }
        self.note(
            arg.span,
            "`when = cond` → `if cond` (v6 has no `when`)".to_owned(),
        );
        let _ = e;
    }

    /// v6 strategies default to 100 % margin; v4/v5 defaulted to 0.
    fn strategy_margin_note(&mut self, script: &ast::Script) {
        for s in &script.stmts {
            if let StmtKind::Expr(Expr {
                kind: ExprKind::Call { callee, args, .. },
                span,
            }) = &s.kind
                && path(callee).as_deref() == Some("strategy")
                && !args.iter().any(|a| {
                    a.name
                        .as_ref()
                        .is_some_and(|n| n.name == "margin_long" || n.name == "margin_short")
                })
            {
                self.note(
                    *span,
                    "v6 strategies default to margin_long/margin_short = 100 \
                     (v4/v5: 0, no margin calls)"
                        .to_owned(),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up(src: &str) -> String {
        match upgrade(src) {
            Ok(u) => u.source,
            Err(d) => panic!("upgrade failed: {d:?}"),
        }
    }

    #[test]
    fn v6_and_unversioned_sources_are_unchanged() {
        let s = "//@version=6\nindicator(\"x\")\nplot(close)\n";
        let u = upgrade(s).unwrap();
        assert_eq!(u.source, s);
        assert!(!u.changed());
        assert_eq!(upgrade("plot(close)").unwrap().from_version, 6);
    }

    #[test]
    fn v3_is_an_error_with_location() {
        let d = upgrade("//@version=3\nstudy(\"x\")\n").unwrap_err();
        assert_eq!(d[0].span, Span { start: 0, end: 12 });
        assert!(d[0].message.contains("v3 is not supported"));
    }

    #[test]
    fn v4_study_functions_and_variables() {
        let src = "//@version=4\nstudy(\"T\", overlay=true, resolution=\"D\")\n\
                   len = input(14, \"Len\", type=input.integer, minval=1)\n\
                   src = input(close, \"Src\", input.source)\n\
                   m = sma(src, len) + abs(change(close)) + tr + vwap\n\
                   s = tostring(m)\n\
                   o = security(syminfo.tickerid, \"D\", close)\n\
                   plot(m, color=color.red, transp=50)\n";
        let out = up(src);
        assert_eq!(
            out,
            "//@version=6\nindicator(\"T\", overlay=true, timeframe=\"D\")\n\
             len = input.int(14, \"Len\", minval=1)\n\
             src = input.source(close, \"Src\")\n\
             m = ta.sma(src, len) + math.abs(ta.change(close)) + ta.tr + ta.vwap\n\
             s = str.tostring(m)\n\
             o = request.security(syminfo.tickerid, \"D\", close)\n\
             plot(m, color=color.new(color.red, 50))\n"
        );
    }

    #[test]
    fn user_definitions_shadow_builtins() {
        let src =
            "//@version=4\nstudy(\"T\")\nsma(x, n) => x\nvwap = 1.0\nplot(sma(close, 2) + vwap)\n";
        let out = up(src);
        assert!(out.contains("plot(sma(close, 2) + vwap)"), "{out}");
    }

    #[test]
    fn iff_offset_and_integer_division() {
        let src = "//@version=4\nstudy(\"T\")\nx = iff(close > open, 1, 2)\ny = offset(close, 3)\nz = 7 / 2\n";
        let out = up(src);
        assert!(out.contains("x = (close > open ? 1 : 2)"), "{out}");
        assert!(out.contains("y = (close)[3]"), "{out}");
        assert!(out.contains("z = int(7 / 2)"), "{out}");
    }

    #[test]
    fn positional_transp_and_missing_colour() {
        let src = "//@version=4\nstudy(\"T\")\nbgcolor(close > open ? color.green : na, 80)\nplot(close, transp=30)\n";
        let out = up(src);
        assert!(
            out.contains("bgcolor(color.new(close > open ? color.green : na, 80))"),
            "{out}"
        );
        assert!(
            out.contains("plot(close, color = color.new(color.blue, 30))"),
            "{out}"
        );
    }

    #[test]
    fn when_becomes_an_if_block_and_long_becomes_direction() {
        let src = "//@version=4\nstrategy(\"S\")\nif true\n    strategy.entry(\"L\", true, when = close > open)\nstrategy.close(\"L\", close < open)\n";
        let out = up(src);
        assert!(
            out.contains(
                "if true\n    if close > open\n        strategy.entry(\"L\", strategy.long)\n"
            ),
            "{out}"
        );
        assert!(
            out.contains("if close < open\n    strategy.close(\"L\")\n"),
            "{out}"
        );
    }

    #[test]
    fn when_in_expression_context_is_an_error() {
        let src =
            "//@version=5\nstrategy(\"S\")\nf() => strategy.close_all(when = close > open)\nf()\n";
        let d = upgrade(src).unwrap_err();
        assert!(d[0].message.contains("`when` was removed"), "{d:?}");
        assert_eq!(
            &src[d[0].span.start as usize..d[0].span.end as usize],
            "when = close > open"
        );
    }

    #[test]
    fn numbers_used_as_conditions_get_bool() {
        let src = "//@version=5\nindicator(\"T\")\nx = bar_index % 2\nplot(x ? 1 : 0)\nplot(x and close > open ? 1 : 0)\n";
        let u = upgrade(src).unwrap();
        assert!(u.source.contains("plot(bool(x) ? 1 : 0)"), "{}", u.source);
        assert!(
            u.source.contains("plot(bool(x) and close > open ? 1 : 0)"),
            "{}",
            u.source
        );
        assert!(crate::compile(src).is_ok());
    }

    #[test]
    fn numbers_passed_or_negated_as_conditions_get_bool() {
        let src = "//@version=5\nindicator(\"T\")\nph = ta.pivothigh(2, 2)\n\
                   x = ta.valuewhen(ph, high[2], 0) + ta.valuewhen(source = low, condition = ph, occurrence = 1)\n\
                   plot(not ph ? x : ta.barssince(ph))\n";
        let u = upgrade(src).unwrap();
        for want in [
            "ta.valuewhen(bool(ph), high[2], 0)",
            "condition = bool(ph)",
            "not bool(ph)",
            "ta.barssince(bool(ph))",
        ] {
            assert!(u.source.contains(want), "{want}: {}", u.source);
        }
        assert!(crate::compile(src).is_ok());
    }

    #[test]
    fn old_names_of_label_styles_and_bar_index() {
        let src = "//@version=4\nstudy(\"T\")\nlabel.new(n, high, style=label.style_labelup)\n\
                   label.new(n, low, style=label.style_labeldown)\n";
        let u = upgrade(src).unwrap();
        assert!(
            u.source
                .contains("label.new(bar_index, high, style=label.style_label_up)")
        );
        assert!(u.source.contains("label.style_label_down"));
        assert!(crate::compile(src).is_ok());
        // A script's own `n` stays.
        let own = "//@version=4\nstudy(\"T\")\nn = 5\nplot(sma(close, n))\n";
        assert!(upgrade(own).unwrap().source.contains("ta.sma(close, n)"));
    }

    #[test]
    fn spans_map_back_to_the_original() {
        let src = "//@version=4\nstudy(\"T\")\nplot(sma(close, 14) + nope)\n";
        let d = crate::compile(src).unwrap_err();
        let at = src.find("nope").unwrap() as u32;
        assert_eq!(
            d[0].span,
            Span {
                start: at,
                end: at + 4
            }
        );
    }
}
