//! Checking of reference types and the v6 type system additions:
//! user-defined types (`type`), enums, methods, generic collection calls
//! (`array.*`, `matrix.*`, `map.*`), field access and assignment.

use std::collections::HashMap;
use std::sync::Arc;

use super::{Arg, Checker, Sym, Typed, assign_op, coerce, dotted};
use crate::Span;
use crate::ast::{self, ExprKind, StmtKind};
use crate::builtins::registry;
use crate::collections::ops::{self, Op, Src};
use crate::ir::{Expr, Mode, PointPlace, Stmt, UdtInfo};
use crate::types::{QType, Qual, Ty, Value};

/// A user-defined type as the checker sees it.
#[derive(Clone, Debug)]
pub(super) struct UdtC {
    pub name: Arc<str>,
    pub fields: Vec<FieldC>,
}

#[derive(Clone, Debug)]
pub(super) struct FieldC {
    pub name: String,
    pub ty: Ty,
    pub varip: bool,
    pub default: FieldDefault,
}

/// The default value of a field, used by `T.new(...)` when the field is not
/// given. Pine allows "only a literal value or a compatible built-in
/// variable"; the variable is read each time an object is created.
#[derive(Clone, Debug)]
pub(super) enum FieldDefault {
    /// A literal or a constant expression, folded at compile time.
    Lit(Value),
    /// A built-in variable (`bar_index`, `time`, `close`, `syminfo.ticker`,
    /// …). It is lowered again at every `T.new` call site, so stateful
    /// variables (`ta.obv`) get a state of their own in the calling frame.
    Var { name: &'static str, ty: Ty },
}

/// An enum: member names and titles, in declaration order.
#[derive(Clone, Debug)]
pub(super) struct EnumC {
    pub name: Arc<str>,
    pub members: Vec<(String, Arc<str>)>,
}

/// Type tables collected before the statements are checked.
#[derive(Default)]
pub(super) struct Types {
    pub udts: Vec<UdtC>,
    pub udt_ids: HashMap<String, u32>,
    pub enums: Vec<EnumC>,
    pub enum_ids: HashMap<String, u32>,
}

impl Types {
    pub fn udt_infos(&self) -> Vec<UdtInfo> {
        self.udts
            .iter()
            .map(|u| UdtInfo {
                varip: u.fields.iter().map(|f| f.varip).collect(),
            })
            .collect()
    }

    pub fn enum_titles(&self) -> Vec<Vec<Arc<str>>> {
        self.enums
            .iter()
            .map(|e| e.members.iter().map(|m| m.1.clone()).collect())
            .collect()
    }
}

fn type_name(t: &ast::TypeRef) -> String {
    t.path
        .iter()
        .map(|p| p.name.as_str())
        .collect::<Vec<_>>()
        .join(".")
}

impl<'a> Checker<'a> {
    // ---------- type declarations ----------

    /// Registers every `type` and `enum` of the script before anything else
    /// is checked, so types may refer to each other (and to themselves).
    pub(super) fn register_types(&mut self, stmts: &'a [ast::Stmt]) {
        for s in stmts {
            let (name, export) = match &s.kind {
                StmtKind::TypeDef(t) => (&t.name, t.export),
                StmtKind::EnumDef(e) => (&e.name, e.export),
                _ => continue,
            };
            if export && !self.mods[self.module as usize].is_library {
                self.err(
                    name.span,
                    "'export' is only allowed in libraries".to_owned(),
                );
            }
            let key = self.key(&name.name);
            let taken = self.types.udt_ids.contains_key(&key)
                || self.types.enum_ids.contains_key(&key)
                || Ty::from_word(&name.name).is_some()
                || matches!(name.name.as_str(), "array" | "matrix" | "map");
            if taken {
                self.err(
                    name.span,
                    format!("The type '{}' is already defined", name.name),
                );
                continue;
            }
            let n: Arc<str> = Arc::from(key.as_str());
            if export {
                self.exported.insert(key.clone());
            }
            if let StmtKind::TypeDef(_) = s.kind {
                let id = self.types.udts.len() as u32;
                self.types.udt_ids.insert(key, id);
                self.types.udts.push(UdtC {
                    name: n,
                    fields: Vec::new(),
                });
            } else {
                let id = self.types.enums.len() as u32;
                self.types.enum_ids.insert(key, id);
                self.types.enums.push(EnumC {
                    name: n,
                    members: Vec::new(),
                });
            }
        }
        for s in stmts {
            match &s.kind {
                StmtKind::TypeDef(t) => self.type_fields(t),
                StmtKind::EnumDef(e) => self.enum_members(e),
                _ => {}
            }
        }
    }

