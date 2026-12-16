//! Abstract syntax tree for Pine Script v6.
//!
//! The tree is purely syntactic: names are not resolved and nothing is type
//! checked. Every node carries the [`Span`] of the source it was parsed from.

use std::fmt;

use crate::Span;

/// A parsed script: its `//@` annotations and its top-level statements.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Script {
    /// All `//@name value` annotations, in source order.
    pub annotations: Vec<Annotation>,
    /// Top-level statements.
    pub stmts: Vec<Stmt>,
}

impl Script {
    /// The number from the first `//@version=N` annotation, if present and numeric.
    pub fn version(&self) -> Option<u32> {
        self.annotations
            .iter()
            .find(|a| a.name == "version")
            .and_then(|a| a.value.parse().ok())
    }

    /// The kind of script, from its first top-level `indicator()`, `strategy()`
    /// or `library()` call.
    pub fn kind(&self) -> Option<ScriptKind> {
        self.stmts.iter().find_map(|s| {
            let StmtKind::Expr(Expr {
                kind: ExprKind::Call { callee, .. },
                ..
            }) = &s.kind
            else {
                return None;
            };
            match &callee.kind {
                ExprKind::Ident(name) => match name.as_str() {
                    "indicator" | "study" => Some(ScriptKind::Indicator),
                    "strategy" => Some(ScriptKind::Strategy),
                    "library" => Some(ScriptKind::Library),
                    _ => None,
                },
                _ => None,
            }
        })
    }
}

/// What a script declares itself to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScriptKind {
    /// `indicator(...)`
    Indicator,
    /// `strategy(...)`
    Strategy,
    /// `library(...)`
    Library,
}

impl ScriptKind {
    /// The declaration function's name: `"indicator"`, `"strategy"` or `"library"`.
    pub fn as_str(self) -> &'static str {
        match self {
            ScriptKind::Indicator => "indicator",
            ScriptKind::Strategy => "strategy",
            ScriptKind::Library => "library",
        }
    }
}

/// A compiler annotation comment such as `//@version=6` or `//@param len Length`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Annotation {
    /// Name after `//@`, e.g. `version`.
    pub name: String,
    /// Text after the name (and after `=` if present), trimmed.
    pub value: String,
    /// Span of the whole comment.
    pub span: Span,
}

/// An identifier with its span.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ident {
    /// The identifier text.
    pub name: String,
    /// Where it appears.
    pub span: Span,
}

/// A type qualifier: `const`, `input`, `simple` or `series`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Qualifier {
    /// `const`
    Const,
    /// `input`
    Input,
    /// `simple`
    Simple,
    /// `series`
    Series,
}

impl Qualifier {
    /// Parses a qualifier keyword.
    pub fn from_word(word: &str) -> Option<Self> {
        match word {
            "const" => Some(Self::Const),
            "input" => Some(Self::Input),
            "simple" => Some(Self::Simple),
            "series" => Some(Self::Series),
            _ => None,
        }
    }
}

impl fmt::Display for Qualifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Const => "const",
            Self::Input => "input",
            Self::Simple => "simple",
            Self::Series => "series",
        })
    }
}

/// Persistence mode of a variable declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclMode {
    /// `var`: initialised once, on the first bar.
    Var,
    /// `varip`: like `var`, and keeps intrabar updates.
    Varip,
}

impl fmt::Display for DeclMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Var => "var",
            Self::Varip => "varip",
        })
    }
}

/// A written type: `float`, `chart.point`, `array<float>`, `map<string, int>`, `float[]`, `lib.MyType`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeRef {
    /// Dotted name, e.g. `["chart", "point"]`.
    pub path: Vec<Ident>,
    /// Type arguments in `<...>`.
    pub args: Vec<TypeRef>,
    /// `true` for the legacy array form `T[]`.
    pub array: bool,
    /// Span of the whole type.
    pub span: Span,
}

impl fmt::Display for TypeRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, part) in self.path.iter().enumerate() {
            if i > 0 {
                f.write_str(".")?;
            }
            f.write_str(&part.name)?;
        }
        if !self.args.is_empty() {
            f.write_str("<")?;
            for (i, arg) in self.args.iter().enumerate() {
                if i > 0 {
                    f.write_str(", ")?;
                }
                write!(f, "{arg}")?;
            }
            f.write_str(">")?;
        }
        if self.array {
            f.write_str("[]")?;
        }
        Ok(())
    }
}

/// A statement with its span.
#[derive(Clone, Debug, PartialEq)]
pub struct Stmt {
    /// What the statement is.
    pub kind: StmtKind,
    /// Where it appears.
    pub span: Span,
}

