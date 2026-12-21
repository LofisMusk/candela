//! Type checking of `request.security` and `request.security_lower_tf`.
//!
//! The requested expression is lowered like any other argument (its `ta.*`
//! states and user-function frames get sites in the current function), so the
//! runtime can evaluate it in place inside the requested context. Symbol,
//! timeframe and flags must be `simple`: dynamic (`series`) requests are not
//! supported.

use super::{Checker, Typed};
use crate::Span;
use crate::ast;
use crate::ir::{Expr, ReqExpr};
use crate::types::{QType, Qual, Ty, Value};

/// Pine v6's limit on unique `request.*` calls per script.
pub(crate) const MAX_REQUESTS: u32 = 40;

const SECURITY: &[&str] = &[
    "symbol",
    "timeframe",
    "expression",
    "gaps",
    "lookahead",
    "ignore_invalid_symbol",
    "currency",
    "calc_bars_count",
];

const LOWER_TF: &[&str] = &[
    "symbol",
    "timeframe",
    "expression",
    "ignore_invalid_symbol",
    "currency",
    "ignore_invalid_timeframe",
    "calc_bars_count",
];

impl<'a> Checker<'a> {
    /// `request.security(...)` / `request.security_lower_tf(...)`.
    pub(super) fn request_call(
        &mut self,
        name: &str,
        args: &'a [ast::Arg],
        span: Span,
    ) -> Option<Typed> {
        let lower = name == "request.security_lower_tf";
        let params = if lower { LOWER_TF } else { SECURITY };
        let mut bound: Vec<Option<&'a ast::Arg>> = vec![None; params.len()];
        let mut next = 0;
        for a in args {
            let idx = match &a.name {
                Some(n) => match params.iter().position(|p| *p == n.name) {
                    Some(i) => i,
                    None => {
                        self.err(
                            n.span,
                            format!("'{name}' has no parameter named '{}'", n.name),
                        );
                        return None;
                    }
                },
                None => {
                    let i = next;
                    next += 1;
                    i
                }
            };
            if idx >= params.len() {
                self.err(
                    a.span,
                    format!(
                        "Too many arguments for '{name}': it takes at most {}",
                        params.len()
                    ),
                );
                return None;
            }
            if bound[idx].is_some() {
                self.err(
                    a.span,
                    format!("Argument '{}' of '{name}' is given twice", params[idx]),
                );
                return None;
            }
            bound[idx] = Some(a);
        }
        for (i, p) in params.iter().enumerate().take(3) {
            if bound[i].is_none() {
                self.err(span, format!("Missing argument '{p}' of '{name}'"));
                return None;
            }
        }
        self.req_count += 1;
        if self.req_count > MAX_REQUESTS {
            self.err(
                span,
                format!(
                    "Too many 'request.*' calls: a script can make at most {MAX_REQUESTS} \
                     unique requests"
                ),
            );
            return None;
        }
        if self.req_depth > 0 {
            self.err(
                span,
                format!(
                    "'{name}' inside the expression of another 'request.*' call (nested \
                     requests) is not supported yet"
                ),
            );
            return None;
        }

        let get = |n: &str| -> Option<&'a ast::Arg> {
            params.iter().position(|p| *p == n).and_then(|i| bound[i])
        };
        let symbol = self.req_arg(name, get("symbol"), "symbol", &[Ty::Str], Value::Na)?;
        let timeframe = self.req_arg(name, get("timeframe"), "timeframe", &[Ty::Str], Value::Na)?;
        self.req_depth += 1;
        let expr = get("expression").map(|a| (a, self.expr(&a.value)));
        self.req_depth -= 1;
        let Some((expr_arg, Some((expr, eq)))) = expr else {
            return None;
        };
        let gaps = self.req_arg(
            name,
            get("gaps"),
            "gaps",
            &[Ty::Str],
            Value::str("gaps_off"),
        )?;
        let lookahead = self.req_arg(
            name,
            get("lookahead"),
            "lookahead",
            &[Ty::Str],
            Value::str("lookahead_off"),
        )?;
        let ignore_invalid_symbol = self.req_arg(
            name,
            get("ignore_invalid_symbol"),
            "ignore_invalid_symbol",
            &[Ty::Bool],
            Value::Bool(false),
        )?;
        let ignore_invalid_timeframe = self.req_arg(
            name,
            get("ignore_invalid_timeframe"),
            "ignore_invalid_timeframe",
            &[Ty::Bool],
            Value::Bool(false),
        )?;
        let currency = self.req_arg(name, get("currency"), "currency", &[Ty::Str], Value::Na)?;
        let calc_bars_count = self.req_arg(
            name,
            get("calc_bars_count"),
            "calc_bars_count",
            &[Ty::Int],
            Value::Na,
        )?;