    fn type_fields(&mut self, t: &'a ast::TypeDef) {
        let Some(&id) = self.types.udt_ids.get(&self.key(&t.name.name)) else {
            return;
        };
        if !self.types.udts[id as usize].fields.is_empty() {
            return; // a duplicate declaration (already reported)
        }
        let mut fields: Vec<FieldC> = Vec::new();
        for f in &t.fields {
            if fields.iter().any(|x| x.name == f.name.name) {
                self.err(
                    f.name.span,
                    format!("The field '{}' is already defined", f.name.name),
                );
                continue;
            }
            let Some(ty) = self.type_ref(&f.ty) else {
                continue;
            };
            let default = match &f.default {
                None => FieldDefault::Lit(Value::Na),
                Some(d) => match self.field_default(&f.name.name, d, &ty) {
                    Some(d) => d,
                    None => continue,
                },
            };
            fields.push(FieldC {
                name: f.name.name.clone(),
                ty,
                varip: f.varip,
                default,
            });
        }
        self.types.udts[id as usize].fields = fields;
    }

    /// Checks the default value `d` of field `field` of type `ty`.
    fn field_default(&mut self, field: &str, d: &'a ast::Expr, ty: &Ty) -> Option<FieldDefault> {
        // A built-in variable, unless a user symbol shadows its first part.
        let var = dotted(d).and_then(|path| {
            let head = path.split('.').next().unwrap_or("");
            if self.lookup(head).is_some() {
                return None;
            }
            registry()
                .vars
                .get_key_value(path.as_str())
                .map(|(&name, v)| (name, v.qt.ty.clone()))
        });
        // Types are registered before any variable exists, so a user variable
        // would read as "undeclared": say what is allowed instead.
        if let ExprKind::Ident(name) = &d.kind
            && var.is_none()
            && !registry().fns.contains_key(name.as_str())
        {
            self.err(
                d.span,
                format!(
                    "The default value of field '{field}' cannot be the variable '{name}': use a literal or a built-in variable such as 'bar_index', 'time' or 'close'"
                ),
            );
            return None;
        }
        // Calls of user functions (not known yet either) and of non-constant
        // built-ins: constant built-in calls (`color.new(color.red, 50)`)
        // still fold to literals below.
        let call_error = |c: &mut Self| {
            c.err(
                d.span,
                format!(
                    "The default value of field '{field}' cannot be the result of a function call: use a literal or a built-in variable such as 'bar_index', 'time' or 'close'"
                ),
            );
        };
        if let ExprKind::Call { callee, .. } = &d.kind
            && !dotted(callee).is_some_and(|n| registry().fns.contains_key(n.as_str()))
        {
            call_error(self);
            return None;
        }
        let (e, q) = self.expr(d)?;
        if !ty.accepts(&q.ty) {
            let msg = format!(
                "The default value of field '{field}' has type '{}' but the field is '{ty}'",
                q.ty
            );
            self.err(d.span, msg);
            return None;
        }
        if let Expr::Lit(v) = &e
            && q.qual == Qual::Const
        {
            return Some(match coerce(Expr::Lit(v.clone()), &q.ty, ty) {
                Expr::Lit(v) => FieldDefault::Lit(v),
                _ => FieldDefault::Lit(Value::Na),
            });
        }
        if let Some((name, vty)) = var {
            return Some(FieldDefault::Var { name, ty: vty });
        }
        if matches!(d.kind, ExprKind::Call { .. }) {
            call_error(self);
            return None;
        }
        self.err(
            d.span,
            format!(
                "The default value of field '{field}' cannot be an expression: use a literal or a built-in variable such as 'bar_index', 'time' or 'close'"
            ),
        );
        None
    }

    /// The expression `T.new(...)` uses for field `f` when it is not given.
    fn field_default_expr(&mut self, f: &FieldC) -> Expr {
        match &f.default {
            FieldDefault::Lit(v) => Expr::Lit(v.clone()),
            FieldDefault::Var { name, ty } => match registry().vars.get(name) {
                Some(v) => {
                    let (e, _) = self.builtin_var(v);
                    coerce(e, ty, &f.ty)
                }
                None => Expr::Lit(Value::Na),
            },
        }
    }