/// Statement kinds.
#[derive(Clone, Debug, PartialEq)]
pub enum StmtKind {
    /// `[export] [var|varip] [qualifier] [type] name = init`
    VarDecl(Box<VarDecl>),
    /// `[a, b] = init`
    TupleDecl(Box<TupleDecl>),
    /// `target := value`, `target += value`, …
    Assign(Box<Assign>),
    /// Function or method definition.
    FnDef(Box<FnDef>),
    /// `type Name` with fields.
    TypeDef(Box<TypeDef>),
    /// `enum Name` with variants.
    EnumDef(Box<EnumDef>),
    /// `import owner/library/version [as alias]`
    Import(Box<Import>),
    /// `break`
    Break,
    /// `continue`
    Continue,
    /// An expression used as a statement (calls, `if`, `for`, …).
    Expr(Expr),
}

/// A variable declaration.
#[derive(Clone, Debug, PartialEq)]
pub struct VarDecl {
    /// Exported from a library (`export const int X = 1`).
    pub export: bool,
    /// `var` / `varip`, if present.
    pub mode: Option<DeclMode>,
    /// Explicit qualifier, if present.
    pub qualifier: Option<Qualifier>,
    /// Explicit type, if present.
    pub ty: Option<TypeRef>,
    /// Variable name.
    pub name: Ident,
    /// Initial value.
    pub init: Expr,
}

/// Tuple destructuring: `[a, b] = f()`.
#[derive(Clone, Debug, PartialEq)]
pub struct TupleDecl {
    /// Declared names, in order.
    pub names: Vec<Ident>,
    /// The tuple-valued expression.
    pub init: Expr,
}

/// Reassignment operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignOp {
    /// `:=`
    Reassign,
    /// `+=`
    Add,
    /// `-=`
    Sub,
    /// `*=`
    Mul,
    /// `/=`
    Div,
    /// `%=`
    Rem,
}

impl fmt::Display for AssignOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Reassign => ":=",
            Self::Add => "+=",
            Self::Sub => "-=",
            Self::Mul => "*=",
            Self::Div => "/=",
            Self::Rem => "%=",
        })
    }
}

/// A reassignment of a variable or field.
#[derive(Clone, Debug, PartialEq)]
pub struct Assign {
    /// An identifier or field access.
    pub target: Expr,
    /// The operator.
    pub op: AssignOp,
    /// The new value.
    pub value: Expr,
}

/// A function or method definition.
#[derive(Clone, Debug, PartialEq)]
pub struct FnDef {
    /// `export` prefix (libraries).
    pub export: bool,
    /// `method` prefix.
    pub method: bool,
    /// Function name.
    pub name: Ident,
    /// Parameters.
    pub params: Vec<Param>,
    /// Body: one line after `=>` or an indented block.
    pub body: Block,
}

/// A function parameter: `[qualifier] [type] name [= default]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    /// Explicit qualifier.
    pub qualifier: Option<Qualifier>,
    /// Explicit type.
    pub ty: Option<TypeRef>,
    /// Parameter name.
    pub name: Ident,
    /// Default value.
    pub default: Option<Expr>,
    /// Span of the whole parameter.
    pub span: Span,
}

/// A user-defined type.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeDef {
    /// `export` prefix.
    pub export: bool,
    /// Type name.
    pub name: Ident,
    /// Fields in declaration order.
    pub fields: Vec<FieldDef>,
}

/// A field of a user-defined type: `[varip] type name [= default]`.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldDef {
    /// `varip` prefix.
    pub varip: bool,
    /// Field type.
    pub ty: TypeRef,
    /// Field name.
    pub name: Ident,
    /// Default value.
    pub default: Option<Expr>,
    /// Span of the whole field line.
    pub span: Span,
}

/// An enum definition.
#[derive(Clone, Debug, PartialEq)]
pub struct EnumDef {
    /// `export` prefix.
    pub export: bool,
    /// Enum name.
    pub name: Ident,
    /// Variants in declaration order.
    pub variants: Vec<EnumVariant>,
}

/// An enum variant: `name [= "title"]`.
#[derive(Clone, Debug, PartialEq)]
pub struct EnumVariant {
    /// Variant name.
    pub name: Ident,
    /// Optional title expression.
    pub title: Option<Expr>,
    /// Span of the variant line.
    pub span: Span,
}

/// `import owner/library/version [as alias]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Import {
    /// Publishing user.
    pub owner: String,
    /// Library name.
    pub library: String,
    /// Library version.
    pub version: u32,
    /// Alias after `as`.
    pub alias: Option<Ident>,
}

/// A sequence of statements (an indented block or a one-line body).
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    /// Statements in order.
    pub stmts: Vec<Stmt>,
    /// From the first to the last statement (empty if there are none).
    pub span: Span,
}

/// An expression with its span.
#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    /// What the expression is.
    pub kind: ExprKind,
    /// Where it appears.
    pub span: Span,
}

impl Expr {
    /// Creates an expression.
    pub fn new(kind: ExprKind, span: Span) -> Self {
        Self { kind, span }
    }
}

