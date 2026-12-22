//! Resolver and type checker. Resolves names to slots, infers types and
//! qualifiers, resolves built-in overloads against the registry, folds
//! constants and lowers the AST to the IR in [`crate::ir`].
//!
//! User functions are generic in Pine: each distinct combination of argument
//! types and qualifiers gets its own checked instance (cached), while every
//! call site gets its own runtime state.

mod coll;
mod modules;
mod request;

pub(crate) use request::MAX_REQUESTS;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::Span;
use crate::alert::{AlertConditionInfo, AlertFreq};
use crate::ast::{self, BinaryOp, ExprKind, StmtKind, UnaryOp};
use crate::builtins::{BVar, Builtin, Impl, PSpec, RPat, TPat, VarImpl, registry};
use crate::collections::ops;
use crate::drawing::{self, ObjKind};
use crate::ir::{Block, Expr, FnIr, Mode, SiteKind, SlotInfo, Stmt, UdtInfo};
use crate::output::{InputInfo, InputKind, OutputKind, PlotInfo, Prop, ScriptInfo};
use crate::span::Diagnostic;
use crate::state::length_params;
use crate::stdlib;
use crate::strategy::StrategyProps;
use crate::types::{QType, Qual, Ty, Value};

/// A compiled script, ready to be run by [`crate::Runtime`].
#[derive(Clone, Debug)]
pub struct Program {
    pub(crate) main: FnIr,
    pub(crate) fns: Vec<FnIr>,
    pub(crate) info: ScriptInfo,
    pub(crate) inputs: Vec<InputDef>,
    /// Maps spans back to the original source of an upgraded v4/v5 script.
    pub(crate) map: Option<crate::upgrade::SourceMap>,
    /// User-defined types, by type id.
    pub(crate) udts: Vec<UdtInfo>,
    /// Member titles of each enum, by enum id.
    pub(crate) enums: Vec<Vec<Arc<str>>>,
    /// Source ranges of imported libraries and the `import` each maps to.
    pub(crate) libs: Vec<modules::LibSpan>,
    /// Some `request.*` expression contains another request.
    pub(crate) nested_requests: bool,
}

impl Program {
    /// Script metadata: `indicator()` arguments, inputs and outputs.
    pub fn info(&self) -> &ScriptInfo {
        &self.info
    }

    /// Whether the script was upgraded from Pine v4/v5 (see [`crate::upgrade`]).
    pub fn upgraded(&self) -> bool {
        self.map.is_some()
    }

    /// Maps a span of the compiled (upgraded) source to the original one.
    pub(crate) fn orig(&self, s: crate::Span) -> crate::Span {
        let s = modules::LibSpan::map(&self.libs, s);
        self.map.as_ref().map_or(s, |m| m.span(s))
    }

    /// Whether spans from the runtime need [`Program::orig`].
    pub(crate) fn maps_spans(&self) -> bool {
        self.map.is_some() || !self.libs.is_empty()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct InputDef {
    pub kind: InputKind,
    pub defval: Value,
    pub options: Vec<Value>,
}

/// A checked version of a user function: name, overload, argument types and
/// which arguments are integer quotients.
type InstanceKey = (String, usize, Vec<QType>, Vec<bool>);

#[derive(Clone, Debug)]
struct Sym {
    slot: u32,
    qt: QType,
    known: Option<Value>,
    is_const: bool,
    explicit_qual: Option<Qual>,
    /// Holds the quotient of two integers (see [`Checker::quotients`]).
    quotient: bool,
}

#[derive(Default)]
struct FnCtx {
    slots: Vec<SlotInfo>,
    sites: Vec<SiteKind>,
    scopes: Vec<HashMap<String, Sym>>,
    loops: u32,
    depth: u32,
    is_main: bool,
}

type Typed = (Expr, QType);
type Arg = (Option<String>, Expr, QType, Span);

pub(crate) struct Checker<'a> {
    src: &'a str,
    diags: Vec<Diagnostic>,
    /// User functions and methods by name (several = overloads).
    user_fns: HashMap<String, Vec<&'a ast::FnDef>>,
    types: coll::Types,
    /// The module being checked: 0 = the script, `i + 1` = `libs[i]`.
    module: u32,
    mods: Vec<modules::ModC>,
    /// Module of every user function definition (by address).
    def_module: HashMap<usize, u32>,
    /// Keys of exported functions, types, enums and constants.
    exported: HashSet<String>,
    /// Library globals importing scripts cannot use, with the reason.
    unavailable: HashMap<String, String>,
    libs: &'a [crate::libraries::Loaded],
    /// Length of the script's own source; larger spans are library code.
    main_len: u32,
    /// > 0 while checking code that must follow the export rules.
    export_rules: u32,
    instances: HashMap<InstanceKey, (u32, QType)>,
    fns: Vec<Option<FnIr>>,
    ctxs: Vec<FnCtx>,
    in_progress: Vec<String>,
    /// Expressions and arguments that are a quotient of integers, also through
    /// a variable or a function parameter. Built-ins accept them where they
    /// want an `int` and truncate: `ta.wma(x, len / 2)`.
    quotients: HashSet<Span>,
    reassigned: HashSet<String>,
    info: ScriptInfo,
    inputs: Vec<InputDef>,
    declared: bool,
    /// First use of a `strategy.*` function or variable.
    strategy_used: Option<Span>,
    /// `request.*` calls checked so far (limit: `request::MAX_REQUESTS`).
    req_count: u32,
    /// A `request.*` call (or a call of a function with one) was checked; reset
    /// around the parts of the script that need to know.
    req_seen: bool,
    /// Functions (by id) that make requests.
    req_fns: HashSet<u32>,
    /// Some request's expression contains another request.
    nested_requests: bool,
}

/// Checks a parsed script and lowers it to a [`Program`].
pub(crate) fn check<'a>(
    src: &'a str,
    main_len: usize,
    script: &'a ast::Script,
    libs: &'a crate::libraries::LoadedSet,
) -> (Option<Program>, Vec<Diagnostic>) {
    let mut c = Checker {
        src,
        diags: Vec::new(),
        user_fns: HashMap::new(),
        types: coll::Types::default(),
        module: 0,
        mods: Vec::new(),
        def_module: HashMap::new(),
        exported: HashSet::new(),
        unavailable: HashMap::new(),
        libs: &libs.libs,
        main_len: u32::try_from(main_len).unwrap_or(u32::MAX),
        export_rules: 0,
        instances: HashMap::new(),
        fns: Vec::new(),
        ctxs: vec![FnCtx {
            scopes: vec![HashMap::new()],
            is_main: true,
            ..FnCtx::default()
        }],
        in_progress: Vec::new(),
        quotients: HashSet::new(),
        reassigned: HashSet::new(),
        info: ScriptInfo::default(),
        inputs: Vec::new(),
        declared: false,
        strategy_used: None,
        req_count: 0,
        req_seen: false,
        req_fns: HashSet::new(),
        nested_requests: false,
    };
    let mut stmts = c.load_modules(script, libs);
    collect_reassigned(&script.stmts, &mut c.reassigned);
    c.register_types(&script.stmts);
    for s in &script.stmts {
        if let Some((st, _)) = c.stmt(s, Want::No) {
            stmts.push(st);
        }
    }
    if !c.declared && c.diags.is_empty() {
        c.err(
            Span::default(),
            "Script must have an 'indicator()', 'strategy()' or 'library()' declaration statement"
                .to_owned(),
        );
    }
    if c.mods[0].is_library && c.declared {
        c.check_exports(script);
    }
    if let Some(span) = c.strategy_used
        && c.declared
        && c.info.strategy.is_none()
    {
        c.err(
            span,
            "'strategy.*' functions and variables can only be used in strategies \
             (scripts declared with 'strategy()')"
                .to_owned(),
        );
    }
    let ctx = c.ctxs.pop().unwrap_or_default();
    let main = FnIr {
        params: Vec::new(),
        slots: ctx.slots,
        sites: ctx.sites,
        body: Block { stmts, tail: None },
    };
    let mut diags = std::mem::take(&mut c.diags);
    diags.sort_by_key(|d| (d.span.start, d.span.end));
    if !diags.is_empty() {
        return (None, diags);
    }
    let libs = c.lib_spans();
    let nested_requests = c.nested_requests;
    let fns = c.fns.into_iter().flatten().collect();
    let prog = Program {
        main,
        fns,
        info: c.info,
        inputs: c.inputs,
        map: None,
        udts: c.types.udt_infos(),
        enums: c.types.enum_titles(),
        libs,
        nested_requests,
    };
    (Some(prog), diags)
}

fn collect_reassigned(stmts: &[ast::Stmt], out: &mut HashSet<String>) {
    for s in stmts {
        match &s.kind {
            StmtKind::Assign(a) => {
                if let ExprKind::Ident(n) = &a.target.kind {
                    out.insert(n.clone());
                }
                walk_expr(&a.value, out);
            }
            StmtKind::VarDecl(d) => walk_expr(&d.init, out),
            StmtKind::TupleDecl(d) => walk_expr(&d.init, out),
            StmtKind::FnDef(f) => collect_reassigned(&f.body.stmts, out),
            StmtKind::Expr(e) => walk_expr(e, out),
            _ => {}
        }
    }
}

fn walk_expr(e: &ast::Expr, out: &mut HashSet<String>) {
    match &e.kind {
        ExprKind::If {
            branches,
            else_body,
        } => {
            for b in branches {
                collect_reassigned(&b.body.stmts, out);
            }
            if let Some(b) = else_body {
                collect_reassigned(&b.stmts, out);
            }
        }
        ExprKind::Switch { arms, .. } => {
            for a in arms {
                collect_reassigned(&a.body.stmts, out);
            }
        }
        ExprKind::For { body, .. }
        | ExprKind::ForIn { body, .. }
        | ExprKind::While { body, .. } => collect_reassigned(&body.stmts, out),
        _ => {}
    }
}

fn dotted(e: &ast::Expr) -> Option<String> {
    match &e.kind {
        ExprKind::Ident(n) => Some(n.clone()),
        ExprKind::Field { base, field } => Some(format!("{}.{}", dotted(base)?, field.name)),
        _ => None,
    }
}