    fn enum_members(&mut self, e: &'a ast::EnumDef) {
        let Some(&id) = self.types.enum_ids.get(&self.key(&e.name.name)) else {
            return;
        };
        if !self.types.enums[id as usize].members.is_empty() {
            return;
        }
        let mut members: Vec<(String, Arc<str>)> = Vec::new();
        for v in &e.variants {
            if members.iter().any(|m| m.0 == v.name.name) {
                self.err(
                    v.name.span,
                    format!("The enum member '{}' is already defined", v.name.name),
                );
                continue;
            }
            let title: Arc<str> = match &v.title {
                None => Arc::from(v.name.name.as_str()),
                Some(t) => match self.expr(t) {
                    Some((Expr::Lit(Value::Str(s)), q)) if q.qual == Qual::Const => s,
                    Some(_) => {
                        self.err(
                            t.span,
                            "An enum member's title must be a const string".to_owned(),
                        );
                        continue;
                    }
                    None => continue,
                },
            };
            members.push((v.name.name.clone(), title));
        }
        if members.is_empty() {
            self.err(
                e.name.span,
                format!("The enum '{}' has no members", e.name.name),
            );
        }
        self.types.enums[id as usize].members = members;
    }

    /// Resolves a written type (`float`, `array<Zone>`, `map<string, float>`,
    /// `int[]`, `Dir`, …).
    pub(super) fn resolve_type(&self, t: &ast::TypeRef) -> Result<Ty, String> {
        self.resolve_type_in(self.module, t)
    }

    /// [`Self::resolve_type`] as module `m` sees it (`alias.Type` through its
    /// imports).
    pub(super) fn resolve_type_in(&self, m: u32, t: &ast::TypeRef) -> Result<Ty, String> {
        let name = type_name(t);
        let key = match self.alias_target_in(m, &name) {
            Some((lm, rest)) => {
                let key = self.key_in(lm, rest);
                let known =
                    self.types.udt_ids.contains_key(&key) || self.types.enum_ids.contains_key(&key);
                if known && !self.exported.contains(&key) {
                    return Err(self.not_exported_msg(lm, rest));
                }
                key
            }
            None => self.key_in(m, &name),
        };
        let base = if t.args.is_empty() {
            if let Some(ty) = Ty::from_word(&name) {
                ty
            } else if let Some(&id) = self.types.udt_ids.get(&key) {
                Ty::Udt(self.types.udts[id as usize].name.clone())
            } else if let Some(&id) = self.types.enum_ids.get(&key) {
                Ty::Enum(self.types.enums[id as usize].name.clone())
            } else if matches!(name.as_str(), "array" | "matrix" | "map") {
                return Err(format!(
                    "The type '{name}' needs type arguments, e.g. '{}'",
                    match name.as_str() {
                        "map" => "map<string, float>",
                        "matrix" => "matrix<float>",
                        _ => "array<float>",
                    }
                ));
            } else {
                return Err(format!("Unknown type '{name}'"));
            }
        } else {
            let args = t
                .args
                .iter()
                .map(|a| self.resolve_type_in(m, a))
                .collect::<Result<Vec<_>, _>>()?;
            for a in &args {
                if !ops::storable(a) {
                    return Err(format!("'{a}' cannot be used as a type argument"));
                }
            }
            match (name.as_str(), args.as_slice()) {
                ("array", [e]) => Ty::Array(Box::new(e.clone())),
                ("matrix", [e]) => Ty::Matrix(Box::new(e.clone())),
                ("map", [k, v]) => {
                    if !ops::key_type(k) {
                        return Err(format!(
                            "'{k}' cannot be a map key; keys must be int, float, bool, string, color or an enum"
                        ));
                    }
                    Ty::Map(Box::new(k.clone()), Box::new(v.clone()))
                }
                ("array" | "matrix" | "map", _) => {
                    return Err(format!("Wrong number of type arguments for '{name}'"));
                }
                _ => return Err(format!("The type '{name}' takes no type arguments")),
            }
        };
        Ok(if t.array {
            Ty::Array(Box::new(base))
        } else {
            base
        })
    }

