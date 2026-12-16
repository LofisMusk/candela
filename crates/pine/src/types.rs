//! Types, qualifiers and runtime values.

use std::fmt;
use std::sync::Arc;

use crate::ast::Qualifier;
use crate::drawing::{ChartPoint, Handle, ObjKind};

/// A Pine type as seen by the type checker.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Ty {
    /// The type of the `na` literal: compatible with every other type.
    Na,
    /// `int`
    Int,
    /// `float`
    Float,
    /// `bool`
    Bool,
    /// `string`
    Str,
    /// `color`
    Color,
    /// Result of `plot()`.
    Plot,
    /// Result of `hline()`.
    Hline,
    /// No value (e.g. `bgcolor()`).
    Void,
    /// A tuple `[a, b, ...]` returned by functions.
    Tuple(Vec<Ty>),
    /// `array<T>` (reference type).
    Array(Box<Ty>),
    /// `matrix<T>` (reference type).
    Matrix(Box<Ty>),
    /// `map<K, V>` (reference type).
    Map(Box<Ty>, Box<Ty>),
    /// A user-defined type (or a built-in object type such as `chart.point`),
    /// by name (reference type).
    Udt(Arc<str>),
    /// A user-defined enum, by name.
    Enum(Arc<str>),
    /// A drawing object handle (`line`, `label`, `box`, `table`, `polyline`,
    /// `linefill`) or a `chart.point`.
    Obj(ObjKind),
}

impl Ty {
    /// `int` or `float`.
    pub fn is_numeric(&self) -> bool {
        matches!(self, Ty::Int | Ty::Float)
    }

    /// Reference types: the value is an id of an object in the runtime heap,
    /// assignment shares the object.
    pub fn is_ref(&self) -> bool {
        matches!(
            self,
            Ty::Array(_) | Ty::Matrix(_) | Ty::Map(..) | Ty::Udt(_)
        )
    }

    /// The built-in namespace whose functions can be called with method
    /// syntax on a value of this type (`arr.push(x)` is `array.push(arr, x)`).
    pub fn method_namespace(&self) -> Option<&'static str> {
        Some(match self {
            Ty::Array(_) => "array",
            Ty::Matrix(_) => "matrix",
            Ty::Map(..) => "map",
            Ty::Str => "str",
            Ty::Obj(k) => k.name(),
            _ => return None,
        })
    }

    /// Parses a Pine type keyword supported in phase 1.
    pub fn from_word(word: &str) -> Option<Ty> {
        Some(match word {
            "int" => Ty::Int,
            "float" => Ty::Float,
            "bool" => Ty::Bool,
            "string" => Ty::Str,
            "color" => Ty::Color,
            w => Ty::Obj(ObjKind::from_name(w)?),
        })
    }

    /// Whether a value of type `from` may be stored where `self` is expected
    /// (`int` promotes to `float`, `na` fits everything).
    pub fn accepts(&self, from: &Ty) -> bool {
        self == from || *from == Ty::Na || (*self == Ty::Float && *from == Ty::Int)
    }

    /// The common type of two branches, if any.
    pub fn unify(a: &Ty, b: &Ty) -> Option<Ty> {
        match (a, b) {
            _ if a == b => Some(a.clone()),
            (Ty::Na, t) | (t, Ty::Na) => Some(t.clone()),
            (Ty::Int, Ty::Float) | (Ty::Float, Ty::Int) => Some(Ty::Float),
            (Ty::Tuple(x), Ty::Tuple(y)) if x.len() == y.len() => x
                .iter()
                .zip(y)
                .map(|(a, b)| Ty::unify(a, b))
                .collect::<Option<Vec<_>>>()
                .map(Ty::Tuple),
            _ => None,
        }
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ty::Na => f.write_str("na"),
            Ty::Int => f.write_str("int"),
            Ty::Float => f.write_str("float"),
            Ty::Bool => f.write_str("bool"),
            Ty::Str => f.write_str("string"),
            Ty::Color => f.write_str("color"),
            Ty::Plot => f.write_str("plot"),
            Ty::Hline => f.write_str("hline"),
            Ty::Void => f.write_str("void"),
            Ty::Array(t) => write!(f, "array<{t}>"),
            Ty::Matrix(t) => write!(f, "matrix<{t}>"),
            Ty::Map(k, v) => write!(f, "map<{k}, {v}>"),
            Ty::Udt(n) | Ty::Enum(n) => f.write_str(n),
            Ty::Obj(k) => write!(f, "{k}"),
            Ty::Tuple(items) => {
                f.write_str("[")?;
                for (i, t) in items.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{t}")?;
                }
                f.write_str("]")
            }
        }
    }
}