fn tpat_name(p: TPat) -> &'static str {
    match p {
        TPat::Int => "int",
        TPat::Float => "float",
        TPat::Bool => "bool",
        TPat::Str => "string",
        TPat::StrInt => "string/int",
        TPat::Color => "color",
        TPat::Plot => "plot",
        TPat::Hline => "hline",
        TPat::Obj(k) => k.name(),
        TPat::ObjArray(k) => match k {
            ObjKind::Line => "array<line>",
            ObjKind::Label => "array<label>",
            ObjKind::Box => "array<box>",
            ObjKind::Table => "array<table>",
            ObjKind::Polyline => "array<polyline>",
            ObjKind::Linefill => "array<linefill>",
            ObjKind::ChartPoint => "array<chart.point>",
        },
        TPat::FloatArray => "array<float>",
        TPat::T | TPat::Any => "any",
    }
}

fn tpat_ty(p: TPat, t: &Option<Ty>) -> Ty {
    match p {
        TPat::Int => Ty::Int,
        TPat::Float => Ty::Float,
        TPat::Bool => Ty::Bool,
        TPat::Str | TPat::StrInt => Ty::Str,
        TPat::Color => Ty::Color,
        TPat::Plot => Ty::Plot,
        TPat::Hline => Ty::Hline,
        TPat::Obj(k) => Ty::Obj(k),
        TPat::ObjArray(k) => Ty::Array(Box::new(Ty::Obj(k))),
        TPat::FloatArray => Ty::Array(Box::new(Ty::Float)),
        TPat::T => t.clone().unwrap_or(Ty::Float),
        TPat::Any => Ty::Na,
    }
}

/// Checks that an argument of type `a` fits `p`; returns the promotion cost.
fn tmatch(p: TPat, a: &Ty, t: &mut Option<Ty>) -> Option<u32> {
    let ok = |want: Ty| -> Option<u32> {
        if *a == want || *a == Ty::Na {
            Some(0)
        } else if want == Ty::Float && *a == Ty::Int {
            Some(1)
        } else {
            None
        }
    };
    match p {
        TPat::Any => Some(0),
        TPat::StrInt => matches!(a, Ty::Str | Ty::Int | Ty::Na).then_some(0),
        // `label.new(na, na, …)` means coordinates, not a point.
        TPat::Obj(_) if *a == Ty::Na => Some(1),
        TPat::T => {
            if matches!(a, Ty::Void | Ty::Tuple(_) | Ty::Plot | Ty::Hline) {
                return None;
            }
            *t = match t {
                None => Some(a.clone()),
                Some(prev) => Some(Ty::unify(prev, a)?),
            };
            Some(0)
        }
        _ => ok(tpat_ty(p, &None)),
    }
}

/// Inserts an `int` → `float` conversion where needed (and truncates the
/// quotients that [`Checker::bind`] accepts as integers).
fn coerce(e: Expr, from: &Ty, to: &Ty) -> Expr {
    if *to == Ty::Int && *from == Ty::Float {
        return match e {
            Expr::Lit(Value::Float(x)) if x.is_finite() => Expr::Lit(Value::Int(x as i64)),
            e => Expr::ToInt(Box::new(e)),
        };
    }
    if *to == Ty::Float && *from == Ty::Int {
        match e {
            Expr::Lit(Value::Int(i)) => Expr::Lit(Value::Float(i as f64)),
            e => Expr::ToFloat(Box::new(e)),
        }
    } else {
        e
    }
}

fn known_of(e: &Expr) -> Option<Value> {
    match e {
        Expr::Lit(v) => Some(v.clone()),
        Expr::Output {
            id,
            kind: OutputKind::Plot | OutputKind::Hline,
            ..
        } => Some(Value::Id(*id)),
        _ => None,
    }
}

fn lit_ty(v: &Value) -> Ty {
    match v {
        Value::Na => Ty::Na,
        Value::Bool(_) => Ty::Bool,
        Value::Int(_) => Ty::Int,
        Value::Float(_) => Ty::Float,
        Value::Str(_) => Ty::Str,
        Value::Color(_) => Ty::Color,
        _ => Ty::Void,
    }
}

/// Values of an output that change per bar, and its colour arguments.
/// The parameters of a gradient `fill()`.
const GRADIENT: (&[&str], &[&str]) = (
    &["top_value", "bottom_value"],
    &["top_color", "bottom_color"],
);

fn output_params(kind: OutputKind) -> (&'static [&'static str], &'static [&'static str]) {
    match kind {
        OutputKind::Plot => (&["series"], &["color"]),
        OutputKind::Shape | OutputKind::Char => (&["series"], &["color", "textcolor"]),
        OutputKind::Arrow => (&["series"], &["colorup", "colordown"]),
        OutputKind::Candle => (
            &["open", "high", "low", "close"],
            &["color", "wickcolor", "bordercolor"],
        ),
        OutputKind::Bar => (&["open", "high", "low", "close"], &["color"]),
        OutputKind::Hline => (&["price"], &["color"]),
        OutputKind::Fill | OutputKind::Bgcolor | OutputKind::Barcolor => (&[], &["color"]),
    }
}

impl<'a> Checker<'a> {
    fn err(&mut self, span: Span, message: String) {
        let d = self.locate(span, message);
        self.diags.push(d);
    }

    fn ctx(&mut self) -> &mut FnCtx {
        // The main context is never popped while checking.
        let last = self.ctxs.len() - 1;
        &mut self.ctxs[last]
    }

    fn at_global_scope(&self) -> bool {
        self.ctxs.len() == 1 && self.ctxs[0].depth == 0
    }

    fn alloc_slot(&mut self, mode: Mode) -> u32 {
        let ctx = self.ctx();
        ctx.slots.push(SlotInfo { mode, hist: false });
        (ctx.slots.len() - 1) as u32
    }

    fn alloc_site(&mut self, kind: SiteKind) -> u32 {
        let ctx = self.ctx();
        ctx.sites.push(kind);
        (ctx.sites.len() - 1) as u32
    }

    fn declare(&mut self, name: &ast::Ident, sym: Sym) {
        if name.name == "_" {
            return;
        }
        let key = self.key(&name.name);
        let scope = self.ctx().scopes.last_mut();
        if let Some(scope) = scope {
            if scope.contains_key(&key) {
                let msg = format!("'{}' is already defined", name.name);
                self.err(name.span, msg);
                return;
            }
            scope.insert(key, sym);
        }
    }

    /// Finds a user variable: `(symbol, is_global_from_function)`.
    fn lookup(&self, name: &str) -> Option<(Sym, bool)> {
        let name = &*self.key(name);
        let ctx = self.ctxs.last()?;
        for scope in ctx.scopes.iter().rev() {
            if let Some(s) = scope.get(name) {
                return Some((s.clone(), false));
            }
        }
        if !ctx.is_main
            && let Some(s) = self.ctxs[0].scopes.first().and_then(|g| g.get(name))
        {
            return Some((s.clone(), true));
        }
        None
    }

    fn type_ref(&mut self, t: &ast::TypeRef) -> Option<Ty> {
        match self.resolve_type(t) {
            Ok(ty) => Some(ty),
            Err(m) => {
                self.err(t.span, m);
                None
            }
        }
    }

    // ---------- statements ----------

    /// `want` says whether an expression statement's value is used (it is the
    /// last statement of a block with a value).
    fn stmt(&mut self, s: &'a ast::Stmt, want: Want) -> Option<(Stmt, Option<QType>)> {
        match &s.kind {
            StmtKind::VarDecl(d) => self.var_decl(d),
            StmtKind::TupleDecl(d) => self.tuple_decl(d, s.span),
            StmtKind::Assign(a) => self.assign(a, s.span),
            StmtKind::FnDef(f) => {
                if !self.at_global_scope() {
                    self.err(
                        f.name.span,
                        "Functions can only be declared in the global scope".to_owned(),
                    );
                } else if f.export && !self.mods[self.module as usize].is_library {
                    self.err(
                        f.name.span,
                        "'export' is only allowed in libraries".to_owned(),
                    );
                } else if f.method && f.params.first().is_none_or(|p| p.ty.is_none()) {
                    let msg = format!(
                        "The first parameter of method '{}' must have a type, e.g. 'method {}(array<float> this)'",
                        f.name.name, f.name.name
                    );
                    self.err(f.name.span, msg);
                } else if self.same_signature_defined(f) {
                    let msg = format!(
                        "Function '{}' is already defined with the same parameters",
                        f.name.name
                    );
                    self.err(f.name.span, msg);
                } else {
                    self.register_fn(f);
                }
                None
            }
            // Registered before the statements (`register_types`).
            StmtKind::TypeDef(_) | StmtKind::EnumDef(_) => None,
            StmtKind::Import(_) => {
                if !self.at_global_scope() {
                    self.err(
                        s.span,
                        "'import' is only allowed in the global scope".to_owned(),
                    );
                }
                // Resolved before checking (`load_modules`).
                None
            }
            StmtKind::Break | StmtKind::Continue => {
                if self.ctxs.last().is_some_and(|c| c.loops == 0) {
                    self.err(
                        s.span,
                        "'break' and 'continue' can only be used inside a loop".to_owned(),
                    );
                    return None;
                }
                Some((
                    if matches!(s.kind, StmtKind::Break) {
                        Stmt::Break
                    } else {
                        Stmt::Continue
                    },
                    None,
                ))
            }
            StmtKind::Expr(e) => {
                let (e, qt) = self.expr_ctx(e, want)?;
                Some((Stmt::Expr(e), Some(qt)))
            }
        }
    }