    pub(super) fn udt_of(&self, ty: &Ty) -> Option<(u32, &UdtC)> {
        let Ty::Udt(n) = ty else { return None };
        let id = *self.types.udt_ids.get(&**n)?;
        Some((id, &self.types.udts[id as usize]))
    }

    // ---------- expressions ----------

    /// `Enum.member`, or `obj.field` (field access on a UDT instance).
    pub(super) fn field_expr(
        &mut self,
        base: &'a ast::Expr,
        field: &ast::Ident,
        span: Span,
    ) -> Option<Typed> {
        if let ExprKind::Ident(n) = &base.kind
            && self.lookup(n).is_none()
            && let Some(&id) = self.types.enum_ids.get(&self.key(n))
        {
            let en = &self.types.enums[id as usize];
            let Some(ord) = en.members.iter().position(|m| m.0 == field.name) else {
                let msg = format!("The enum '{n}' has no member '{}'", field.name);
                self.err(field.span, msg);
                return None;
            };
            let v = Value::Enum(ord as u32, en.members[ord].1.clone());
            return Some((
                Expr::Lit(v),
                QType::new(Qual::Const, Ty::Enum(en.name.clone())),
            ));
        }
        let (obj, oq) = self.expr(base)?;
        if oq.ty == Ty::Obj(crate::drawing::ObjKind::ChartPoint) {
            return self.point_field(obj, oq, field);
        }
        let Some((_, udt)) = self.udt_of(&oq.ty) else {
            let msg = if oq.ty == Ty::Na {
                "Cannot access a field of 'na'".to_owned()
            } else {
                format!("A value of type '{}' has no field '{}'", oq.ty, field.name)
            };
            self.err(span, msg);
            return None;
        };
        let Some(idx) = udt.fields.iter().position(|f| f.name == field.name) else {
            let msg = format!("The type '{}' has no field '{}'", udt.name, field.name);
            self.err(field.span, msg);
            return None;
        };
        let ty = udt.fields[idx].ty.clone();
        Some((
            Expr::GetField {
                obj: Box::new(obj),
                field: idx as u32,
                name: Arc::from(field.name.as_str()),
                span,
            },
            QType::new(Qual::Series, ty),
        ))
    }

    /// `obj.field := value` (or a compound assignment).
    pub(super) fn set_field(
        &mut self,
        base: &'a ast::Expr,
        field: &ast::Ident,
        a: &'a ast::Assign,
        span: Span,
    ) -> Option<(Stmt, Option<QType>)> {
        let (obj, oq) = self.expr(base)?;
        if oq.ty == Ty::Obj(crate::drawing::ObjKind::ChartPoint) {
            return self.set_point_field(base, field, a, span);
        }
        let Some((_, udt)) = self.udt_of(&oq.ty) else {
            let msg = format!(
                "Only fields of user-defined types can be assigned; '{}' has type '{}'",
                dotted(base).unwrap_or_else(|| "the value".to_owned()),
                oq.ty
            );
            self.err(a.target.span, msg);
            return None;
        };
        let Some(idx) = udt.fields.iter().position(|f| f.name == field.name) else {
            let msg = format!("The type '{}' has no field '{}'", udt.name, field.name);
            self.err(field.span, msg);
            return None;
        };
        let fty = udt.fields[idx].ty.clone();
        let (value, vq) = self.expr(&a.value)?;
        let op = assign_op(a.op);
        let result = match op {
            None => vq.ty.clone(),
            Some(op) => self.binary_ty(op, &fty, &vq.ty, span)?,
        };
        if !fty.accepts(&result) {
            let msg = format!(
                "Cannot assign a value of type '{result}' to field '{}' of type '{fty}'",
                field.name
            );
            self.err(a.value.span, msg);
            return None;
        }
        let value = if op.is_none() {
            coerce(value, &vq.ty, &fty)
        } else {
            value
        };
        Some((
            Stmt::SetField {
                obj,
                field: idx as u32,
                op,
                value,
                span,
            },
            None,
        ))
    }

