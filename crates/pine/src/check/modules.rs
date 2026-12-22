//! Libraries in the checker: `library()`, `export` and `import`.
//!
//! Every module (the compiled script is module 0, `libs[i]` is module
//! `i + 1`) gets a name prefix: `""` for the script, `"owner/Name/1."` for a
//! library. User names (variables, functions, types, enums) are stored under
//! `prefix + name`, so library code resolves its own names without any AST
//! rewriting, and nothing a script can type collides with a library's names
//! (`/` is not allowed in identifiers). `alias.x` in a module resolves through
//! that module's import table to `prefix(library) + x`, if `x` is exported.
//!
//! Library global variables become globals of the importing program: they
//! are checked in the library's module and run before the script's own
//! statements. Globals that need the chart (inputs, plots, alert conditions)
//! or do not compile in an importing script are left out and reported only
//! if the script uses them. Exported functions are checked like any user
//! function when they are first called.

use std::collections::{HashMap, HashSet};

use super::{Arg, Checker, Typed, Want, collect_reassigned, known_of};
use crate::Span;
use crate::ast::{self, Qualifier, StmtKind};
use crate::builtins::registry;
use crate::ir::Stmt;
use crate::libraries::{LibraryPath, LoadedSet};
use crate::output::{ExportInfo, ExportKind, LibraryInfo};
use crate::span::Diagnostic;
use crate::types::{QType, Qual, Ty, Value};

/// One module as the checker sees it.
#[derive(Debug, Default)]
pub(crate) struct ModC {
    /// Prefix of every user name in the module.
    pub prefix: String,
    /// Declared with `library()` (every imported module is).
    pub is_library: bool,
    /// Import aliases → module ids.
    pub imports: HashMap<String, u32>,
    /// `None` for the compiled script.
    pub path: Option<LibraryPath>,
    /// The `library()` call (module 0 only).
    pub decl_span: Option<Span>,
}

/// A library's source range in a program and the `import` it maps to.
#[derive(Clone, Debug)]
pub(crate) struct LibSpan {
    pub start: u32,
    pub end: u32,
    pub import: Span,
}

impl LibSpan {
    /// The `import` statement for spans inside library code; other spans
    /// are returned unchanged.
    pub fn map(libs: &[LibSpan], s: Span) -> Span {
        libs.iter()
            .find(|l| s.start >= l.start && s.start <= l.end)
            .map_or(s, |l| l.import)
    }
}

impl<'a> Checker<'a> {
    // ---------- names ----------

    /// The key of `name` in the current module.
    pub(super) fn key(&self, name: &str) -> String {
        self.key_in(self.module, name)
    }

    /// The key of `name` in module `m`.
    pub(super) fn key_in(&self, m: u32, name: &str) -> String {
        match self.mods.get(m as usize) {
            Some(md) if !md.prefix.is_empty() => format!("{}{name}", md.prefix),
            _ => name.to_owned(),
        }
    }