    fn var_decl(&mut self, d: &'a ast::VarDecl) -> Option<(Stmt, Option<QType>)> {
        if d.export {
            self.check_export_const(d);
        }
        let (init, iqt) = self.expr(&d.init)?;
        let declared = match &d.ty {
            Some(t) => Some(self.type_ref(t)?),
            None => None,
        };
        let ty = match declared {
            Some(t) => {
                if !t.accepts(&iqt.ty) {
                    let msg = format!(
                        "Cannot assign a value of type '{iqt}' to variable '{}' declared as '{t}'",
                        d.name.name
                    );
                    self.err(d.init.span, msg);
                    return None;
                }
                t
            }
            None => match iqt.ty {
                Ty::Na => {
                    let msg = format!(
                        "Value with NA type cannot be assigned to a variable that was defined \
                         without type keyword; declare it as e.g. 'float {} = na'",
                        d.name.name
                    );
                    self.err(d.init.span, msg);
                    return None;
                }
                Ty::Void | Ty::Tuple(_) => {
                    let msg = format!(
                        "Cannot assign a value of type '{}' to variable '{}'",
                        iqt.ty, d.name.name
                    );
                    self.err(d.init.span, msg);
                    return None;
                }
                ref t => t.clone(),
            },
        };
        let init = coerce(init, &iqt.ty, &ty);
        let mode = match d.mode {
            Some(ast::DeclMode::Var) => Mode::Var,
            Some(ast::DeclMode::Varip) => Mode::Varip,
            None => Mode::Normal,
        };
        let reassigned = self.reassigned.contains(&self.key(&d.name.name));
        let explicit = d.qualifier.map(Qual::from);
        let quotient = !reassigned && self.quotients.contains(&d.init.span);
        // A `var` that is never reassigned keeps its first value, so a constant
        // (or an input) in it stays one.
        let mut qual = if reassigned { Qual::Series } else { iqt.qual };
        if let Some(eq) = explicit {
            if iqt.qual > eq {
                let msg = format!(
                    "Cannot assign a '{iqt}' value to the '{eq} {ty}' variable '{}'",
                    d.name.name
                );
                self.err(d.init.span, msg);
                return None;
            }
            if mode == Mode::Normal {
                qual = eq;
            }
        }
        let known = if (qual == Qual::Const && !reassigned) || matches!(init, Expr::Output { .. }) {
            known_of(&init)
        } else {
            None
        };
        let slot = self.alloc_slot(mode);
        let qt = QType::new(qual, ty);
        self.declare(
            &d.name,
            Sym {
                slot,
                qt: qt.clone(),
                known,
                is_const: explicit == Some(Qual::Const),
                explicit_qual: explicit,
                quotient,
            },
        );
        Some((Stmt::Decl { slot, mode, init }, Some(qt)))
    }

    fn tuple_decl(&mut self, d: &'a ast::TupleDecl, span: Span) -> Option<(Stmt, Option<QType>)> {
        let (init, qt) = self.expr(&d.init)?;
        let Ty::Tuple(items) = &qt.ty else {
            let msg = format!(
                "Cannot destructure a value of type '{}'; a tuple is expected",
                qt.ty
            );
            self.err(d.init.span, msg);
            return None;
        };
        if items.len() != d.names.len() {
            let msg = format!(
                "The tuple has {} values but {} variables are declared",
                items.len(),
                d.names.len()
            );
            self.err(span, msg);
            return None;
        }
        let mut slots = Vec::new();
        for (name, ty) in d.names.iter().zip(items.clone()) {
            if name.name == "_" {
                slots.push(None);
                continue;
            }
            let ty = if ty == Ty::Na { Ty::Float } else { ty };
            let qual = if self.reassigned.contains(&self.key(&name.name)) {
                Qual::Series
            } else {
                qt.qual
            };
            let slot = self.alloc_slot(Mode::Normal);
            self.declare(
                name,
                Sym {
                    slot,
                    qt: QType::new(qual, ty),
                    known: None,
                    is_const: false,
                    explicit_qual: None,
                    quotient: false,
                },
            );
            slots.push(Some(slot));
        }
        Some((Stmt::Tuple { slots, init, span }, None))
    }

    fn assign(&mut self, a: &'a ast::Assign, span: Span) -> Option<(Stmt, Option<QType>)> {
        let name = match &a.target.kind {
            ExprKind::Ident(name) => name,
            ExprKind::Field { base, field } => return self.set_field(base, field, a, span),
            _ => {
                self.err(
                    a.target.span,
                    "Only variables and object fields can be reassigned".to_owned(),
                );
                return None;
            }
        };
        let Some((sym, global)) = self.lookup(name) else {
            self.err(a.target.span, format!("Undeclared identifier '{name}'"));
            return None;
        };
        if global {
            self.err(
                a.target.span,
                format!("Cannot modify global variable '{name}' in function"),
            );
            return None;
        }
        if sym.is_const {
            self.err(
                a.target.span,
                format!("Cannot modify the const variable '{name}'"),
            );
            return None;
        }
        let (value, vqt) = self.expr(&a.value)?;
        let op = assign_op(a.op);
        let result_ty = match op {
            None => vqt.ty.clone(),
            Some(op) => self.binary_ty(op, &sym.qt.ty, &vqt.ty, span)?,
        };
        if !sym.qt.ty.accepts(&result_ty) {
            let msg = format!(
                "Cannot assign a value of type '{}' to variable '{name}' of type '{}'",
                result_ty, sym.qt.ty
            );
            self.err(a.value.span, msg);
            return None;
        }
        if let Some(eq) = sym.explicit_qual
            && vqt.qual > eq
        {
            let msg = format!("Cannot assign a '{vqt}' value to the '{eq}' variable '{name}'");
            self.err(a.value.span, msg);
            return None;
        }
        let value = if op.is_none() {
            coerce(value, &vqt.ty, &sym.qt.ty)
        } else {
            value
        };
        Some((
            Stmt::Assign {
                slot: sym.slot,
                op,
                value,
                span,
            },
            Some(sym.qt),
        ))
    }

    /// Checks a block in a new scope. Returns the block and its value type;
    /// `want` applies to its last statement.
    fn block(&mut self, b: &'a ast::Block, want: Want) -> (Block, QType) {
        {
            let ctx = self.ctx();
            ctx.scopes.push(HashMap::new());
            ctx.depth += 1;
        }
        let mut stmts = Vec::new();
        let mut last_qt = None;
        for (i, s) in b.stmts.iter().enumerate() {
            let want = if i + 1 == b.stmts.len() {
                want
            } else {
                Want::No
            };
            match self.stmt(s, want) {
                Some((st, qt)) => {
                    last_qt = qt;
                    stmts.push(st);
                }
                None => last_qt = None,
            }
        }
        {
            let ctx = self.ctx();
            ctx.scopes.pop();
            ctx.depth -= 1;
        }
        let void = QType::new(Qual::Const, Ty::Void);
        let tail = match (stmts.last(), &last_qt) {
            (Some(Stmt::Expr(_)), Some(_)) => match stmts.pop() {
                Some(Stmt::Expr(e)) => Some(Box::new(e)),
                _ => None,
            },
            (Some(Stmt::Decl { slot, .. } | Stmt::Assign { slot, .. }), Some(_)) => {
                Some(Box::new(Expr::Local(*slot)))
            }
            _ => None,
        };
        let qt = if tail.is_some() {
            last_qt.unwrap_or(void)
        } else {
            void
        };
        (Block { stmts, tail }, qt)
    }

    // ---------- expressions ----------

    fn expr(&mut self, e: &'a ast::Expr) -> Option<Typed> {
        self.expr_ctx(e, Want::Yes)
    }

    fn cond(&mut self, e: &'a ast::Expr) -> Option<Typed> {
        let (c, qt) = self.expr(e)?;
        if !matches!(qt.ty, Ty::Bool | Ty::Na) {
            let msg = format!(
                "Cannot use a value of type '{qt}' as a condition; a 'bool' is expected \
                 (numbers are not implicitly converted to bool in v6)"
            );
            self.err(e.span, msg);
            return None;
        }
        Some((c, qt))
    }

