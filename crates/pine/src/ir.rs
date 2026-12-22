//! Typed intermediate representation produced by the checker and executed by
//! the runtime. Names are resolved to slots; every stateful call has a site.

use crate::Span;
use crate::ast::BinaryOp;
use crate::builtins::{BarVar, HostVar, PureFn, Spec};
use crate::collections::Op;
use crate::drawing::DrawFn;
use crate::output::OutputKind;
use crate::state::StateKind;
use crate::strategy::{StratCmd, StratFn, StratVar, TradeField};
use crate::types::Value;

/// Runtime facts about a user-defined type.
#[derive(Clone, Debug)]
pub(crate) struct UdtInfo {
    /// `varip` fields (kept across realtime updates).
    pub varip: Vec<bool>,
}

/// How a variable keeps its value between bars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Normal,
    Var,
    Varip,
}

#[derive(Clone, Debug)]
pub(crate) struct SlotInfo {
    pub mode: Mode,
    /// Referenced with `[n]`: keep history.
    pub hist: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum SiteKind {
    User(u32),
    State,
}

/// A user function instance (or the script body).
#[derive(Clone, Debug)]
pub(crate) struct FnIr {
    pub params: Vec<u32>,
    pub slots: Vec<SlotInfo>,
    pub sites: Vec<SiteKind>,
    pub body: Block,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Block {
    pub stmts: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
}

#[derive(Clone, Debug)]
pub(crate) enum Stmt {
    Decl {
        slot: u32,
        mode: Mode,
        init: Expr,
    },
    Tuple {
        slots: Vec<Option<u32>>,
        init: Expr,
        span: Span,
    },
    Assign {
        slot: u32,
        op: Option<BinaryOp>,
        value: Expr,
        span: Span,
    },
    Expr(Expr),
    /// `obj.field := value` (and `+=`, …) on a user-defined type instance.
    SetField {
        obj: Expr,
        field: u32,
        op: Option<BinaryOp>,
        value: Expr,
        span: Span,
    },
    /// `p.price := value` (and `+=`, …) on a `chart.point`: stores a new
    /// point in the variable or object field that holds `p`.
    SetPoint {
        place: PointPlace,
        /// 0 = index, 1 = time, 2 = price.
        field: u8,
        op: Option<BinaryOp>,
        value: Expr,
        span: Span,
    },
    Break,
    Continue,
}

/// Where an assigned `chart.point` lives.
#[derive(Clone, Debug)]
pub(crate) enum PointPlace {
    /// A variable of this frame.
    Slot(u32),
    /// A field of a user-defined type instance.
    Field(Expr, u32),
}

#[derive(Clone, Debug)]
pub(crate) enum Expr {
    Lit(Value),
    Local(u32),
    Global(u32),
    Hist {
        global: bool,
        slot: u32,
        offset: Box<Expr>,
        span: Span,
    },
    /// `(expr)[n]`: stores `inner` in a hidden slot with history, then reads it.
    HistOf {
        slot: u32,
        inner: Box<Expr>,
        offset: Box<Expr>,
        span: Span,
    },
    Bar(BarVar),
    BarHist {
        var: BarVar,
        offset: Box<Expr>,
        span: Span,
    },
    Host(HostVar),
    ToFloat(Box<Expr>),
    /// Truncates a `float` to an `int` (`na` stays `na`).
    ToInt(Box<Expr>),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Binary {
        op: BinaryOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
        span: Span,
    },
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
    Call {
        f: PureFn,
        name: &'static str,
        args: Vec<Expr>,
        span: Span,
    },
    Spec {
        kind: Spec,
        args: Vec<Expr>,
        span: Span,
    },
    State {
        kind: StateKind,
        name: &'static str,
        site: u32,
        /// The window length is a `series` (see `state::Rolling`).
        rolling: bool,
        args: Vec<Expr>,
        span: Span,
    },
    User {
        func: u32,
        site: u32,
        args: Vec<Expr>,
    },
    Tuple(Vec<Expr>),
    If {
        branches: Vec<(Expr, Block)>,
        else_body: Option<Block>,
    },
    Switch {
        subject: Option<Box<Expr>>,
        arms: Vec<(Option<Expr>, Block)>,
    },
    For {
        var: u32,
        from: Box<Expr>,
        to: Box<Expr>,
        step: Option<Box<Expr>>,
        body: Block,
        span: Span,
    },
    ForIn {
        index: Option<u32>,
        var: u32,
        iter: Box<Expr>,
        body: Block,
    },
    While {
        cond: Box<Expr>,
        body: Block,
        span: Span,
    },
    Input(u32),
    InputSource(u32),
    /// A `strategy.*` command.
    Strat {
        cmd: StratCmd,
        args: Vec<Expr>,
        span: Span,
    },
    /// A `strategy.*` variable.
    StratVar(StratVar),
    StratFn {
        func: StratFn,
        arg: Box<Expr>,
        span: Span,
    },
    /// `strategy.opentrades.*` / `strategy.closedtrades.*`.
    Trade {
        open: bool,
        field: TradeField,
        index: Box<Expr>,
    },
    /// An `array.*` / `matrix.*` / `map.*` function (or `obj.copy()`).
    Coll {
        op: Op,
        /// The element type is `int`.
        int_elem: bool,
        args: Vec<Expr>,
        span: Span,
    },
    /// `Type.new(...)`: field values in declaration order.
    New {
        ty: u32,
        args: Vec<Expr>,
    },
    /// `obj.field`.
    GetField {
        obj: Box<Expr>,
        field: u32,
        name: std::sync::Arc<str>,
        span: Span,
    },
    /// The member of enum `enum_id` whose title is the string `inner`
    /// (`input.enum`).
    EnumOf {
        enum_id: u32,
        inner: Box<Expr>,
    },
    /// `alert(message, freq)`.
    Alert {
        message: Box<Expr>,
        freq: Box<Expr>,
        span: Span,
    },
    /// `alertcondition(condition, ...)`: records the condition of `id`.
    AlertCondition {
        id: u32,
        cond: Box<Expr>,
    },
    /// A drawing-object function (reads and writes the object store).
    Draw {
        f: DrawFn,
        name: &'static str,
        args: Vec<Expr>,
        span: Span,
    },
    /// `request.security` / `request.security_lower_tf` (`src/request/`).
    Request(Box<ReqExpr>),
    Output {
        id: u32,
        kind: OutputKind,
        values: Vec<Expr>,
        colors: Vec<Expr>,
        /// Arguments fixed for the whole run but not known at compile time
        /// (`input`/`simple`): evaluated once and exposed by `Runtime::plots`.
        props: Vec<(&'static str, Expr)>,
    },
}

/// A `request.security` / `request.security_lower_tf` call. The symbol,
/// timeframe may change from bar to bar, the flags are `simple`; `expr` is evaluated in the requested
/// context (a shadow runtime over the requested bars).
#[derive(Clone, Debug)]
pub(crate) struct ReqExpr {
    /// `request.security_lower_tf` (returns arrays of intrabar values).
    pub lower: bool,
    pub symbol: Expr,
    pub timeframe: Expr,
    pub expr: Expr,
    pub gaps: Expr,
    pub lookahead: Expr,
    pub ignore_invalid_symbol: Expr,
    pub ignore_invalid_timeframe: Expr,
    pub currency: Expr,
    pub calc_bars_count: Expr,
    /// Number of tuple elements of `expr` (`None`: not a tuple).
    pub arity: Option<u32>,
    /// `expr` contains (or calls a function with) another request.
    pub nested: bool,
    pub span: Span,
}