    /// `alias.rest` → `(library module, rest)` if `alias` is one of module
    /// `m`'s imports.
    pub(super) fn alias_target_in<'n>(&self, m: u32, name: &'n str) -> Option<(u32, &'n str)> {
        let (head, rest) = name.split_once('.')?;
        let &t = self.mods.get(m as usize)?.imports.get(head)?;
        Some((t, rest))
    }

    /// [`Self::alias_target_in`] for the current module, unless the head is
    /// a variable.
    pub(super) fn alias_target<'n>(&self, name: &'n str) -> Option<(u32, &'n str)> {
        let r = self.alias_target_in(self.module, name)?;
        let head = name.split('.').next().unwrap_or("");
        self.lookup(head).is_none().then_some(r)
    }

    fn lib_path(&self, m: u32) -> String {
        self.mods
            .get(m as usize)
            .and_then(|md| md.path.as_ref())
            .map_or_else(String::new, ToString::to_string)
    }

    pub(super) fn not_exported_msg(&self, m: u32, name: &str) -> String {
        format!(
            "'{name}' is not exported by the library '{}'",
            self.lib_path(m)
        )
    }

    /// Runs `f` with module `m` as the current module.
    pub(super) fn with_module<T>(&mut self, m: u32, f: impl FnOnce(&mut Self) -> T) -> T {
        let old = std::mem::replace(&mut self.module, m);
        let r = f(self);
        self.module = old;
        r
    }

    /// The module a user function was defined in.
    pub(super) fn def_mod(&self, def: &ast::FnDef) -> u32 {
        self.def_module
            .get(&(def as *const ast::FnDef as usize))
            .copied()
            .unwrap_or(0)
    }

    /// Keys to search for a method named `f`: the current module's, then the
    /// exported methods of its imports.
    pub(super) fn method_keys(&self, f: &str) -> Vec<String> {
        let mut keys = vec![self.key(f)];
        if let Some(md) = self.mods.get(self.module as usize) {
            let mut ms: Vec<u32> = md.imports.values().copied().collect();
            ms.sort_unstable();
            ms.dedup();
            for m in ms {
                let k = self.key_in(m, f);
                if self.exported.contains(&k) && !keys.contains(&k) {
                    keys.push(k);
                }
            }
        }
        keys
    }

    /// A diagnostic, moved to the `import` statement when `span` is inside a
    /// library.
    pub(super) fn locate(&self, span: Span, message: String) -> Diagnostic {
        if span.start > self.main_len
            && let Some(lib) = self.libs.iter().find(|l| l.contains(span))
        {
            return Diagnostic {
                span: lib.root_span,
                message: lib.located(span, &message),
            };
        }
        Diagnostic { span, message }
    }

    pub(super) fn lib_spans(&self) -> Vec<LibSpan> {
        self.libs
            .iter()
            .map(|l| LibSpan {
                start: l.base,
                end: l.base + l.src.len() as u32,
                import: l.root_span,
            })
            .collect()
    }

    // ---------- loading ----------

    /// Sets up the module tables and checks every library's declarations.
    /// Returns the statements of library globals, to run before the
    /// script's own.
    pub(super) fn load_modules(
        &mut self,
        script: &'a ast::Script,
        set: &'a LoadedSet,
    ) -> Vec<Stmt> {
        self.mods.push(ModC {
            is_library: script.kind() == Some(ast::ScriptKind::Library),
            ..ModC::default()
        });
        for l in &set.libs {
            self.mods.push(ModC {
                prefix: format!("{}.", l.path),
                is_library: true,
                path: Some(l.path.clone()),
                ..ModC::default()
            });
        }
        let main: Vec<(String, u32, Span)> = set
            .main
            .iter()
            .map(|(a, i, s)| (a.clone(), *i as u32 + 1, *s))
            .collect();
        self.set_imports(0, &main);
        for (i, l) in set.libs.iter().enumerate() {
            let imports: Vec<(String, u32, Span)> = l
                .imports
                .iter()
                .map(|(a, j, s)| (a.clone(), *j as u32 + 1, *s))
                .collect();
            self.set_imports(i as u32 + 1, &imports);
        }
        let mut stmts = Vec::new();
        for (i, l) in set.libs.iter().enumerate() {
            let m = i as u32 + 1;
            self.with_module(m, |c| c.load_library(&l.script, &mut stmts));
        }
        stmts
    }

    fn set_imports(&mut self, m: u32, imports: &[(String, u32, Span)]) {
        let reg = registry();
        let mut map = HashMap::new();
        for (alias, target, span) in imports {
            if map.contains_key(alias) {
                self.err(
                    *span,
                    format!("The namespace '{alias}' is already used by another import; add 'as <alias>'"),
                );
                continue;
            }
            if reg.is_namespace(alias) || reg.vars.contains_key(alias.as_str()) {
                self.err(
                    *span,
                    format!("'{alias}' is a built-in name; import the library with another alias ('as <alias>')"),
                );
                continue;
            }
            map.insert(alias.clone(), *target);
        }
        self.mods[m as usize].imports = map;
    }

    fn load_library(&mut self, script: &'a ast::Script, out: &mut Vec<Stmt>) {
        let mut names = HashSet::new();
        collect_reassigned(&script.stmts, &mut names);
        for n in names {
            let k = self.key(&n);
            self.reassigned.insert(k);
        }
        self.register_types(&script.stmts);
        for s in &script.stmts {
            match &s.kind {
                StmtKind::FnDef(_) => {
                    self.stmt(s, Want::No);
                }
                StmtKind::VarDecl(d) => self.library_global(s, std::slice::from_ref(&d.name), out),
                StmtKind::TupleDecl(d) => self.library_global(s, &d.names, out),
                // Types were registered above; imports were resolved by the
                // loader; `library()`, plots and other statements are demo
                // code that importing scripts do not run.
                _ => {}
            }
        }
    }

    /// Checks a library global as part of the importing program. If it
    /// fails or touches the chart (inputs, plots, alert conditions), it is
    /// left out and its names are marked unavailable.
    fn library_global(&mut self, s: &'a ast::Stmt, names: &[ast::Ident], out: &mut Vec<Stmt>) {
        let snap = (
            self.diags.len(),
            self.info.inputs.len(),
            self.inputs.len(),
            self.info.plots.len(),
            self.info.alert_conditions.len(),
        );
        let lowered = self.stmt(s, Want::No);
        let input = self.info.inputs.len() > snap.1;
        let output = self.info.plots.len() > snap.3 || self.info.alert_conditions.len() > snap.4;
        let failed = self.diags.len() > snap.0 || lowered.is_none();
        if !(input || output || failed) {
            if let Some((st, _)) = lowered {
                out.push(st);
            }
            return;
        }
        self.diags.truncate(snap.0);
        self.info.inputs.truncate(snap.1);
        self.inputs.truncate(snap.2);
        self.info.plots.truncate(snap.3);
        self.info.alert_conditions.truncate(snap.4);
        let why = if input {
            "it depends on an input"
        } else if output {
            "it is a plot or alert condition"
        } else {
            "it does not compile in an importing script"
        };
        for n in names {
            let k = self.key(&n.name);
            if let Some(g) = self.ctxs[0].scopes.first_mut() {
                g.remove(&k);
            }
            self.unavailable.insert(k, why.to_owned());
        }
    }

    // ---------- declarations ----------

    /// Registers a user function or method in the current module.
    pub(super) fn register_fn(&mut self, f: &'a ast::FnDef) {
        let key = self.key(&f.name.name);
        self.def_module
            .insert(f as *const ast::FnDef as usize, self.module);
        if f.export {
            for p in &f.params {
                if p.ty.is_none() {
                    let msg = format!(
                        "Exported functions must declare the type of every parameter; '{}' has none",
                        p.name.name
                    );
                    self.err(p.span, msg);
                }
                if matches!(p.qualifier, Some(Qualifier::Const | Qualifier::Input)) {
                    self.err(
                        p.span,
                        "Parameters of exported functions can only be 'simple' or 'series'"
                            .to_owned(),
                    );
                }
            }
            self.exported.insert(key.clone());
        }
        self.user_fns.entry(key).or_default().push(f);
    }

    /// `export const <type> NAME = value`.
    pub(super) fn check_export_const(&mut self, d: &ast::VarDecl) {
        if !self.mods[self.module as usize].is_library {
            self.err(
                d.name.span,
                "'export' is only allowed in libraries".to_owned(),
            );
            return;
        }
        let simple_type = d.ty.as_ref().is_some_and(|t| {
            t.args.is_empty()
                && !t.array
                && t.path.len() == 1
                && matches!(
                    t.path[0].name.as_str(),
                    "int" | "float" | "bool" | "color" | "string"
                )
        });
        if d.qualifier != Some(Qualifier::Const) || !simple_type || d.mode.is_some() {
            self.err(
                d.name.span,
                format!(
                    "Exported variables must be constants of type int, float, bool, color or string, e.g. 'export const int {} = 14'",
                    d.name.name
                ),
            );
            return;
        }
        let k = self.key(&d.name.name);
        self.exported.insert(k);
    }

    /// `library(title, overlay, dynamic_requests)`.
    pub(super) fn library_decl(&mut self, args: Vec<Arg>, span: Span) -> Option<Typed> {
        if !self.at_global_scope() {
            self.err(
                span,
                "'library()' must be called in the global scope".to_owned(),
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
        const PARAMS: [&str; 3] = ["title", "overlay", "dynamic_requests"];
        let mut vals: [Option<Value>; 3] = [None, None, None];
        let mut pos = 0;
        for (name, e, q, asp) in &args {
            let idx = match name {
                Some(n) => match PARAMS.iter().position(|p| p == n) {
                    Some(i) => i,
                    None => {
                        self.err(*asp, format!("'library' has no parameter named '{n}'"));
                        return None;
                    }
                },
                None => {
                    pos += 1;
                    pos - 1
                }
            };
            if idx >= PARAMS.len() {
                self.err(
                    *asp,
                    "Too many arguments for 'library': it takes title, overlay and dynamic_requests"
                        .to_owned(),
                );
                return None;
            }
            let want = if idx == 0 { Ty::Str } else { Ty::Bool };
            let v = known_of(e).filter(|_| q.qual == Qual::Const && q.ty == want);
            let Some(v) = v else {
                let msg = format!(
                    "The '{}' of 'library()' must be a const {}",
                    PARAMS[idx],
                    if idx == 0 { "string" } else { "bool" }
                );
                self.err(*asp, msg);
                return None;
            };
            vals[idx] = Some(v);
        }
        let title = match &vals[0] {
            Some(Value::Str(t)) => t.to_string(),
            _ => {
                self.err(
                    span,
                    "Missing required argument 'title' in call to 'library'".to_owned(),
                );
                return None;
            }
        };
        if !crate::libraries::valid_title(&title) {
            self.err(
                span,
                format!(
                    "The library title '{title}' is not valid: use only ASCII letters, digits and underscores, not starting with a digit"
                ),
            );
            return None;
        }
        let flag = |v: &Option<Value>, d: bool| match v {
            Some(Value::Bool(b)) => *b,
            _ => d,
        };
        let overlay = flag(&vals[1], false);
        self.declared = true;
        self.info.title = title.clone();
        self.info.shorttitle = title.clone();
        self.info.overlay = overlay;
        self.info.format = "inherit".to_owned();
        self.info.library = Some(LibraryInfo {
            title,
            overlay,
            dynamic_requests: flag(&vals[2], true),
            exports: Vec::new(),
        });
        self.mods[0].decl_span = Some(span);
        Some((
            crate::ir::Expr::Lit(Value::Void),
            QType::new(Qual::Const, Ty::Void),
        ))
    }

    // ---------- uses ----------

    /// `alias.CONST` or `alias.Enum.member`.
    pub(super) fn imported_value(&mut self, m: u32, rest: &str, span: Span) -> Option<Typed> {
        if let Some((en, member)) = rest.split_once('.') {
            let key = self.key_in(m, en);
            let Some(&id) = self.types.enum_ids.get(&key) else {
                let msg = format!(
                    "The library '{}' has no exported enum '{en}'",
                    self.lib_path(m)
                );
                self.err(span, msg);
                return None;
            };
            if !self.exported.contains(&key) {
                let msg = self.not_exported_msg(m, en);
                self.err(span, msg);
                return None;
            }
            let e = &self.types.enums[id as usize];
            let Some(ord) = e.members.iter().position(|x| x.0 == member) else {
                let msg = format!("The enum '{en}' has no member '{member}'");
                self.err(span, msg);
                return None;
            };
            let v = Value::Enum(ord as u32, e.members[ord].1.clone());
            return Some((
                crate::ir::Expr::Lit(v),
                QType::new(Qual::Const, Ty::Enum(e.name.clone())),
            ));
        }
        let key = self.key_in(m, rest);
        if let Some(why) = self.unavailable.get(&key) {
            let msg = format!(
                "'{rest}' of the library '{}' cannot be used by importing scripts: {why}",
                self.lib_path(m)
            );
            self.err(span, msg);
            return None;
        }
        let sym = self.ctxs[0]
            .scopes
            .first()
            .and_then(|g| g.get(&key))
            .cloned();
        match sym {
            Some(sym) if self.exported.contains(&key) => {
                let v = sym.known.clone().unwrap_or(Value::Na);
                Some((crate::ir::Expr::Lit(v), sym.qt))
            }
            Some(_) => {
                let msg = self.not_exported_msg(m, rest);
                self.err(span, msg);
                None
            }
            None if self.user_fns.contains_key(&key) => {
                self.err(span, format!("'{rest}' is a function; call it with '()'"));
                None
            }
            None => {
                let msg = format!(
                    "The library '{}' has no export named '{rest}'",
                    self.lib_path(m)
                );
                self.err(span, msg);
                None
            }
        }
    }

    /// `alias.f(...)`, `alias.method(obj, ...)`, `alias.Type.new(...)`.
    pub(super) fn imported_call(
        &mut self,
        m: u32,
        rest: &str,
        args: Vec<Arg>,
        callee_span: Span,
        span: Span,
    ) -> Option<Typed> {
        if let Some((ty, func)) = rest.rsplit_once('.') {
            let key = self.key_in(m, ty);
            if self.types.udt_ids.contains_key(&key) {
                if !self.exported.contains(&key) {
                    let msg = self.not_exported_msg(m, ty);
                    self.err(callee_span, msg);
                    return None;
                }
                if let Some(res) = self.udt_static(&key, func, args, span) {
                    return res;
                }
            }
            let msg = format!(
                "The library '{}' has no exported function '{rest}'",
                self.lib_path(m)
            );
            self.err(callee_span, msg);
            return None;
        }
        let key = self.key_in(m, rest);
        if !self.user_fns.contains_key(&key) {
            let msg = format!(
                "The library '{}' has no exported function '{rest}'",
                self.lib_path(m)
            );
            self.err(callee_span, msg);
            return None;
        }
        if !self.exported.contains(&key) {
            let msg = self.not_exported_msg(m, rest);
            self.err(callee_span, msg);
            return None;
        }
        let (idx, def) = self.pick_user_fn(&key, &args)?;
        self.user_call(&key, idx, def, args, span)
    }

    // ---------- the library itself ----------

    /// For a compiled library: checks every exported function with its
    /// declared parameter types (bodies are otherwise checked only when
    /// called), requires at least one export and lists the exports.
    pub(super) fn check_exports(&mut self, script: &'a ast::Script) {
        let mut exports = Vec::new();
        let mut prev_end = 0;
        for s in &script.stmts {
            let doc_names: &[&str] = match &s.kind {
                StmtKind::FnDef(f) if f.export => {
                    self.check_exported_fn(f);
                    let params: Vec<&str> = f
                        .params
                        .iter()
                        .map(|p| {
                            self.src
                                .get(p.span.start as usize..p.span.end as usize)
                                .unwrap_or("")
                        })
                        .collect();
                    exports.push(ExportInfo {
                        kind: if f.method {
                            ExportKind::Method
                        } else {
                            ExportKind::Function
                        },
                        name: f.name.name.clone(),
                        signature: format!("{}({})", f.name.name, params.join(", ")),
                        doc: String::new(),
                    });
                    &["function"]
                }
                StmtKind::TypeDef(t) if t.export => {
                    let fields: Vec<String> = t
                        .fields
                        .iter()
                        .map(|f| format!("{} {}", f.ty, f.name.name))
                        .collect();
                    exports.push(ExportInfo {
                        kind: ExportKind::Type,
                        name: t.name.name.clone(),
                        signature: format!("type {} {{ {} }}", t.name.name, fields.join(", ")),
                        doc: String::new(),
                    });
                    &["type"]
                }
                StmtKind::EnumDef(e) if e.export => {
                    let members: Vec<&str> =
                        e.variants.iter().map(|v| v.name.name.as_str()).collect();
                    exports.push(ExportInfo {
                        kind: ExportKind::Enum,
                        name: e.name.name.clone(),
                        signature: format!("enum {} {{ {} }}", e.name.name, members.join(", ")),
                        doc: String::new(),
                    });
                    &["enum"]
                }
                StmtKind::VarDecl(d) if d.export => {
                    let ty = d.ty.as_ref().map(ToString::to_string).unwrap_or_default();
                    let init = self
                        .src
                        .get(d.init.span.start as usize..d.init.span.end as usize)
                        .unwrap_or("");
                    exports.push(ExportInfo {
                        kind: ExportKind::Constant,
                        name: d.name.name.clone(),
                        signature: format!("const {ty} {} = {init}", d.name.name),
                        doc: String::new(),
                    });
                    &["variable"]
                }
                _ => &[],
            };
            if !doc_names.is_empty()
                && let Some(a) = script.annotations.iter().rev().find(|a| {
                    a.span.start >= prev_end
                        && a.span.end <= s.span.start
                        && (doc_names.contains(&a.name.as_str()) || a.name == "description")
                })
                && let Some(last) = exports.last_mut()
            {
                last.doc = a.value.clone();
            }
            prev_end = s.span.end;
        }
        if exports.is_empty() {
            let span = self.mods[0].decl_span.unwrap_or_default();
            self.err(
                span,
                "A library must export at least one function, method, type, enum or constant"
                    .to_owned(),
            );
        }
        if let Some(lib) = &mut self.info.library {
            lib.exports = exports;
        }
    }

    /// Checks an exported function's body with its declared parameter
    /// types: unqualified parameters as `series`, else as `simple`.
    fn check_exported_fn(&mut self, f: &'a ast::FnDef) {
        let mut types = Vec::new();
        for p in &f.params {
            let Some(t) = &p.ty else { return };
            let Some(ty) = self.type_ref(t) else { return };
            types.push((p.qualifier, ty));
        }
        let key = self.key(&f.name.name);
        let params = |q: Qual| -> Vec<QType> {
            types
                .iter()
                .map(|(pq, ty)| {
                    let qual = match pq {
                        Some(Qualifier::Simple) => Qual::Simple,
                        Some(Qualifier::Series) => Qual::Series,
                        _ => q,
                    };
                    QType::new(qual, ty.clone())
                })
                .collect()
        };
        let try_with = |c: &mut Self, q: Qual| -> Vec<Diagnostic> {
            let before = c.diags.len();
            c.export_rules += 1;
            c.instantiate(&key, f, params(q), &[]);
            c.export_rules -= 1;
            c.diags.split_off(before)
        };
        let series = try_with(self, Qual::Series);
        if series.is_empty() {
            return;
        }
        let simple = if types.iter().any(|(q, _)| q.is_none()) {
            try_with(self, Qual::Simple)
        } else {
            series.clone()
        };
        if !simple.is_empty() {
            self.diags.extend(series);
        }
    }

    /// Code that importing scripts run cannot use inputs: exported function
    /// bodies and any library function body.
    pub(super) fn input_forbidden(&self) -> bool {
        self.export_rules > 0 || (self.module != 0 && !self.at_global_scope())
    }
}