    fn expr_ctx(&mut self, e: &'a ast::Expr, want: Want) -> Option<Typed> {
        let c = |v: Value| {
            let ty = lit_ty(&v);
            Some((Expr::Lit(v), QType::new(Qual::Const, ty)))
        };
        match &e.kind {
            ExprKind::Na => c(Value::Na),
            ExprKind::Bool(b) => c(Value::Bool(*b)),
            ExprKind::Int(i) => c(Value::Int(*i)),
            ExprKind::Float(f) => c(Value::Float(*f)),
            ExprKind::Str(s) => c(Value::str(s)),
            ExprKind::Color(col) => c(Value::Color(*col)),
            ExprKind::Ident(name) => self.ident(name, e.span),
            ExprKind::Field { base, field } => {
                if let Some(path) = dotted(e) {
                    if let Some((m, rest)) = self.alias_target(&path) {
                        return self.imported_value(m, rest, e.span);
                    }
                    let head = path.split('.').next().unwrap_or("");
                    if let Some(v) = registry().vars.get(path.as_str())
                        && self.namespace_field(head)
                    {
                        if matches!(v.imp, VarImpl::Strat(_)) {
                            self.strategy_used.get_or_insert(e.span);
                        }
                        return Some(self.builtin_var(v));
                    }
                    let is_value = self.lookup(head).is_some()
                        || self.types.enum_ids.contains_key(&self.key(head))
                        || !matches!(base.kind, ExprKind::Ident(_));
                    if !is_value {
                        let msg = crate::builtins_ext::unsupported_var(&path)
                            .unwrap_or_else(|| format!("Unknown built-in variable '{path}'"));
                        self.err(e.span, msg);
                        return None;
                    }
                }
                self.field_expr(base, field, e.span)
            }
            ExprKind::Call {
                callee,
                type_args,
                args,
            } => self.call(callee, type_args, args, e.span),
            ExprKind::Index { base, offset } => self.index(base, offset, e.span),
            ExprKind::Unary { op, operand } => {
                let (x, qt) = self.expr(operand)?;
                match op {
                    UnaryOp::Not => {
                        if !matches!(qt.ty, Ty::Bool | Ty::Na) {
                            let msg = format!("Cannot apply 'not' to a value of type '{qt}'");
                            self.err(operand.span, msg);
                            return None;
                        }
                        if let Expr::Lit(v) = &x {
                            return c(Value::Bool(!v.truthy()));
                        }
                        Some((Expr::Not(Box::new(x)), QType::new(qt.qual, Ty::Bool)))
                    }
                    UnaryOp::Neg | UnaryOp::Plus => {
                        if !matches!(qt.ty, Ty::Int | Ty::Float | Ty::Na) {
                            let msg =
                                format!("Cannot apply unary '{op}' to a value of type '{qt}'");
                            self.err(e.span, msg);
                            return None;
                        }
                        if *op == UnaryOp::Plus {
                            return Some((x, qt));
                        }
                        if let Expr::Lit(v) = &x {
                            let v = stdlib::neg(v);
                            return Some((Expr::Lit(v), qt));
                        }
                        Some((Expr::Neg(Box::new(x)), qt))
                    }
                }
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let (l, lq) = self.expr(lhs)?;
                let (r, rq) = self.expr(rhs)?;
                if matches!(op, BinaryOp::And | BinaryOp::Or) {
                    for (q, sp) in [(&lq, lhs.span), (&rq, rhs.span)] {
                        if !matches!(q.ty, Ty::Bool | Ty::Na) {
                            let msg = format!(
                                "Cannot apply '{op}' to a value of type '{q}'; a 'bool' is expected"
                            );
                            self.err(sp, msg);
                            return None;
                        }
                    }
                }
                let ty = self.binary_ty(*op, &lq.ty, &rq.ty, e.span)?;
                let whole = |c: &Self, q: &QType, e: &ast::Expr| {
                    q.ty == Ty::Int || c.quotients.contains(&e.span)
                };
                let quotient =
                    *op == BinaryOp::Div && whole(self, &lq, lhs) && whole(self, &rq, rhs);
                self.set_quotient(e.span, quotient);
                let qual = lq.qual.max(rq.qual);
                if let (Expr::Lit(a), Expr::Lit(b)) = (&l, &r)
                    && let Ok(v) = stdlib::binary(*op, a, b)
                {
                    let v = if ty == Ty::Float && matches!(v, Value::Int(_)) {
                        Value::Float(v.f64())
                    } else {
                        v
                    };
                    return Some((Expr::Lit(v), QType::new(qual, ty)));
                }
                Some((
                    Expr::Binary {
                        op: *op,
                        lhs: Box::new(l),
                        rhs: Box::new(r),
                        span: e.span,
                    },
                    QType::new(qual, ty),
                ))
            }
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => {
                let (cnd, cq) = self.cond(cond)?;
                let (a, aq) = self.expr(then)?;
                let (b, bq) = self.expr(otherwise)?;
                let Some(ty) = Ty::unify(&aq.ty, &bq.ty) else {
                    let msg = format!(
                        "The branches of '?:' have incompatible types '{}' and '{}'",
                        aq.ty, bq.ty
                    );
                    self.err(e.span, msg);
                    return None;
                };
                let qual = cq.qual.max(aq.qual).max(bq.qual);
                let (a, b) = (coerce(a, &aq.ty, &ty), coerce(b, &bq.ty, &ty));
                if let Expr::Lit(v) = &cnd {
                    return Some((if v.truthy() { a } else { b }, QType::new(qual, ty)));
                }
                Some((
                    Expr::Ternary(Box::new(cnd), Box::new(a), Box::new(b)),
                    QType::new(qual, ty),
                ))
            }
            ExprKind::Tuple(items) => {
                let mut exprs = Vec::new();
                let mut tys = Vec::new();
                let mut qual = Qual::Const;
                for it in items {
                    let (x, q) = self.expr(it)?;
                    if matches!(q.ty, Ty::Tuple(_) | Ty::Void) {
                        self.err(it.span, "Tuples cannot be nested".to_owned());
                        return None;
                    }
                    qual = qual.max(q.qual);
                    tys.push(q.ty);
                    exprs.push(x);
                }
                Some((Expr::Tuple(exprs), QType::new(qual, Ty::Tuple(tys))))
            }
            ExprKind::If {
                branches,
                else_body,
            } => {
                let mut out = Vec::new();
                let mut parts = Vec::new();
                let mut qual = Qual::Const;
                for br in branches {
                    let (c, cq) = self.cond(&br.cond)?;
                    qual = qual.max(cq.qual);
                    let (b, bq) = self.block(&br.body, want);
                    parts.push((bq, br.body.span));
                    out.push((c, b));
                }
                let mut else_b = else_body.as_ref().map(|b| {
                    let (b2, q) = self.block(b, want);
                    parts.push((q, b.span));
                    b2
                });
                let ty = self.unify_blocks(&parts, else_body.is_none(), want, e.span)?;
                let mut blocks: Vec<&mut Block> = out.iter_mut().map(|(_, b)| b).collect();
                if let Some(b) = else_b.as_mut() {
                    blocks.push(b);
                }
                for (b, (q, _)) in blocks.into_iter().zip(&parts) {
                    qual = qual.max(q.qual);
                    coerce_tail(b, &q.ty, &ty);
                }
                let qual = if ty == Ty::Void {
                    Qual::Const
                } else {
                    qual.max(Qual::Simple)
                };
                Some((
                    Expr::If {
                        branches: out,
                        else_body: else_b,
                    },
                    QType::new(qual, ty),
                ))
            }
            ExprKind::Switch { subject, arms } => {
                let subj = match subject {
                    Some(s) => Some(self.expr(s)?),
                    None => None,
                };
                let mut out = Vec::new();
                let mut parts = Vec::new();
                let mut has_default = false;
                let mut qual = subj.as_ref().map_or(Qual::Const, |(_, q)| q.qual);
                for arm in arms {
                    let pat = match (&arm.pattern, &subj) {
                        (None, _) => {
                            has_default = true;
                            None
                        }
                        (Some(p), Some((_, sq))) => {
                            let (x, pq) = self.expr(p)?;
                            if Ty::unify(&sq.ty, &pq.ty).is_none() {
                                let msg = format!(
                                    "The case value of type '{}' does not match the switch value of type '{}'",
                                    pq.ty, sq.ty
                                );
                                self.err(p.span, msg);
                                return None;
                            }
                            qual = qual.max(pq.qual);
                            Some(x)
                        }
                        (Some(p), None) => {
                            let (x, pq) = self.cond(p)?;
                            qual = qual.max(pq.qual);
                            Some(x)
                        }
                    };
                    let (b, bq) = self.block(&arm.body, want);
                    parts.push((bq, arm.span));
                    out.push((pat, b));
                }
                let ty = self.unify_blocks(&parts, !has_default, want, e.span)?;
                for ((_, b), (q, _)) in out.iter_mut().zip(&parts) {
                    qual = qual.max(q.qual);
                    coerce_tail(b, &q.ty, &ty);
                }
                Some((
                    Expr::Switch {
                        subject: subj.map(|(s, _)| Box::new(s)),
                        arms: out,
                    },
                    QType::new(
                        if ty == Ty::Void {
                            Qual::Const
                        } else {
                            qual.max(Qual::Simple)
                        },
                        ty,
                    ),
                ))
            }
            ExprKind::For {
                var,
                from,
                to,
                step,
                body,
            } => {
                let (f, fq) = self.numeric(from)?;
                let (t, tq) = self.numeric(to)?;
                let st = match step {
                    Some(s) => Some(self.numeric(s)?),
                    None => None,
                };
                let all_int = fq.ty != Ty::Float
                    && tq.ty != Ty::Float
                    && st.as_ref().is_none_or(|(_, q)| q.ty != Ty::Float);
                let ty = if all_int { Ty::Int } else { Ty::Float };
                self.ctx().scopes.push(HashMap::new());
                let slot = self.alloc_slot(Mode::Normal);
                self.declare(
                    var,
                    Sym {
                        slot,
                        qt: QType::new(Qual::Series, ty.clone()),
                        known: None,
                        is_const: false,
                        explicit_qual: None,
                        quotient: false,
                    },
                );
                self.ctx().loops += 1;
                let (b, bq) = self.block(body, want);
                self.ctx().loops -= 1;
                self.ctx().scopes.pop();
                Some((
                    Expr::For {
                        var: slot,
                        from: Box::new(coerce(f, &fq.ty, &ty)),
                        to: Box::new(coerce(t, &tq.ty, &ty)),
                        step: st.map(|(s, q)| Box::new(coerce(s, &q.ty, &ty))),
                        body: b,
                        span: e.span,
                    },
                    self.loop_qt(bq, want),
                ))
            }
            ExprKind::ForIn {
                pattern,
                iterable,
                body,
            } => {
                let (it, iq) = self.expr(iterable)?;
                if iq.ty.is_ref() {
                    let pair = matches!(pattern, ast::ForInPattern::Pair(..));
                    let (ity, ety) = self.for_in_types(&iq.ty, pair, iterable.span)?;
                    self.ctx().scopes.push(HashMap::new());
                    let index = match pattern {
                        ast::ForInPattern::Single(_) => None,
                        ast::ForInPattern::Pair(i, _) => Some(self.declare_loop_var(i, ity)),
                    };
                    let var_name = match pattern {
                        ast::ForInPattern::Single(x) | ast::ForInPattern::Pair(_, x) => x,
                    };
                    let slot = self.declare_loop_var(var_name, ety);
                    self.ctx().loops += 1;
                    let (b, bq) = self.block(body, want);
                    self.ctx().loops -= 1;
                    self.ctx().scopes.pop();
                    return Some((
                        Expr::ForIn {
                            index,
                            var: slot,
                            iter: Box::new(it),
                            body: b,
                        },
                        self.loop_qt(bq, want),
                    ));
                }
                let elem = match &iq.ty {
                    Ty::Tuple(items) => items.iter().try_fold(Ty::Na, |acc, t| Ty::unify(&acc, t)),
                    _ => None,
                };
                let Some(elem) = elem else {
                    let msg = format!(
                        "Cannot iterate over a value of type '{}'; 'for…in' needs an array, \
                         a matrix, a map or a tuple of one type",
                        iq.ty
                    );
                    self.err(iterable.span, msg);
                    return None;
                };
                let it = match (it, &iq.ty) {
                    (Expr::Tuple(xs), Ty::Tuple(tys)) => Expr::Tuple(
                        xs.into_iter()
                            .zip(tys)
                            .map(|(x, t)| coerce(x, t, &elem))
                            .collect(),
                    ),
                    (it, _) => it,
                };
                self.ctx().scopes.push(HashMap::new());
                let (idx_name, var_name) = match pattern {
                    ast::ForInPattern::Single(x) => (None, x),
                    ast::ForInPattern::Pair(i, x) => (Some(i), x),
                };
                let index = idx_name.map(|i| {
                    let slot = self.alloc_slot(Mode::Normal);
                    self.declare(
                        i,
                        Sym {
                            slot,
                            qt: QType::new(Qual::Series, Ty::Int),
                            known: None,
                            is_const: false,
                            explicit_qual: None,
                            quotient: false,
                        },
                    );
                    slot
                });
                let slot = self.alloc_slot(Mode::Normal);
                self.declare(
                    var_name,
                    Sym {
                        slot,
                        qt: QType::new(Qual::Series, elem),
                        known: None,
                        is_const: false,
                        explicit_qual: None,
                        quotient: false,
                    },
                );
                self.ctx().loops += 1;
                let (b, bq) = self.block(body, want);
                self.ctx().loops -= 1;
                self.ctx().scopes.pop();
                Some((
                    Expr::ForIn {
                        index,
                        var: slot,
                        iter: Box::new(it),
                        body: b,
                    },
                    self.loop_qt(bq, want),
                ))
            }
            ExprKind::While { cond, body } => {
                let (c, _) = self.cond(cond)?;
                self.ctx().loops += 1;
                let (b, bq) = self.block(body, want);
                self.ctx().loops -= 1;
                Some((
                    Expr::While {
                        cond: Box::new(c),
                        body: b,
                        span: e.span,
                    },
                    self.loop_qt(bq, want),
                ))
            }
        }
    }