/// Expression kinds.
#[derive(Clone, Debug, PartialEq)]
pub enum ExprKind {
    /// `na`
    Na,
    /// `true` / `false`
    Bool(bool),
    /// Integer literal.
    Int(i64),
    /// Float literal.
    Float(f64),
    /// String literal, escapes resolved.
    Str(String),
    /// Colour literal as `0xRRGGBBAA` (alpha `FF` when omitted).
    Color(u32),
    /// A name.
    Ident(String),
    /// `base.field` (also namespaces like `ta.sma`).
    Field {
        /// Left side.
        base: Box<Expr>,
        /// Field or member name.
        field: Ident,
    },
    /// `callee<type_args>(args)`
    Call {
        /// Called function: an identifier or field access.
        callee: Box<Expr>,
        /// Explicit type arguments, e.g. `array.new<float>()`.
        type_args: Vec<TypeRef>,
        /// Arguments.
        args: Vec<Arg>,
    },
    /// History reference `base[offset]`.
    Index {
        /// The series.
        base: Box<Expr>,
        /// Bars back.
        offset: Box<Expr>,
    },
    /// Unary operation.
    Unary {
        /// Operator.
        op: UnaryOp,
        /// Operand.
        operand: Box<Expr>,
    },
    /// Binary operation.
    Binary {
        /// Operator.
        op: BinaryOp,
        /// Left operand.
        lhs: Box<Expr>,
        /// Right operand.
        rhs: Box<Expr>,
    },
    /// `cond ? then : otherwise`
    Ternary {
        /// Condition.
        cond: Box<Expr>,
        /// Value when true.
        then: Box<Expr>,
        /// Value when false.
        otherwise: Box<Expr>,
    },
    /// `[a, b, c]` (function results).
    Tuple(Vec<Expr>),
    /// `if` / `else if` / `else`.
    If {
        /// `if` and `else if` branches, in order.
        branches: Vec<IfBranch>,
        /// Final `else` block.
        else_body: Option<Block>,
    },
    /// `switch [subject]` with cases.
    Switch {
        /// Value compared against case patterns; `None` for condition switches.
        subject: Option<Box<Expr>>,
        /// Cases, including the default (`=> ...`).
        arms: Vec<SwitchArm>,
    },
    /// `for var = from to to [by step]`
    For {
        /// Counter variable.
        var: Ident,
        /// Start value.
        from: Box<Expr>,
        /// End value (inclusive).
        to: Box<Expr>,
        /// Step.
        step: Option<Box<Expr>>,
        /// Loop body.
        body: Block,
    },
    /// `for x in xs` / `for [i, x] in xs`
    ForIn {
        /// Loop variable(s).
        pattern: ForInPattern,
        /// Collection.
        iterable: Box<Expr>,
        /// Loop body.
        body: Block,
    },
    /// `while cond`
    While {
        /// Condition.
        cond: Box<Expr>,
        /// Loop body.
        body: Block,
    },
}

/// One `if` or `else if` branch.
#[derive(Clone, Debug, PartialEq)]
pub struct IfBranch {
    /// Condition.
    pub cond: Expr,
    /// Body.
    pub body: Block,
}

/// One `switch` case.
#[derive(Clone, Debug, PartialEq)]
pub struct SwitchArm {
    /// Pattern or condition; `None` for the default case.
    pub pattern: Option<Expr>,
    /// Body.
    pub body: Block,
    /// Span of the whole case.
    pub span: Span,
}

/// Loop variables of `for ... in`.
#[derive(Clone, Debug, PartialEq)]
pub enum ForInPattern {
    /// `for x in xs`
    Single(Ident),
    /// `for [i, x] in xs` (index/key and value).
    Pair(Ident, Ident),
}

/// A call argument, optionally named (`len = 14`).
#[derive(Clone, Debug, PartialEq)]
pub struct Arg {
    /// Name for named arguments.
    pub name: Option<Ident>,
    /// Value.
    pub value: Expr,
    /// Span of the whole argument.
    pub span: Span,
}

/// Unary operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    /// `-x`
    Neg,
    /// `+x`
    Plus,
    /// `not x`
    Not,
}

impl fmt::Display for UnaryOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Neg => "-",
            Self::Plus => "+",
            Self::Not => "not",
        })
    }
}

/// Binary operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `%`
    Rem,
    /// `==`
    Eq,
    /// `!=`
    Ne,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,
    /// `and`
    And,
    /// `or`
    Or,
}

impl fmt::Display for BinaryOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Add => "+",
            Self::Sub => "-",
            Self::Mul => "*",
            Self::Div => "/",
            Self::Rem => "%",
            Self::Eq => "==",
            Self::Ne => "!=",
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Ge => ">=",
            Self::And => "and",
            Self::Or => "or",
        })
    }
}