    /// `p.price := value` where `p` is a variable or an object field.
    fn set_point_field(
        &mut self,
        base: &'a ast::Expr,
        field: &ast::Ident,
        a: &'a ast::Assign,
        span: Span,
    ) -> Option<(Stmt, Option<QType>)> {
        let place = match &base.kind {
            ExprKind::Ident(name) => match self.lookup(name) {
                Some((sym, false)) => Some(PointPlace::Slot(sym.slot)),
                Some((_, true)) => {
                    let msg = format!("Cannot modify global variable '{name}' in function");
                    self.err(a.target.span, msg);
                    return None;
                }
                None => None,
            },
            ExprKind::Field {
                base: owner,
                field: f,
            } => {
                let (obj, oq) = self.expr(owner)?;
                let idx = self
                    .udt_of(&oq.ty)
                    .and_then(|(_, u)| u.fields.iter().position(|x| x.name == f.name));
                idx.map(|i| PointPlace::Field(obj, i as u32))
            }
            _ => None,
        };
        let Some(place) = place else {
            self.err(
                a.target.span,
                "Fields of a 'chart.point' can only be assigned through a variable or an object \
                 field; copy the point to a variable first"
                    .to_owned(),
            );
            return None;
        };
        let (idx, fty) = match field.name.as_str() {
            "index" => (0, Ty::Int),
            "time" => (1, Ty::Int),
            "price" => (2, Ty::Float),
            other => {
                let msg = format!("'chart.point' has no field '{other}'; use index, time or price");
                self.err(field.span, msg);
                return None;
            }
        };
        let (value, vq) = self.expr(&a.value)?;
        let op = assign_op(a.op);
        let result = match op {
            None => vq.ty.clone(),
            Some(op) => self.binary_ty(op, &fty, &vq.ty, span)?,
        };
        if !fty.accepts(&result) {
            let msg = format!(
                "Cannot assign a value of type '{result}' to field '{}' of type '{fty}'",
                field.name
            );
            self.err(a.value.span, msg);
            return None;
        }
        Some((
            Stmt::SetPoint {
                place,
                field: idx,
                op,
                value,
                span,
            },
            None,
        ))
    }

    /// Lowers a typed collection call from `ops::resolve`.
    fn lower_coll(
        &mut self,
        name: &str,
        type_args: &[Ty],
        args: Vec<Arg>,
        span: Span,
    ) -> Option<Typed> {
        let spec: Vec<(Option<&str>, &Ty)> =
            args.iter().map(|a| (a.0.as_deref(), &a.2.ty)).collect();
        let r = match ops::resolve(name, type_args, &spec) {
            Ok(r) => r,
            Err(m) => {
                self.err(span, m);
                return None;
            }
        };
        let exprs = r
            .args
            .iter()
            .map(|src| match src {
                Src::Arg(i, ty) => coerce(args[*i].1.clone(), &args[*i].2.ty, ty),
                Src::Default(v) => Expr::Lit(v.clone()),
            })
            .collect();
        Some((
            Expr::Coll {
                op: r.op,
                int_elem: r.int_elem,
                args: exprs,
                span,
            },
            QType::new(Qual::Series, r.ret),
        ))
    }

    /// `array.new<float>(…)`, `array.push(a, x)`, `map.get(m, k)`, ….
    pub(super) fn coll_call(
        &mut self,
        name: &str,
        type_args: &'a [ast::TypeRef],
        args: Vec<Arg>,
        span: Span,
    ) -> Option<Typed> {
        let mut tys = Vec::new();
        for t in type_args {
            tys.push(self.type_ref(t)?);
        }
        self.lower_coll(name, &tys, args, span)
    }

    /// `str.tostring(array)`: the array's elements in brackets.
    pub(super) fn array_tostring(&mut self, args: &[Arg], span: Span) -> Option<Typed> {
        let [(None, e, q, _)] = args else {
            return None;
        };
        if !matches!(q.ty, Ty::Array(_)) {
            return None;
        }
        Some((
            Expr::Coll {
                op: Op::ArrToString,
                int_elem: false,
                args: vec![e.clone()],
                span,
            },
            QType::new(Qual::Series, Ty::Str),
        ))
    }