    fn loop_qt(&self, body: QType, want: Want) -> QType {
        if want != Want::No && body.ty != Ty::Void {
            QType::new(Qual::Series, body.ty)
        } else {
            QType::new(Qual::Const, Ty::Void)
        }
    }

    fn numeric(&mut self, e: &'a ast::Expr) -> Option<Typed> {
        let (x, q) = self.expr(e)?;
        if !matches!(q.ty, Ty::Int | Ty::Float) {
            let msg = format!("A numeric value is expected here, got '{q}'");
            self.err(e.span, msg);
            return None;
        }
        Some((x, q))
    }

    fn unify_blocks(
        &mut self,
        parts: &[(QType, Span)],
        missing_else: bool,
        want: Want,
        span: Span,
    ) -> Option<Ty> {
        if want == Want::No {
            return Some(Ty::Void);
        }
        let mut ty = if missing_else {
            Ty::Na
        } else {
            parts.first()?.0.ty.clone()
        };
        for (q, _) in parts {
            if q.ty == Ty::Void {
                return Some(Ty::Void);
            }
            match Ty::unify(&ty, &q.ty) {
                Some(t) => ty = t,
                None if want == Want::Try => return Some(Ty::Void),
                None => {
                    let msg = format!("The blocks return incompatible types '{ty}' and '{}'", q.ty);
                    self.err(span, msg);
                    return None;
                }
            }
        }
        if ty == Ty::Na {
            ty = Ty::Float;
        }
        Some(ty)
    }

    fn binary_ty(&mut self, op: BinaryOp, a: &Ty, b: &Ty, span: Span) -> Option<Ty> {
        use BinaryOp::*;
        let num = |t: &Ty| matches!(t, Ty::Int | Ty::Float | Ty::Na);
        let ty = match op {
            And | Or => Some(Ty::Bool),
            Eq | Ne => Ty::unify(a, b).map(|_| Ty::Bool),
            Lt | Le | Gt | Ge => (num(a) && num(b)).then_some(Ty::Bool),
            Add if matches!(a, Ty::Str) || matches!(b, Ty::Str) => {
                (matches!(a, Ty::Str | Ty::Na) && matches!(b, Ty::Str | Ty::Na)).then_some(Ty::Str)
            }
            Div => (num(a) && num(b)).then_some(Ty::Float),
            Add | Sub | Mul | Rem => (num(a) && num(b)).then(|| {
                if *a == Ty::Int && *b == Ty::Int
                    || (*a == Ty::Int && *b == Ty::Na)
                    || (*a == Ty::Na && *b == Ty::Int)
                {
                    Ty::Int
                } else {
                    Ty::Float
                }
            }),
        };
        if ty.is_none() {
            self.err(
                span,
                format!("Cannot apply operator '{op}' to operands of type '{a}' and '{b}'"),
            );
        }
        ty
    }

    fn set_quotient(&mut self, span: Span, yes: bool) {
        if yes {
            self.quotients.insert(span);
        } else {
            self.quotients.remove(&span);
        }
    }

    fn ident(&mut self, name: &str, span: Span) -> Option<Typed> {
        if let Some((sym, global)) = self.lookup(name) {
            self.set_quotient(span, sym.quotient);
            if let Some(v) = &sym.known
                && (sym.qt.qual == Qual::Const || matches!(v, Value::Id(_)))
            {
                return Some((Expr::Lit(v.clone()), sym.qt));
            }
            let e = if global {
                Expr::Global(sym.slot)
            } else {
                Expr::Local(sym.slot)
            };
            return Some((e, sym.qt));
        }
        let reg = registry();
        if let Some(v) = reg.vars.get(name) {
            return Some(self.builtin_var(v));
        }
        if reg.fns.contains_key(name) || self.user_fns.contains_key(&self.key(name)) {
            self.err(span, format!("'{name}' is a function; call it with '()'"));
        } else if reg.is_namespace(name) {
            self.err(span, format!("'{name}' is a namespace, not a value"));
        } else {
            self.err(span, format!("Undeclared identifier '{name}'"));
        }
        None
    }

    /// `p.index`, `p.time`, `p.price` on a `chart.point` (`b` is the lowered point).
    pub(super) fn point_field(&mut self, b: Expr, bq: QType, field: &ast::Ident) -> Option<Typed> {
        let Some((f, ty)) = drawing::point_field(&field.name) else {
            let msg = format!(
                "'chart.point' has no field '{}'; use index, time or price",
                field.name
            );
            self.err(field.span, msg);
            return None;
        };
        Some((
            Expr::Call {
                f,
                name: "chart.point",
                args: vec![b],
                span: field.span,
            },
            QType::new(bq.qual, ty),
        ))
    }

    fn builtin_var(&mut self, v: &BVar) -> Typed {
        let e = match &v.imp {
            VarImpl::Lit(x) => Expr::Lit(x.clone()),
            VarImpl::Bar(b) => Expr::Bar(*b),
            VarImpl::Host(h) => Expr::Host(*h),
            VarImpl::Strat(v) => Expr::StratVar(*v),
            VarImpl::Spec(kind) => Expr::Spec {
                kind: *kind,
                args: Vec::new(),
                span: Span::default(),
            },
            VarImpl::Draw(name, f) => Expr::Draw {
                f: *f,
                name,
                args: Vec::new(),
                span: Span::default(),
            },
            VarImpl::State(kind, bars) => {
                let site = self.alloc_site(SiteKind::State);
                Expr::State {
                    kind: *kind,
                    name: "ta",
                    site,
                    rolling: false,
                    args: bars.iter().map(|b| Expr::Bar(*b)).collect(),
                    span: Span::default(),
                }
            }
        };
        (e, v.qt.clone())
    }

    fn index(&mut self, base: &'a ast::Expr, offset: &'a ast::Expr, span: Span) -> Option<Typed> {
        let (off, oq) = self.expr(offset)?;
        if !matches!(oq.ty, Ty::Int) {
            let msg = format!("The history offset must be an 'int', got '{oq}'");
            self.err(offset.span, msg);
            return None;
        }
        if let Expr::Lit(Value::Int(n)) = off
            && n < 0
        {
            self.err(
                offset.span,
                "Invalid history reference: the offset cannot be negative".to_owned(),
            );
            return None;
        }
        let off = Box::new(off);
        if let ExprKind::Ident(name) = &base.kind
            && let Some((sym, global)) = self.lookup(name)
        {
            let ty = sym.qt.ty.clone();
            let ctx = if global {
                &mut self.ctxs[0]
            } else {
                self.ctx()
            };
            if let Some(s) = ctx.slots.get_mut(sym.slot as usize) {
                s.hist = true;
            }
            return Some((
                Expr::Hist {
                    global,
                    slot: sym.slot,
                    offset: off,
                    span,
                },
                QType::new(Qual::Series, ty),
            ));
        }
        let (inner, iq) = self.expr(base)?;
        if matches!(iq.ty, Ty::Tuple(_) | Ty::Void) {
            let msg = format!(
                "Cannot use the history operator on a value of type '{}'",
                iq.ty
            );
            self.err(span, msg);
            return None;
        }
        let ty = if iq.ty == Ty::Na { Ty::Float } else { iq.ty };
        if let Expr::Bar(var) = inner {
            return Some((
                Expr::BarHist {
                    var,
                    offset: off,
                    span,
                },
                QType::new(Qual::Series, ty),
            ));
        }
        let slot = self.alloc_slot(Mode::Normal);
        if let Some(s) = self.ctx().slots.get_mut(slot as usize) {
            s.hist = true;
        }
        Some((
            Expr::HistOf {
                slot,
                inner: Box::new(inner),
                offset: off,
                span,
            },
            QType::new(Qual::Series, ty),
        ))
    }

    // ---------- calls ----------

    fn call(
        &mut self,
        callee: &'a ast::Expr,
        type_args: &'a [ast::TypeRef],
        args: &'a [ast::Arg],
        span: Span,
    ) -> Option<Typed> {
        // `recv.f(...)` where `recv` is a value: a method call.
        if let ExprKind::Field { base, field } = &callee.kind {
            let head_is_value = match dotted(base) {
                Some(p) => {
                    let head = p.split('.').next().unwrap_or("");
                    let local = self.lookup(head).is_some();
                    // `close.f()`, `syminfo.mintick.f()`: a built-in variable as the receiver,
                    // unless `<path>.f` is itself a built-in function.
                    let builtin_value = !local
                        && registry().vars.contains_key(p.as_str())
                        && !registry()
                            .fns
                            .contains_key(format!("{p}.{}", field.name).as_str());
                    (local && !self.types.udt_ids.contains_key(&self.key(&p))) || builtin_value
                }
                None => true,
            };
            if head_is_value
                && type_args.is_empty()
                && !self.is_namespace_call(base, &field.name, args)
            {
                let lowered = self.lower_args(args)?;
                return self.method_call(base, field, lowered, span);
            }
        }
        let Some(name) = dotted(callee) else {
            self.err(callee.span, "This expression cannot be called".to_owned());
            return None;
        };
        if name == "request.security" || name == "request.security_lower_tf" {
            return self.request_call(&name, args, span);
        }
        if !type_args.is_empty() || ops::is_collection_fn(&name) {
            let lowered = self.lower_args(args)?;
            return self.coll_call(&name, type_args, lowered, span);
        }
        let lowered = self.lower_args(args)?;
        if let Some((m, rest)) = self.alias_target(&name) {
            return self.imported_call(m, rest, lowered, callee.span, span);
        }
        if name == "library" {
            return self.library_decl(lowered, span);
        }
        if let Some((ty_name, func)) = name.rsplit_once('.')
            && let Some(res) = self.udt_static(&self.key(ty_name), func, lowered.clone(), span)
        {
            return res;
        }
        if name == "str.tostring"
            && let Some(t) = self.array_tostring(&lowered, span)
        {
            return Some(t);
        }
        if name == "str.split" {
            return self.str_split(lowered, span);
        }
        if name == "input.enum" {
            return self.input_enum(lowered, span);
        }
        if let Some((idx, def)) = self.pick_user_fn(&self.key(&name), &lowered) {
            return self.user_call(&self.key(&name), idx, def, lowered, span);
        }
        if let Some(overloads) = registry().fns.get(name.as_str()) {
            return self.builtin_call(&name, overloads, lowered, span);
        }
        self.unknown_fn(&name, callee.span, span);
        None
    }