/// Type qualifier, ordered `const < input < simple < series`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Qual {
    /// Known at compile time.
    Const,
    /// Known when the script starts (user inputs).
    Input,
    /// Known on the first bar and fixed afterwards (symbol, timeframe).
    Simple,
    /// May change on every bar.
    Series,
}

impl From<Qualifier> for Qual {
    fn from(q: Qualifier) -> Self {
        match q {
            Qualifier::Const => Qual::Const,
            Qualifier::Input => Qual::Input,
            Qualifier::Simple => Qual::Simple,
            Qualifier::Series => Qual::Series,
        }
    }
}

impl fmt::Display for Qual {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Qual::Const => "const",
            Qual::Input => "input",
            Qual::Simple => "simple",
            Qual::Series => "series",
        })
    }
}

/// A qualified type such as `series float`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct QType {
    /// Qualifier.
    pub qual: Qual,
    /// Type.
    pub ty: Ty,
}

impl QType {
    /// Creates a qualified type.
    pub fn new(qual: Qual, ty: Ty) -> Self {
        Self { qual, ty }
    }
}

impl fmt::Display for QType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.ty {
            Ty::Tuple(_) | Ty::Void | Ty::Na => write!(f, "{}", self.ty),
            _ if self.ty.is_ref() => write!(f, "{}", self.ty),
            _ => write!(f, "{} {}", self.qual, self.ty),
        }
    }
}

/// A plain value used in the public API (inputs, metadata).
#[derive(Clone, Debug, PartialEq)]
pub enum Lit {
    /// `na`
    Na,
    /// `bool`
    Bool(bool),
    /// `int`
    Int(i64),
    /// `float`
    Float(f64),
    /// `string`
    Str(String),
    /// `color` as `0xRRGGBBAA`.
    Color(u32),
}

/// A runtime value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Na,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(Arc<str>),
    Color(u32),
    /// Plot or hline id.
    Id(u32),
    Tuple(Arc<[Value]>),
    Void,
    /// A reference-type object (array, matrix, map, UDT instance): its id
    /// in the runtime heap (`crate::collections::Heap`). `na` objects are `Na`.
    Ref(u32),
    /// An enum member: ordinal in its enum and title.
    Enum(u32, Arc<str>),
    /// A drawing object handle.
    Obj(Handle),
    /// A `chart.point` (immutable).
    Point(Arc<ChartPoint>),
}

impl Value {
    pub fn str(s: &str) -> Value {
        Value::Str(Arc::from(s))
    }

    pub fn is_na(&self) -> bool {
        match self {
            Value::Na => true,
            Value::Float(f) => f.is_nan(),
            _ => false,
        }
    }

    /// Numeric view; `na` and non-numbers are `NaN`.
    pub fn f64(&self) -> f64 {
        match self {
            Value::Int(i) => *i as f64,
            Value::Float(f) => *f,
            _ => f64::NAN,
        }
    }

    /// Boolean view; in Pine v6 `na` is `false`.
    pub fn truthy(&self) -> bool {
        matches!(self, Value::Bool(true))
    }

    pub fn float(x: f64) -> Value {
        if x.is_nan() {
            Value::Na
        } else {
            Value::Float(x)
        }
    }

    pub fn to_lit(&self) -> Lit {
        match self {
            Value::Na | Value::Void | Value::Tuple(_) | Value::Point(_) => Lit::Na,
            Value::Obj(h) => Lit::Int(i64::from(h.id)),
            Value::Bool(b) => Lit::Bool(*b),
            Value::Int(i) => Lit::Int(*i),
            Value::Float(f) if f.is_nan() => Lit::Na,
            Value::Float(f) => Lit::Float(*f),
            Value::Str(s) => Lit::Str(s.to_string()),
            Value::Color(c) => Lit::Color(*c),
            Value::Id(i) => Lit::Int(i64::from(*i)),
            Value::Ref(_) => Lit::Na,
            Value::Enum(_, t) => Lit::Str(t.to_string()),
        }
    }
}