    /// `str.split(string, separator)`: an `array<string>`.
    pub(super) fn str_split(&mut self, args: Vec<Arg>, span: Span) -> Option<Typed> {
        const NAMES: [&str; 2] = ["string", "separator"];
        let mut slots: [Option<Expr>; 2] = [None, None];
        for (i, (name, e, q, aspan)) in args.into_iter().enumerate() {
            let idx = match name.as_deref() {
                None if i < 2 => i,
                None => {
                    self.err(
                        aspan,
                        "Too many arguments for 'str.split': it takes at most 2".to_owned(),
                    );
                    return None;
                }
                Some(n) => match NAMES.iter().position(|p| *p == n) {
                    Some(p) => p,
                    None => {
                        self.err(aspan, format!("'str.split' has no argument named '{n}'"));
                        return None;
                    }
                },
            };
            if !matches!(q.ty, Ty::Str | Ty::Na) {
                self.err(
                    aspan,
                    format!(
                        "Cannot call 'str.split' with argument '{}' of type '{}'; 'string' is expected",
                        NAMES[idx], q.ty
                    ),
                );
                return None;
            }
            slots[idx] = Some(e);
        }
        let [Some(s), Some(sep)] = slots else {
            let missing = NAMES[if slots[0].is_none() { 0 } else { 1 }];
            self.err(
                span,
                format!("Missing required argument '{missing}' in call to 'str.split'"),
            );
            return None;
        };
        Some((
            Expr::Coll {
                op: Op::StrSplit,
                int_elem: false,
                args: vec![s, sep],
                span,
            },
            QType::new(Qual::Series, Ty::Array(Box::new(Ty::Str))),
        ))
    }

    /// `Type.new(...)` and `Type.copy(obj)`. `None` if `ty_name` is not a
    /// user-defined type.
    pub(super) fn udt_static(
        &mut self,
        ty_name: &str,
        func: &str,
        args: Vec<Arg>,
        span: Span,
    ) -> Option<Option<Typed>> {
        let &id = self.types.udt_ids.get(ty_name)?;
        let udt = self.types.udts[id as usize].clone();
        let ty = Ty::Udt(udt.name.clone());
        match func {
            "new" => {}
            "copy" => {
                let [(None, e, q, asp)] = args.as_slice() else {
                    self.err(
                        span,
                        format!("'{ty_name}.copy' takes one argument: the object"),
                    );
                    return Some(None);
                };
                if !ty.accepts(&q.ty) {
                    let msg = format!(
                        "Cannot call '{ty_name}.copy' with an argument of type '{}'",
                        q.ty
                    );
                    self.err(*asp, msg);
                    return Some(None);
                }
                return Some(Some((
                    Expr::Coll {
                        op: Op::UdtCopy,
                        int_elem: false,
                        args: vec![e.clone()],
                        span,
                    },
                    QType::new(Qual::Series, ty),
                )));
            }
            _ => {
                self.err(
                    span,
                    format!("The type '{ty_name}' has no built-in function '{func}'; use 'new' or 'copy'"),
                );
                return Some(None);
            }
        }
        let mut vals: Vec<Option<Expr>> = vec![None; udt.fields.len()];
        let mut pos = 0;
        for (n, e, q, asp) in args {
            let fi = match &n {
                None => {
                    pos += 1;
                    pos - 1
                }
                Some(n) => match udt.fields.iter().position(|f| &f.name == n) {
                    Some(i) => i,
                    None => {
                        self.err(asp, format!("The type '{ty_name}' has no field '{n}'"));
                        return Some(None);
                    }
                },
            };
            let Some(f) = udt.fields.get(fi) else {
                let msg = format!(
                    "Too many arguments for '{ty_name}.new': the type has {} fields",
                    udt.fields.len()
                );
                self.err(asp, msg);
                return Some(None);
            };
            if vals[fi].is_some() {
                self.err(asp, format!("The field '{}' is given twice", f.name));
                return Some(None);
            }
            if !f.ty.accepts(&q.ty) {
                let msg = format!(
                    "Cannot assign a value of type '{}' to field '{}' of type '{}'",
                    q.ty, f.name, f.ty
                );
                self.err(asp, msg);
                return Some(None);
            }
            vals[fi] = Some(coerce(e, &q.ty, &f.ty));
        }
        let args = vals
            .into_iter()
            .zip(&udt.fields)
            .map(|(v, f)| match v {
                Some(v) => v,
                None => self.field_default_expr(f),
            })
            .collect();
        Some(Some((
            Expr::New { ty: id, args },
            QType::new(Qual::Series, ty),
        )))
    }