    /// Whether `head.x` can mean the built-in variable `head.x`: there is no
    /// variable `head`, or its value has no fields (`size.small` next to a
    /// variable `size`).
    fn namespace_field(&self, head: &str) -> bool {
        self.lookup(head).is_none_or(|(sym, _)| {
            !matches!(sym.qt.ty, Ty::Obj(crate::drawing::ObjKind::ChartPoint))
                && self.udt_of(&sym.qt.ty).is_none()
        })
    }

    /// `line.new(…)` or `color.new(color, 50)` next to a variable with the name
    /// of the namespace: the built-in function, unless it reads as a method
    /// call on the variable.
    fn is_namespace_call(&self, base: &ast::Expr, f: &str, args: &[ast::Arg]) -> bool {
        let Some(path) = dotted(base) else {
            return false;
        };
        let full = format!("{path}.{f}");
        let overloads = registry().fns.get(full.as_str());
        let request = matches!(
            full.as_str(),
            "request.security" | "request.security_lower_tf"
        );
        let special = matches!(full.as_str(), "str.split" | "input.enum");
        if overloads.is_none() && !ops::is_collection_fn(&full) && !request && !special {
            return false;
        }
        let head = path.split('.').next().unwrap_or("");
        let Some((sym, _)) = self.lookup(head) else {
            return false;
        };
        let ty = sym.qt.ty;
        if path != head {
            return self.udt_of(&ty).is_none();
        }
        if self.has_method(f, &ty) || (f == "copy" && self.udt_of(&ty).is_some()) {
            return false;
        }
        let Some(ns) = ty.method_namespace() else {
            return true;
        };
        if ns != path {
            // An array called `line`: `line.copy()` is `array.copy(line)`.
            let method = format!("{ns}.{f}");
            return !ops::is_collection_fn(&method)
                && !registry().fns.contains_key(method.as_str());
        }
        // The variable has the namespace's own type (`box box = …`).
        if f.starts_with("new") || f.starts_with("from") {
            return true;
        }
        let count = args.len();
        if let Some(overloads) = overloads {
            // As a method the variable is the first argument: too many then, or
            // too few without it, decide.
            let visible = |b: &Builtin| b.params.iter().filter(|p| !p.hidden).count();
            let needed = |b: &Builtin| {
                b.params
                    .iter()
                    .filter(|p| !p.hidden && p.default.is_none())
                    .count()
            };
            let as_method = overloads
                .iter()
                .any(|b| (count < visible(b) || b.variadic) && count + 1 >= needed(b));
            let as_function = overloads
                .iter()
                .any(|b| (count <= visible(b) || b.variadic) && count >= needed(b));
            return as_function || !as_method;
        }
        // `array.push(array, 1)`: the first argument is a collection, too.
        let first = args.first().is_some_and(|a| match &a.value.kind {
            ExprKind::Ident(n) => {
                a.name.is_some() || self.lookup(n).is_some_and(|(s, _)| s.qt.ty == ty)
            }
            _ => false,
        });
        first && !(f == "concat" && count == 1)
    }

    fn lower_args(&mut self, args: &'a [ast::Arg]) -> Option<Vec<Arg>> {
        let mut lowered: Vec<Arg> = Vec::new();
        let mut failed = false;
        for a in args {
            match self.expr(&a.value) {
                Some((x, q)) => {
                    // Remembered for `bind` and `user_call`.
                    let quotient = self.quotients.contains(&a.value.span);
                    self.set_quotient(a.span, quotient);
                    lowered.push((a.name.as_ref().map(|n| n.name.clone()), x, q, a.span))
                }
                None => failed = true,
            }
        }
        if failed {
            return None;
        }
        Some(lowered)
    }

    fn unknown_fn(&mut self, name: &str, callee_span: Span, span: Span) {
        if let Some(what) = crate::builtins_ext::unsupported(name) {
            self.err(span, what);
        } else {
            self.err(
                callee_span,
                format!("Could not find function or function reference '{name}'"),
            );
        }
    }

    /// Whether a function with the same name and the same declared
    /// parameter types was already defined (overloads must differ).
    fn same_signature_defined(&self, f: &ast::FnDef) -> bool {
        let sig = |d: &ast::FnDef| -> Vec<Option<Ty>> {
            d.params
                .iter()
                .map(|p| p.ty.as_ref().and_then(|t| self.resolve_type(t).ok()))
                .collect()
        };
        let mine = sig(f);
        self.user_fns
            .get(&self.key(&f.name.name))
            .is_some_and(|defs| defs.iter().any(|d| sig(d) == mine))
    }

    fn builtin_call(
        &mut self,
        name: &str,
        overloads: &'static [Builtin],
        args: Vec<Arg>,
        span: Span,
    ) -> Option<Typed> {
        let mut best: Option<(u32, usize, Vec<Typed>, QType)> = None;
        let mut first_err: Option<(Span, String, bool)> = None;
        // Every overload rejects the same argument for the same reason.
        let mut same_err = true;
        for (i, sig) in overloads.iter().enumerate() {
            match self.bind(name, sig, &args, span) {
                Ok((exprs, ret, cost)) => {
                    if best.as_ref().is_none_or(|b| cost < b.0) {
                        best = Some((cost, i, exprs, ret));
                    }
                }
                Err((sp, msg, qual_only)) => {
                    same_err &= first_err.as_ref().is_none_or(|(_, m, _)| *m == msg);
                    let better = match &first_err {
                        None => true,
                        Some((_, _, q)) => qual_only && !q,
                    };
                    if better {
                        first_err = Some((sp, msg, qual_only));
                    }
                }
            }
        }
        let Some((_, idx, bound, ret)) = best else {
            let (sp, msg, qual_only) = first_err?;
            if same_err || qual_only {
                self.err(sp, msg);
            } else {
                let tys: Vec<String> = args.iter().map(|a| a.2.to_string()).collect();
                self.err(
                    span,
                    format!(
                        "No overload of '{name}' accepts the arguments ({})",
                        tys.join(", ")
                    ),
                );
            }
            return None;
        };
        let sig = &overloads[idx];
        let exprs: Vec<Expr> = bound.iter().map(|(e, _)| e.clone()).collect();
        match sig.imp {
            Impl::Pure(f) => {
                if exprs.iter().all(|e| matches!(e, Expr::Lit(_))) && ret.qual == Qual::Const {
                    let vals: Vec<Value> = exprs
                        .iter()
                        .filter_map(|e| match e {
                            Expr::Lit(v) => Some(v.clone()),
                            _ => None,
                        })
                        .collect();
                    if let Ok(v) = f(&vals) {
                        let v = if ret.ty == Ty::Float && matches!(v, Value::Int(_)) {
                            Value::Float(v.f64())
                        } else {
                            v
                        };
                        return Some((Expr::Lit(v), ret));
                    }
                }
                Some((
                    Expr::Call {
                        f,
                        name: sig.name,
                        args: exprs,
                        span,
                    },
                    ret,
                ))
            }
            Impl::Spec(kind) => Some((
                Expr::Spec {
                    kind,
                    args: exprs,
                    span,
                },
                ret,
            )),
            Impl::Draw(f) => Some((
                Expr::Draw {
                    f,
                    name: sig.name,
                    args: exprs,
                    span,
                },
                ret,
            )),
            Impl::State(kind) => {
                let site = self.alloc_site(SiteKind::State);
                let rolling = length_params(kind)
                    .iter()
                    .any(|&i| bound.get(i).is_some_and(|(_, q)| q.qual == Qual::Series));
                Some((
                    Expr::State {
                        kind,
                        name: sig.name,
                        site,
                        rolling,
                        args: exprs,
                        span,
                    },
                    ret,
                ))
            }
            Impl::Out(kind) => self.output(kind, sig, bound, span),
            Impl::Input(_) if self.input_forbidden() => {
                self.err(
                    span,
                    format!(
                        "Library functions cannot use inputs ('{}'); pass the value as a parameter",
                        sig.name
                    ),
                );
                None
            }
            Impl::Input(kind) => self.input(kind, sig, bound, span),
            Impl::Indicator | Impl::Strategy => {
                if !self.at_global_scope() {
                    self.err(
                        span,
                        format!("'{}()' must be called in the global scope", sig.name),
                    );
                    return None;
                }
                if self.declared {
                    self.err(
                        span,
                        "The script has more than one declaration statement".to_owned(),
                    );
                    return None;
                }
                self.declared = true;
                self.indicator(sig, &bound, span);
                if matches!(sig.imp, Impl::Strategy) {
                    match StrategyProps::from_props(&self.info.props) {
                        Ok(p) => self.info.strategy = Some(p),
                        Err(m) => self.err(span, m),
                    }
                }
                Some((Expr::Lit(Value::Void), QType::new(Qual::Const, Ty::Void)))
            }
            Impl::Strat(cmd) => {
                self.strategy_used.get_or_insert(span);
                Some((
                    Expr::Strat {
                        cmd,
                        args: exprs,
                        span,
                    },
                    QType::new(Qual::Series, Ty::Void),
                ))
            }
            Impl::StratFn(func) => {
                self.strategy_used.get_or_insert(span);
                let arg = exprs.into_iter().next().unwrap_or(Expr::Lit(Value::Na));
                Some((
                    Expr::StratFn {
                        func,
                        arg: Box::new(arg),
                        span,
                    },
                    ret,
                ))
            }
            Impl::Alert => {
                let mut it = exprs.into_iter();
                let message = it.next().unwrap_or(Expr::Lit(Value::Na));
                let freq = it.next().unwrap_or(Expr::Lit(Value::Na));
                if let Expr::Lit(Value::Str(f)) = &freq
                    && AlertFreq::parse(f).is_none()
                {
                    self.err(
                        span,
                        format!(
                            "Invalid 'freq' value \"{f}\" for 'alert()'; use alert.freq_all, \
                             alert.freq_once_per_bar or alert.freq_once_per_bar_close"
                        ),
                    );
                    return None;
                }
                Some((
                    Expr::Alert {
                        message: Box::new(message),
                        freq: Box::new(freq),
                        span,
                    },
                    QType::new(Qual::Series, Ty::Void),
                ))
            }
            Impl::AlertCondition => {
                if !self.at_global_scope() {
                    self.err(
                        span,
                        "Cannot use 'alertcondition' in local scope".to_owned(),
                    );
                    return None;
                }
                let text = |e: Option<&Typed>| match e {
                    Some((Expr::Lit(Value::Str(s)), _)) => s.to_string(),
                    _ => String::new(),
                };
                let id = self.info.alert_conditions.len() as u32;
                self.info.alert_conditions.push(AlertConditionInfo {
                    id,
                    title: text(bound.get(1)),
                    message: text(bound.get(2)),
                    span,
                });
                let cond = exprs.into_iter().next().unwrap_or(Expr::Lit(Value::Na));
                Some((
                    Expr::AlertCondition {
                        id,
                        cond: Box::new(cond),
                    },
                    QType::new(Qual::Series, Ty::Void),
                ))
            }
            Impl::Trade(open, field) => {
                self.strategy_used.get_or_insert(span);
                let index = exprs.into_iter().next().unwrap_or(Expr::Lit(Value::Na));
                Some((
                    Expr::Trade {
                        open,
                        field,
                        index: Box::new(index),
                    },
                    ret,
                ))
            }
        }
    }