        let ret = self.request_type(name, lower, &eq.ty, expr_arg.span)?;
        let arity = match &eq.ty {
            Ty::Tuple(items) => Some(items.len() as u32),
            _ => None,
        };
        let r = ReqExpr {
            lower,
            symbol,
            timeframe,
            expr,
            gaps,
            lookahead,
            ignore_invalid_symbol,
            ignore_invalid_timeframe,
            currency,
            calc_bars_count,
            arity,
            span,
        };
        Some((Expr::Request(Box::new(r)), QType::new(Qual::Series, ret)))
    }

    /// The result type: the expression's type (`request.security`) or arrays
    /// of it (`request.security_lower_tf`), element-wise for tuples.
    fn request_type(&mut self, name: &str, lower: bool, ty: &Ty, span: Span) -> Option<Ty> {
        let one = |t: &Ty| -> Result<Ty, String> {
            let t = if *t == Ty::Na { Ty::Float } else { t.clone() };
            match &t {
                Ty::Void | Ty::Plot | Ty::Hline | Ty::Tuple(_) => Err(format!(
                    "The expression of '{name}' must return a value, not '{t}'"
                )),
                Ty::Obj(_) => Err(format!(
                    "'{name}' cannot return drawing objects ('{t}'); request the values and \
                     draw on the chart instead"
                )),
                _ if lower
                    && !matches!(t, Ty::Int | Ty::Float | Ty::Bool | Ty::Str | Ty::Color) =>
                {
                    Err(format!(
                        "The expression of '{name}' must return int, float, bool, string or \
                         color values (or a tuple of them), not '{t}'"
                    ))
                }
                _ if lower => Ok(Ty::Array(Box::new(t))),
                _ => Ok(t),
            }
        };
        let res = match ty {
            Ty::Tuple(items) => items
                .iter()
                .map(one)
                .collect::<Result<Vec<_>, _>>()
                .map(Ty::Tuple),
            t => one(t),
        };
        match res {
            Ok(t) => Some(t),
            Err(m) => {
                self.err(span, m);
                None
            }
        }
    }

    /// Lowers an optional `simple` argument of one of the given types.
    fn req_arg(
        &mut self,
        name: &str,
        arg: Option<&'a ast::Arg>,
        param: &str,
        tys: &[Ty],
        default: Value,
    ) -> Option<Expr> {
        let Some(a) = arg else {
            return Some(Expr::Lit(default));
        };
        let (x, q) = self.expr(&a.value)?;
        let ok_ty =
            q.ty == Ty::Na || tys.contains(&q.ty) || (tys.contains(&Ty::Float) && q.ty == Ty::Int);
        if !ok_ty {
            let want = tys
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" or ");
            self.err(
                a.value.span,
                format!(
                    "Cannot call '{name}' with argument '{param}' of type '{}': a 'simple {want}' \
                     is expected",
                    q.ty
                ),
            );
            return None;
        }
        if q.qual > Qual::Simple {
            self.err(
                a.value.span,
                format!(
                    "Cannot call '{name}' with a 'series {}' argument '{param}': a 'simple' value \
                     is expected. Requests whose symbol, timeframe or settings change from bar to \
                     bar (dynamic requests) are not supported yet",
                    q.ty
                ),
            );
            return None;
        }
        Some(x)
    }
}