    /// Whether a user-defined method `f` accepts a receiver of type `ty`.
    pub(super) fn has_method(&self, f: &str, ty: &Ty) -> bool {
        self.method_keys(f).iter().any(|key| {
            self.user_fns.get(key).is_some_and(|defs| {
                defs.iter().any(|d| {
                    d.method
                        && d.params
                            .first()
                            .and_then(|p| p.ty.as_ref())
                            .is_some_and(|t| {
                                self.resolve_type_in(self.def_mod(d), t)
                                    .is_ok_and(|t| t.accepts(ty))
                            })
                })
            })
        })
    }

    /// `recv.f(args)`: a user method, a built-in method of the receiver's
    /// namespace (`array.f(recv, args)`), or `obj.copy()`.
    pub(super) fn method_call(
        &mut self,
        base: &'a ast::Expr,
        field: &ast::Ident,
        args: Vec<Arg>,
        span: Span,
    ) -> Option<Typed> {
        let (recv, rq) = self.expr(base)?;
        let mut all: Vec<Arg> = Vec::with_capacity(args.len() + 1);
        all.push((None, recv, rq.clone(), base.span));
        all.extend(args);
        let f = field.name.as_str();
        // Own methods first, then the exported methods of imported libraries.
        for key in self.method_keys(f) {
            let Some(defs) = self.user_fns.get(&key) else {
                continue;
            };
            let methods: Vec<(usize, &'a ast::FnDef)> = defs
                .iter()
                .copied()
                .enumerate()
                .filter(|(_, d)| d.method)
                .collect();
            for (idx, def) in methods {
                let first = def.params.first().and_then(|p| p.ty.as_ref());
                let ok = match first {
                    Some(t) => self
                        .resolve_type_in(self.def_mod(def), t)
                        .is_ok_and(|t| t.accepts(&rq.ty)),
                    None => false,
                };
                if ok {
                    return self.user_call(&key, idx, def, all, span);
                }
            }
        }
        if let Some(ns) = rq.ty.method_namespace() {
            let full = format!("{ns}.{f}");
            if ops::is_collection_fn(&full) {
                return self.lower_coll(&full, &[], all, span);
            }
            if full == "str.split" {
                return self.str_split(all, span);
            }
            if full == "str.tostring"
                && let Some(t) = self.array_tostring(&all, span)
            {
                return Some(t);
            }
            if let Some((&key, overloads)) = registry().fns.get_key_value(full.as_str()) {
                return self.builtin_call(key, overloads, all, span);
            }
        }
        if f == "copy" && self.udt_of(&rq.ty).is_some() {
            if all.len() != 1 {
                self.err(span, "'copy()' takes no arguments".to_owned());
                return None;
            }
            return Some((
                Expr::Coll {
                    op: Op::UdtCopy,
                    int_elem: false,
                    args: vec![all.remove(0).1],
                    span,
                },
                QType::new(Qual::Series, rq.ty),
            ));
        }
        let msg = if rq.ty == Ty::Na {
            format!("Cannot call the method '{f}' on 'na'")
        } else {
            format!(
                "Could not find method '{f}' for a value of type '{}'",
                rq.ty
            )
        };
        self.err(field.span, msg);
        None
    }

    /// `input.enum(defval, title, options, …)`: a string input whose options
    /// are the member titles; the value is converted back to the member.
    pub(super) fn input_enum(&mut self, mut args: Vec<Arg>, span: Span) -> Option<Typed> {
        let Some(first) = args.first() else {
            self.err(
                span,
                "Missing required argument 'defval' in call to 'input.enum'".to_owned(),
            );
            return None;
        };
        let (Expr::Lit(Value::Enum(_, title)), Ty::Enum(en)) = (&first.1, &first.2.ty) else {
            let msg = format!(
                "The 'defval' of 'input.enum' must be an enum member, got '{}'",
                first.2
            );
            self.err(first.3, msg);
            return None;
        };
        let en = en.clone();
        let enum_id = *self.types.enum_ids.get(&*en)?;
        let titles: Vec<Arc<str>> = self.types.enums[enum_id as usize]
            .members
            .iter()
            .map(|m| m.1.clone())
            .collect();
        args[0].1 = Expr::Lit(Value::Str(title.clone()));
        args[0].2 = QType::new(Qual::Const, Ty::Str);
        let mut has_options = false;
        for a in args.iter_mut() {
            if a.0.as_deref() == Some("options") {
                has_options = true;
                let Expr::Tuple(items) = &a.1 else {
                    self.err(
                        a.3,
                        "Input 'options' must be a list like [E.a, E.b]".to_owned(),
                    );
                    return None;
                };
                let mut out = Vec::new();
                for it in items {
                    match it {
                        Expr::Lit(Value::Enum(_, t)) => out.push(Expr::Lit(Value::Str(t.clone()))),
                        _ => {
                            self.err(a.3, format!("Input 'options' must be members of '{en}'"));
                            return None;
                        }
                    }
                }
                a.1 = Expr::Tuple(out);
            }
        }
        if !has_options {
            args.push((
                Some("options".to_owned()),
                Expr::Tuple(
                    titles
                        .iter()
                        .map(|t| Expr::Lit(Value::Str(t.clone())))
                        .collect(),
                ),
                QType::new(Qual::Const, Ty::Tuple(vec![Ty::Str; titles.len()])),
                span,
            ));
        }
        let overloads = registry().fns.get("input.string")?;
        let (e, _) = self.builtin_call("input.string", overloads, args, span)?;
        Some((
            Expr::EnumOf {
                enum_id,
                inner: Box::new(e),
            },
            QType::new(Qual::Input, Ty::Enum(en)),
        ))
    }

    /// Element and index types of `for … in` over a reference value.
    pub(super) fn for_in_types(&mut self, ty: &Ty, pair: bool, span: Span) -> Option<(Ty, Ty)> {
        match ty {
            Ty::Array(e) => Some((Ty::Int, (**e).clone())),
            Ty::Matrix(e) => Some((Ty::Int, Ty::Array(e.clone()))),
            Ty::Map(k, v) if pair => Some(((**k).clone(), (**v).clone())),
            Ty::Map(..) => {
                self.err(
                    span,
                    "Iterate over a map with 'for [key, value] in m'".to_owned(),
                );
                None
            }
            _ => None,
        }
    }

    /// Picks the overload of user function `name` that accepts `args`:
    /// the one with the fewest conversions; untyped parameters accept
    /// anything at a higher cost than an exact type.
    pub(super) fn pick_user_fn(
        &mut self,
        name: &str,
        args: &[Arg],
    ) -> Option<(usize, &'a ast::FnDef)> {
        let defs = self.user_fns.get(name)?.clone();
        if defs.len() == 1 {
            return Some((0, defs[0]));
        }
        let mut best: Option<(u32, usize)> = None;
        for (idx, def) in defs.iter().enumerate() {
            let mut cost = 0;
            let mut ok = true;
            let mut pos = 0;
            let mut seen = vec![false; def.params.len()];
            for (n, _, q, _) in args {
                let pi = match n {
                    None => {
                        pos += 1;
                        pos - 1
                    }
                    Some(n) => match def.params.iter().position(|p| &p.name.name == n) {
                        Some(i) => i,
                        None => {
                            ok = false;
                            break;
                        }
                    },
                };
                let Some(p) = def.params.get(pi) else {
                    ok = false;
                    break;
                };
                seen[pi] = true;
                match &p.ty {
                    None => cost += 2,
                    Some(t) => match self.resolve_type_in(self.def_mod(def), t) {
                        Ok(t) if t == q.ty => {}
                        Ok(t) if t.accepts(&q.ty) => cost += 1,
                        _ => {
                            ok = false;
                            break;
                        }
                    },
                }
            }
            ok &= def
                .params
                .iter()
                .zip(&seen)
                .all(|(p, s)| *s || p.default.is_some());
            if ok && best.is_none_or(|b| cost < b.0) {
                best = Some((cost, idx));
            }
        }
        // No overload fits: report against the first one for a clear message.
        let idx = best.map_or(0, |b| b.1);
        Some((idx, defs[idx]))
    }

    /// Declares the `for … in` loop variables over a reference value.
    pub(super) fn declare_loop_var(&mut self, name: &ast::Ident, ty: Ty) -> u32 {
        let slot = self.alloc_slot(Mode::Normal);
        self.declare(
            name,
            Sym {
                slot,
                qt: QType::new(Qual::Series, ty),
                known: None,
                is_const: false,
                explicit_qual: None,
                quotient: false,
            },
        );
        slot
    }
}