    /// Matches arguments to one signature. Returns the arguments in parameter
    /// order (defaults filled in), the return type and the promotion cost.
    #[allow(clippy::type_complexity)]
    fn bind(
        &mut self,
        fname: &str,
        sig: &Builtin,
        args: &[Arg],
        span: Span,
    ) -> Result<(Vec<Typed>, QType, u32), (Span, String, bool)> {
        let visible: Vec<usize> = (0..sig.params.len())
            .filter(|&i| !sig.params[i].hidden)
            .collect();
        let mut assigned: Vec<Option<usize>> = vec![None; sig.params.len()];
        let mut extras: Vec<usize> = Vec::new();
        let mut pos = 0;
        for (ai, (name, _, _, asp)) in args.iter().enumerate() {
            match name {
                None => {
                    if let Some(&pi) = visible.get(pos) {
                        assigned[pi] = Some(ai);
                        pos += 1;
                    } else if sig.variadic {
                        extras.push(ai);
                    } else {
                        return Err((
                            *asp,
                            format!(
                                "Too many arguments for '{fname}': it takes at most {}",
                                visible.len()
                            ),
                            false,
                        ));
                    }
                }
                Some(n) => {
                    let Some(&pi) = visible.iter().find(|&&pi| sig.params[pi].name == n) else {
                        return Err((
                            *asp,
                            format!("'{fname}' has no argument named '{n}'"),
                            false,
                        ));
                    };
                    if assigned[pi].is_some() {
                        return Err((*asp, format!("The argument '{n}' is given twice"), false));
                    }
                    assigned[pi] = Some(ai);
                }
            }
        }
        let mut tbind: Option<Ty> = None;
        let mut cost = 0;
        let mut quals = Qual::Const;
        let quotients = &self.quotients;
        let check = |p: &PSpec, ai: usize, tb: &mut Option<Ty>, src: &str| {
            let (_, _, q, asp) = &args[ai];
            let text = src.get(asp.start as usize..asp.end as usize).unwrap_or("");
            let quotient = p.ty == TPat::Int && q.ty == Ty::Float && quotients.contains(asp);
            let Some(c) = tmatch(p.ty, &q.ty, tb).or(quotient.then_some(2)) else {
                return Err((
                    *asp,
                    format!(
                        "Cannot call '{fname}' with argument '{}'='{text}'. An argument of '{q}' \
                         type was used but a '{} {}' is expected",
                        p.name,
                        p.qual,
                        tpat_name(p.ty)
                    ),
                    false,
                ));
            };
            if q.qual > p.qual {
                return Err((
                    *asp,
                    format!(
                        "Cannot call '{fname}' with argument '{}'='{text}'. An argument of '{q}' \
                         type was used but a '{} {}' is expected",
                        p.name,
                        p.qual,
                        tpat_name(p.ty)
                    ),
                    true,
                ));
            }
            Ok(c)
        };
        let variadic_last = |pi: usize| sig.variadic && pi + 1 == sig.params.len();
        for (pi, p) in sig.params.iter().enumerate() {
            match assigned[pi] {
                Some(ai) => {
                    cost += check(p, ai, &mut tbind, self.src)?;
                    quals = quals.max(args[ai].2.qual);
                }
                None if p.default.is_none() && !p.hidden && !variadic_last(pi) => {
                    return Err((
                        span,
                        format!(
                            "Missing required argument '{}' in call to '{fname}'",
                            p.name
                        ),
                        false,
                    ));
                }
                None => {}
            }
        }
        if let Some(last) = sig.params.last() {
            for &ai in &extras {
                cost += check(last, ai, &mut tbind, self.src)?;
                quals = quals.max(args[ai].2.qual);
            }
        }
        let mut out = Vec::new();
        for (pi, p) in sig.params.iter().enumerate() {
            let target = tpat_ty(p.ty, &tbind);
            match assigned[pi] {
                Some(ai) => {
                    let (_, e, q, _) = &args[ai];
                    let e = if p.ty == TPat::Any {
                        e.clone()
                    } else {
                        coerce(e.clone(), &q.ty, &target)
                    };
                    out.push((e, q.clone()));
                }
                None if variadic_last(pi) => {}
                None => out.push(self.default_arg(p.default.unwrap_or("na"), &target)),
            }
        }
        if let Some(last) = sig.params.last() {
            let target = tpat_ty(last.ty, &tbind);
            for &ai in &extras {
                let (_, e, q, _) = &args[ai];
                out.push((coerce(e.clone(), &q.ty, &target), q.clone()));
            }
        }
        let ret_ty = match &sig.ret {
            RPat::Void => Ty::Void,
            RPat::One(p) => tpat_ty(*p, &tbind),
            RPat::Tuple(items) => Ty::Tuple(items.iter().map(|p| tpat_ty(*p, &tbind)).collect()),
        };
        let ret_ty = if ret_ty == Ty::Na { Ty::Float } else { ret_ty };
        let ret_qual = sig.ret_qual.unwrap_or(quals);
        Ok((out, QType::new(ret_qual, ret_ty), cost))
    }

    fn default_arg(&mut self, d: &str, target: &Ty) -> Typed {
        let lit = |v: Value| {
            let ty = lit_ty(&v);
            (Expr::Lit(v), QType::new(Qual::Const, ty))
        };
        if d == "na" {
            return lit(Value::Na);
        }
        if d == "true" || d == "false" {
            return lit(Value::Bool(d == "true"));
        }
        if let Some(s) = d.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
            return lit(Value::str(s));
        }
        if let Some(hex) = d.strip_prefix('#') {
            return lit(u32::from_str_radix(hex, 16).map_or(Value::Na, Value::Color));
        }
        if let Ok(i) = d.parse::<i64>() {
            return lit(if *target == Ty::Float {
                Value::Float(i as f64)
            } else {
                Value::Int(i)
            });
        }
        if let Ok(f) = d.parse::<f64>() {
            return lit(Value::Float(f));
        }
        match registry().vars.get(d) {
            Some(v) => self.builtin_var(v),
            None => lit(Value::Na),
        }
    }

    fn props(sig: &Builtin, bound: &[Typed], skip: &[&str]) -> Vec<Prop> {
        sig.params
            .iter()
            .zip(bound)
            .filter(|(p, _)| !p.hidden && !skip.contains(&p.name))
            .filter_map(|(p, (e, _))| match e {
                Expr::Lit(v) => Some(Prop {
                    name: p.name.to_owned(),
                    value: v.to_lit(),
                }),
                _ => None,
            })
            .collect()
    }

    fn arg_by_name(sig: &Builtin, bound: &[Typed], name: &str) -> Expr {
        sig.params
            .iter()
            .position(|p| p.name == name)
            .and_then(|i| bound.get(i))
            .map_or(Expr::Lit(Value::Na), |(e, _)| e.clone())
    }

    fn output(
        &mut self,
        kind: OutputKind,
        sig: &Builtin,
        bound: Vec<Typed>,
        span: Span,
    ) -> Option<Typed> {
        if !self.at_global_scope() {
            self.err(span, format!("Cannot use '{}' in local scope", kind.name()));
            return None;
        }
        let id = self.info.plots.len() as u32;
        let gradient =
            kind == OutputKind::Fill && sig.params.iter().any(|p| p.name == GRADIENT.0[0]);
        let (vals, cols) = if gradient {
            GRADIENT
        } else {
            output_params(kind)
        };
        let mut props = Self::props(sig, &bound, vals);
        if gradient {
            props.push(Prop {
                name: "gradient".to_owned(),
                value: Value::Bool(true).to_lit(),
            });
        }
        if kind == OutputKind::Fill {
            let ok = props
                .iter()
                .filter(|p| p.name.starts_with("plot") || p.name.starts_with("hline"))
                .count()
                == 2;
            if !ok {
                self.err(
                    span,
                    "'fill()' needs two plots or two hlines declared with plot()/hline()"
                        .to_owned(),
                );
                return None;
            }
        }
        self.info.plots.push(PlotInfo {
            id,
            kind,
            props,
            span,
        });
        let values = vals
            .iter()
            .map(|n| Self::arg_by_name(sig, &bound, n))
            .collect();
        let colors = cols
            .iter()
            .map(|n| Self::arg_by_name(sig, &bound, n))
            .collect();
        let dyn_props = sig
            .params
            .iter()
            .zip(&bound)
            .filter(|(p, (e, qt))| {
                !p.hidden
                    && !vals.contains(&p.name)
                    && !cols.contains(&p.name)
                    && !matches!(e, Expr::Lit(_))
                    && qt.qual <= Qual::Simple
            })
            .map(|(p, (e, _))| (p.name, e.clone()))
            .collect();
        let ty = match kind {
            OutputKind::Plot => Ty::Plot,
            OutputKind::Hline => Ty::Hline,
            _ => Ty::Void,
        };
        Some((
            Expr::Output {
                id,
                kind,
                values,
                colors,
                props: dyn_props,
            },
            QType::new(Qual::Series, ty),
        ))
    }

    fn input(
        &mut self,
        kind: Option<InputKind>,
        sig: &Builtin,
        bound: Vec<Typed>,
        span: Span,
    ) -> Option<Typed> {
        if self.ctxs.len() > 1 {
            self.err(
                span,
                "Inputs cannot be declared inside functions".to_owned(),
            );
            return None;
        }
        let (def_expr, def_qt) = bound.first()?.clone();
        let source = match &def_expr {
            Expr::Bar(b) => b.source_name(),
            _ => None,
        };
        let kind = match (kind, &def_qt.ty) {
            (Some(k), _) => k,
            (None, _) if source.is_some() => InputKind::Source,
            (None, Ty::Int) => InputKind::Int,
            (None, Ty::Float) => InputKind::Float,
            (None, Ty::Bool) => InputKind::Bool,
            (None, Ty::Str) => InputKind::Str,
            (None, Ty::Color) => InputKind::Color,
            (None, t) => {
                let msg = format!("Cannot create an input of type '{t}'");
                self.err(span, msg);
                return None;
            }
        };
        let defval = if kind == InputKind::Source {
            match source {
                Some(s) => Value::str(s),
                None => {
                    self.err(
                        span,
                        "The 'defval' of a source input must be a built-in source such as 'close' or 'hl2'"
                            .to_owned(),
                    );
                    return None;
                }
            }
        } else {
            match def_expr {
                Expr::Lit(v) if def_qt.qual == Qual::Const => v,
                _ => {
                    let msg =
                        format!("The 'defval' of an input must be a 'const' value, got '{def_qt}'");
                    self.err(span, msg);
                    return None;
                }
            }
        };
        let defval = if matches!(kind, InputKind::Float | InputKind::Price) {
            Value::float(defval.f64())
        } else {
            defval
        };
        let options = match sig
            .params
            .iter()
            .position(|p| p.name == "options")
            .map(|i| &bound[i].0)
        {
            Some(Expr::Tuple(items)) => {
                let mut out = Vec::new();
                for it in items {
                    match it {
                        Expr::Lit(v) => out.push(v.clone()),
                        _ => {
                            self.err(span, "Input 'options' must be constant values".to_owned());
                            return None;
                        }
                    }
                }
                out
            }
            Some(Expr::Lit(Value::Na)) | None => Vec::new(),
            Some(_) => {
                self.err(
                    span,
                    "Input 'options' must be a list like [1, 2, 3]".to_owned(),
                );
                return None;
            }
        };
        let id = self.inputs.len() as u32;
        self.info.inputs.push(InputInfo {
            id,
            kind,
            defval: defval.to_lit(),
            options: options.iter().map(Value::to_lit).collect(),
            props: Self::props(sig, &bound, &["defval", "options"]),
        });
        self.inputs.push(InputDef {
            kind,
            defval,
            options,
        });
        let (e, ty, qual) = match kind {
            InputKind::Source => (Expr::InputSource(id), Ty::Float, Qual::Series),
            InputKind::Int => (Expr::Input(id), Ty::Int, Qual::Input),
            InputKind::Float => (Expr::Input(id), Ty::Float, Qual::Input),
            InputKind::Bool => (Expr::Input(id), Ty::Bool, Qual::Input),
            InputKind::Color => (Expr::Input(id), Ty::Color, Qual::Input),
            InputKind::Time => (Expr::Input(id), Ty::Int, Qual::Input),
            InputKind::Price => (Expr::Input(id), Ty::Float, Qual::Input),
            InputKind::Str
            | InputKind::Timeframe
            | InputKind::Session
            | InputKind::Symbol
            | InputKind::TextArea => (Expr::Input(id), Ty::Str, Qual::Input),
        };
        Some((e, QType::new(qual, ty)))
    }

    fn indicator(&mut self, sig: &Builtin, bound: &[Typed], span: Span) {
        let props = Self::props(sig, bound, &[]);
        let get = |n: &str| props.iter().find(|p| p.name == n).map(|p| p.value.clone());
        use crate::types::Lit;
        match get("title") {
            Some(Lit::Str(t)) => self.info.title = t,
            _ => self.err(
                span,
                format!("The 'title' of '{}()' must be a const string", sig.name),
            ),
        }
        self.info.shorttitle = match get("shorttitle") {
            Some(Lit::Str(s)) if !s.is_empty() => s,
            _ => self.info.title.clone(),
        };
        self.info.overlay = matches!(get("overlay"), Some(Lit::Bool(true)));
        self.info.format = match get("format") {
            Some(Lit::Str(s)) => s,
            _ => "inherit".to_owned(),
        };
        self.info.precision = match get("precision") {
            Some(Lit::Int(p)) => Some(p),
            _ => None,
        };
        self.info.props = props;
    }

    fn user_call(
        &mut self,
        name: &str,
        overload: usize,
        def: &'a ast::FnDef,
        args: Vec<Arg>,
        span: Span,
    ) -> Option<Typed> {
        if self.in_progress.iter().any(|n| n == name) {
            self.err(span, format!("Recursive call to '{name}' is not allowed"));
            return None;
        }
        let mut assigned: Vec<Option<(Expr, QType, Span)>> = vec![None; def.params.len()];
        let mut pos = 0;
        for (n, e, q, asp) in args {
            let pi = match n {
                None => {
                    let pi = pos;
                    pos += 1;
                    pi
                }
                Some(n) => match def.params.iter().position(|p| p.name.name == n) {
                    Some(pi) => pi,
                    None => {
                        self.err(asp, format!("'{name}' has no parameter named '{n}'"));
                        return None;
                    }
                },
            };
            if pi >= def.params.len() {
                let msg = format!(
                    "Too many arguments for '{name}': it takes {}",
                    def.params.len()
                );
                self.err(asp, msg);
                return None;
            }
            assigned[pi] = Some((e, q, asp));
        }
        let mut exprs = Vec::new();
        let mut key = Vec::new();
        let mut quotients = Vec::new();
        for (p, a) in def.params.iter().zip(assigned) {
            let (e, q, asp) = match a {
                Some(a) => a,
                None => match &p.default {
                    Some(d) => {
                        let (e, q) = self.with_module(self.def_mod(def), |c| c.expr(d))?;
                        (e, q, d.span)
                    }
                    None => {
                        let msg = format!("Missing argument '{}' in call to '{name}'", p.name.name);
                        self.err(span, msg);
                        return None;
                    }
                },
            };
            let declared = match &p.ty {
                Some(t) => Some(self.with_module(self.def_mod(def), |c| c.type_ref(t))?),
                None => None,
            };
            let ty = match declared {
                Some(t) => {
                    if !t.accepts(&q.ty) {
                        let msg = format!(
                            "Cannot call '{name}' with argument '{}' of type '{q}'; '{t}' is expected",
                            p.name.name
                        );
                        self.err(asp, msg);
                        return None;
                    }
                    t
                }
                None if q.ty == Ty::Na => Ty::Float,
                None => q.ty.clone(),
            };
            if matches!(ty, Ty::Void) {
                self.err(asp, "Cannot pass a void value".to_owned());
                return None;
            }
            let mut qual = q.qual;
            if let Some(pq) = p.qualifier.map(Qual::from) {
                if q.qual > pq {
                    let msg = format!(
                        "Cannot call '{name}' with argument '{}' of type '{q}'; '{pq} {ty}' is expected",
                        p.name.name
                    );
                    self.err(asp, msg);
                    return None;
                }
                qual = pq;
            }
            exprs.push(coerce(e, &q.ty, &ty));
            quotients.push(ty == Ty::Float && self.quotients.contains(&asp));
            key.push(QType::new(qual, ty));
        }
        let cache_key = (name.to_owned(), overload, key.clone(), quotients.clone());
        let (func, ret) = match self.instances.get(&cache_key) {
            Some(x) => x.clone(),
            None => {
                let x = self.with_module(self.def_mod(def), |c| {
                    c.instantiate(name, def, key, &quotients)
                })?;
                self.instances.insert(cache_key, x.clone());
                x
            }
        };
        self.req_seen |= self.req_fns.contains(&func);
        let site = self.alloc_site(SiteKind::User(func));
        Some((
            Expr::User {
                func,
                site,
                args: exprs,
            },
            ret,
        ))
    }

    fn instantiate(
        &mut self,
        name: &str,
        def: &'a ast::FnDef,
        params: Vec<QType>,
        quotients: &[bool],
    ) -> Option<(u32, QType)> {
        let id = self.fns.len() as u32;
        self.fns.push(None);
        self.in_progress.push(name.to_owned());
        self.ctxs.push(FnCtx {
            scopes: vec![HashMap::new()],
            ..FnCtx::default()
        });
        let mut slots = Vec::new();
        for (i, (p, qt)) in def.params.iter().zip(params).enumerate() {
            let slot = self.alloc_slot(Mode::Normal);
            self.declare(
                &p.name,
                Sym {
                    slot,
                    qt,
                    known: None,
                    is_const: false,
                    explicit_qual: None,
                    quotient: quotients.get(i) == Some(&true),
                },
            );
            slots.push(slot);
        }
        let errors_before = self.diags.len();
        let seen = std::mem::replace(&mut self.req_seen, false);
        let (body, ret) = self.block(&def.body, Want::Try);
        if self.req_seen {
            self.req_fns.insert(id);
        }
        self.req_seen = seen;
        let ctx = self.ctxs.pop().unwrap_or_default();
        self.in_progress.pop();
        if self.diags.len() > errors_before {
            return None;
        }
        self.fns[id as usize] = Some(FnIr {
            params: slots,
            slots: ctx.slots,
            sites: ctx.sites,
            body,
        });
        Some((id, ret))
    }
}

/// The operator of a compound assignment.
fn assign_op(op: ast::AssignOp) -> Option<BinaryOp> {
    match op {
        ast::AssignOp::Reassign => None,
        ast::AssignOp::Add => Some(BinaryOp::Add),
        ast::AssignOp::Sub => Some(BinaryOp::Sub),
        ast::AssignOp::Mul => Some(BinaryOp::Mul),
        ast::AssignOp::Div => Some(BinaryOp::Div),
        ast::AssignOp::Rem => Some(BinaryOp::Rem),
    }
}

/// Whether the value of an `if`, `switch` or loop is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    /// It is a plain statement.
    No,
    /// It ends a function body: a value if its blocks agree on a type,
    /// otherwise the function returns nothing.
    Try,
    /// It is assigned or passed on: blocks of different types are an error.
    Yes,
}

fn coerce_tail(b: &mut Block, from: &Ty, to: &Ty) {
    if let Some(t) = b.tail.take() {
        b.tail = Some(Box::new(coerce(*t, from, to)));
    }
}
