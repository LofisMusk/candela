//! The `array.*`, `matrix.*` and `map.*` functions: their signatures and how
//! a call is typed. Signatures are written in Rust (not in the string
//! registry of `builtins.rs`) because they are generic over element, key and
//! value types (`array<T>`, `map<K, V>`).

use crate::types::{Ty, Value};

/// A collection operation, executed by [`super::exec`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Op {
    // ---- array ----
    ArrNew,
    ArrFrom,
    Push,
    Pop,
    Shift,
    Unshift,
    Insert,
    Remove,
    Set,
    Get,
    First,
    Last,
    Size,
    Clear,
    Concat,
    Copy,
    Slice,
    Reverse,
    Sort,
    SortIndices,
    Includes,
    IndexOf,
    LastIndexOf,
    BSearch,
    BSearchLeft,
    BSearchRight,
    Fill,
    Join,
    Min,
    Max,
    Sum,
    Avg,
    Median,
    Mode,
    Range,
    Stdev,
    Variance,
    Covariance,
    PctNearest,
    PctLinear,
    PercentRank,
    Standardize,
    Abs,
    Every,
    Some,
    /// `str.tostring(array)`.
    ArrToString,
    /// `str.split(string, separator)`.
    StrSplit,
    // ---- matrix ----
    MNew,
    MRow,
    MCol,
    MGet,
    MSet,
    MRows,
    MCols,
    MCount,
    MAddRow,
    MAddCol,
    MRemoveRow,
    MRemoveCol,
    MSwapRows,
    MSwapCols,
    MFill,
    MCopy,
    MSub,
    MReshape,
    MReverse,
    MTranspose,
    MConcat,
    MSort,
    MSum,
    MSumS,
    MDiff,
    MDiffS,
    MMult,
    MMultS,
    MMultV,
    MPow,
    MDet,
    MInv,
    MPinv,
    MRank,
    MTrace,
    MEigenvalues,
    MEigenvectors,
    MKron,
    MAvg,
    MMin,
    MMax,
    MMedian,
    MMode,
    MIs(MPred),
    // ---- map ----
    MapNew,
    MapPut,
    MapGet,
    MapContains,
    MapRemove,
    MapKeys,
    MapValues,
    MapSize,
    MapClear,
    MapCopy,
    MapPutAll,
    // ---- objects ----
    /// `obj.copy()` / `Type.copy(obj)`: shallow copy of a UDT instance.
    UdtCopy,
}

/// `matrix.is_*` predicates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MPred {
    Square,
    Identity,
    Diagonal,
    Antidiagonal,
    Symmetric,
    Antisymmetric,
    Triangular,
    Zero,
    Binary,
    Stochastic,
}

/// Parameter patterns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum P {
    /// The receiver `array<T>` (binds `T`).
    Arr,
    /// The receiver `matrix<T>`.
    Mat,
    /// The receiver `map<K, V>`.
    Map,
    T,
    K,
    V,
    Int,
    Float,
    Bool,
    Str,
    /// Another `array<T>` with the receiver's `T`.
    Arr2,
    /// Any `array<int>` or `array<float>`.
    ArrNum,
    /// Another `matrix<T>`.
    Mat2,
    /// Another `map<K, V>`.
    Map2,
}

/// Return patterns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum R {
    Void,
    T,
    V,
    Int,
    Float,
    Bool,
    Str,
    Arr,
    ArrInt,
    ArrFloat,
    ArrK,
    ArrV,
    Mat,
    MatFloat,
    Map,
}

/// Constraints on the element type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum C {
    Any,
    Num,
    NumStr,
    Bool,
}

/// Default values.
#[derive(Clone, Copy, Debug)]
enum D {
    Req,
    Na,
    Int(i64),
    Bool(bool),
    Str(&'static str),
}

struct Sig {
    name: &'static str,
    params: &'static [(&'static str, P, D)],
    ret: R,
    cons: C,
    op: Op,
}

const fn s(
    name: &'static str,
    params: &'static [(&'static str, P, D)],
    ret: R,
    cons: C,
    op: Op,
) -> Sig {
    Sig {
        name,
        params,
        ret,
        cons,
        op,
    }
}

use D::Req;

const ID: (&str, P, D) = ("id", P::Arr, Req);
const MID: (&str, P, D) = ("id", P::Mat, Req);
const MAPID: (&str, P, D) = ("id", P::Map, Req);
const ORDER: (&str, P, D) = ("order", P::Str, D::Str("ascending"));

#[rustfmt::skip]
static SIGS: &[Sig] = &[
    // ---- array ----
    s("array.push", &[ID, ("value", P::T, Req)], R::Void, C::Any, Op::Push),
    s("array.pop", &[ID], R::T, C::Any, Op::Pop),
    s("array.shift", &[ID], R::T, C::Any, Op::Shift),
    s("array.unshift", &[ID, ("value", P::T, Req)], R::Void, C::Any, Op::Unshift),
    s("array.insert", &[ID, ("index", P::Int, Req), ("value", P::T, Req)], R::Void, C::Any, Op::Insert),
    s("array.remove", &[ID, ("index", P::Int, Req)], R::T, C::Any, Op::Remove),
    s("array.set", &[ID, ("index", P::Int, Req), ("value", P::T, Req)], R::Void, C::Any, Op::Set),
    s("array.get", &[ID, ("index", P::Int, Req)], R::T, C::Any, Op::Get),
    s("array.first", &[ID], R::T, C::Any, Op::First),
    s("array.last", &[ID], R::T, C::Any, Op::Last),
    s("array.size", &[ID], R::Int, C::Any, Op::Size),
    s("array.clear", &[ID], R::Void, C::Any, Op::Clear),
    s("array.concat", &[ID, ("id2", P::Arr2, Req)], R::Arr, C::Any, Op::Concat),
    s("array.copy", &[ID], R::Arr, C::Any, Op::Copy),
    s("array.slice", &[ID, ("index_from", P::Int, Req), ("index_to", P::Int, Req)], R::Arr, C::Any, Op::Slice),
    s("array.reverse", &[ID], R::Void, C::Any, Op::Reverse),
    s("array.sort", &[ID, ORDER], R::Void, C::NumStr, Op::Sort),
    s("array.sort_indices", &[ID, ORDER], R::ArrInt, C::NumStr, Op::SortIndices),
    s("array.includes", &[ID, ("value", P::T, Req)], R::Bool, C::Any, Op::Includes),
    s("array.indexof", &[ID, ("value", P::T, Req)], R::Int, C::Any, Op::IndexOf),
    s("array.lastindexof", &[ID, ("value", P::T, Req)], R::Int, C::Any, Op::LastIndexOf),
    s("array.binary_search", &[ID, ("val", P::T, Req)], R::Int, C::Num, Op::BSearch),
    s("array.binary_search_leftmost", &[ID, ("val", P::T, Req)], R::Int, C::Num, Op::BSearchLeft),
    s("array.binary_search_rightmost", &[ID, ("val", P::T, Req)], R::Int, C::Num, Op::BSearchRight),
    s("array.fill", &[ID, ("value", P::T, Req), ("index_from", P::Int, D::Int(0)), ("index_to", P::Int, D::Na)], R::Void, C::Any, Op::Fill),
    s("array.join", &[ID, ("separator", P::Str, D::Str(""))], R::Str, C::NumStr, Op::Join),
    s("array.min", &[ID, ("nth", P::Int, D::Int(0))], R::T, C::Num, Op::Min),
    s("array.max", &[ID, ("nth", P::Int, D::Int(0))], R::T, C::Num, Op::Max),
    s("array.sum", &[ID], R::T, C::Num, Op::Sum),
    s("array.avg", &[ID], R::Float, C::Num, Op::Avg),
    s("array.median", &[ID], R::Float, C::Num, Op::Median),
    s("array.mode", &[ID], R::T, C::Num, Op::Mode),
    s("array.range", &[ID], R::T, C::Num, Op::Range),
    s("array.stdev", &[ID, ("biased", P::Bool, D::Bool(true))], R::Float, C::Num, Op::Stdev),
    s("array.variance", &[ID, ("biased", P::Bool, D::Bool(true))], R::Float, C::Num, Op::Variance),
    s("array.covariance", &[("id1", P::Arr, Req), ("id2", P::ArrNum, Req), ("biased", P::Bool, D::Bool(true))], R::Float, C::Num, Op::Covariance),
    s("array.percentile_nearest_rank", &[ID, ("percentage", P::Float, Req)], R::T, C::Num, Op::PctNearest),
    s("array.percentile_linear_interpolation", &[ID, ("percentage", P::Float, Req)], R::Float, C::Num, Op::PctLinear),
    s("array.percentrank", &[ID, ("index", P::Int, Req)], R::Float, C::Num, Op::PercentRank),
    s("array.standardize", &[ID], R::ArrFloat, C::Num, Op::Standardize),
    s("array.abs", &[ID], R::Arr, C::Num, Op::Abs),
    s("array.every", &[ID], R::Bool, C::Bool, Op::Every),
    s("array.some", &[ID], R::Bool, C::Bool, Op::Some),
    // ---- matrix ----
    s("matrix.row", &[MID, ("row", P::Int, Req)], R::Arr, C::Any, Op::MRow),
    s("matrix.col", &[MID, ("column", P::Int, Req)], R::Arr, C::Any, Op::MCol),
    s("matrix.get", &[MID, ("row", P::Int, Req), ("column", P::Int, Req)], R::T, C::Any, Op::MGet),
    s("matrix.set", &[MID, ("row", P::Int, Req), ("column", P::Int, Req), ("value", P::T, Req)], R::Void, C::Any, Op::MSet),
    s("matrix.rows", &[MID], R::Int, C::Any, Op::MRows),
    s("matrix.columns", &[MID], R::Int, C::Any, Op::MCols),
    s("matrix.elements_count", &[MID], R::Int, C::Any, Op::MCount),
    s("matrix.add_row", &[MID, ("row", P::Int, D::Na), ("array_id", P::Arr2, D::Na)], R::Void, C::Any, Op::MAddRow),
    s("matrix.add_col", &[MID, ("column", P::Int, D::Na), ("array_id", P::Arr2, D::Na)], R::Void, C::Any, Op::MAddCol),
    s("matrix.remove_row", &[MID, ("row", P::Int, D::Na)], R::Arr, C::Any, Op::MRemoveRow),
    s("matrix.remove_col", &[MID, ("column", P::Int, D::Na)], R::Arr, C::Any, Op::MRemoveCol),
    s("matrix.swap_rows", &[MID, ("row1", P::Int, Req), ("row2", P::Int, Req)], R::Void, C::Any, Op::MSwapRows),
    s("matrix.swap_columns", &[MID, ("column1", P::Int, Req), ("column2", P::Int, Req)], R::Void, C::Any, Op::MSwapCols),
    s("matrix.fill", &[MID, ("value", P::T, Req), ("from_row", P::Int, D::Int(0)), ("to_row", P::Int, D::Na), ("from_column", P::Int, D::Int(0)), ("to_column", P::Int, D::Na)], R::Void, C::Any, Op::MFill),
    s("matrix.copy", &[MID], R::Mat, C::Any, Op::MCopy),
    s("matrix.submatrix", &[MID, ("from_row", P::Int, D::Int(0)), ("to_row", P::Int, D::Na), ("from_column", P::Int, D::Int(0)), ("to_column", P::Int, D::Na)], R::Mat, C::Any, Op::MSub),
    s("matrix.reshape", &[MID, ("rows", P::Int, Req), ("columns", P::Int, Req)], R::Void, C::Any, Op::MReshape),
    s("matrix.reverse", &[MID], R::Void, C::Any, Op::MReverse),
    s("matrix.transpose", &[MID], R::Mat, C::Any, Op::MTranspose),
    s("matrix.concat", &[("id1", P::Mat, Req), ("id2", P::Mat2, Req)], R::Mat, C::Any, Op::MConcat),
    s("matrix.sort", &[MID, ("column", P::Int, D::Int(0)), ORDER], R::Void, C::NumStr, Op::MSort),
    s("matrix.sum", &[("id1", P::Mat, Req), ("id2", P::Mat2, Req)], R::Mat, C::Num, Op::MSum),
    s("matrix.sum", &[("id1", P::Mat, Req), ("id2", P::T, Req)], R::Mat, C::Num, Op::MSumS),
    s("matrix.diff", &[("id1", P::Mat, Req), ("id2", P::Mat2, Req)], R::Mat, C::Num, Op::MDiff),
    s("matrix.diff", &[("id1", P::Mat, Req), ("id2", P::T, Req)], R::Mat, C::Num, Op::MDiffS),
    s("matrix.mult", &[("id1", P::Mat, Req), ("id2", P::Mat2, Req)], R::Mat, C::Num, Op::MMult),
    s("matrix.mult", &[("id1", P::Mat, Req), ("id2", P::T, Req)], R::Mat, C::Num, Op::MMultS),
    s("matrix.mult", &[("id1", P::Mat, Req), ("id2", P::Arr2, Req)], R::Arr, C::Num, Op::MMultV),
    s("matrix.pow", &[MID, ("power", P::Int, Req)], R::Mat, C::Num, Op::MPow),
    s("matrix.det", &[MID], R::Float, C::Num, Op::MDet),
    s("matrix.inv", &[MID], R::MatFloat, C::Num, Op::MInv),
    s("matrix.pinv", &[MID], R::MatFloat, C::Num, Op::MPinv),
    s("matrix.rank", &[MID], R::Int, C::Num, Op::MRank),
    s("matrix.trace", &[MID], R::T, C::Num, Op::MTrace),
    s("matrix.eigenvalues", &[MID], R::ArrFloat, C::Num, Op::MEigenvalues),
    s("matrix.eigenvectors", &[MID], R::MatFloat, C::Num, Op::MEigenvectors),
    s("matrix.kron", &[("id1", P::Mat, Req), ("id2", P::Mat2, Req)], R::Mat, C::Num, Op::MKron),
    s("matrix.avg", &[MID], R::Float, C::Num, Op::MAvg),
    s("matrix.min", &[MID], R::T, C::Num, Op::MMin),
    s("matrix.max", &[MID], R::T, C::Num, Op::MMax),
    s("matrix.median", &[MID], R::Float, C::Num, Op::MMedian),
    s("matrix.mode", &[MID], R::T, C::Num, Op::MMode),
    s("matrix.is_square", &[MID], R::Bool, C::Any, Op::MIs(MPred::Square)),
    s("matrix.is_identity", &[MID], R::Bool, C::Num, Op::MIs(MPred::Identity)),
    s("matrix.is_diagonal", &[MID], R::Bool, C::Num, Op::MIs(MPred::Diagonal)),
    s("matrix.is_antidiagonal", &[MID], R::Bool, C::Num, Op::MIs(MPred::Antidiagonal)),
    s("matrix.is_symmetric", &[MID], R::Bool, C::Num, Op::MIs(MPred::Symmetric)),
    s("matrix.is_antisymmetric", &[MID], R::Bool, C::Num, Op::MIs(MPred::Antisymmetric)),
    s("matrix.is_triangular", &[MID], R::Bool, C::Num, Op::MIs(MPred::Triangular)),
    s("matrix.is_zero", &[MID], R::Bool, C::Num, Op::MIs(MPred::Zero)),
    s("matrix.is_binary", &[MID], R::Bool, C::Num, Op::MIs(MPred::Binary)),
    s("matrix.is_stochastic", &[MID], R::Bool, C::Num, Op::MIs(MPred::Stochastic)),
    // ---- map ----
    s("map.put", &[MAPID, ("key", P::K, Req), ("value", P::V, Req)], R::V, C::Any, Op::MapPut),
    s("map.get", &[MAPID, ("key", P::K, Req)], R::V, C::Any, Op::MapGet),
    s("map.contains", &[MAPID, ("key", P::K, Req)], R::Bool, C::Any, Op::MapContains),
    s("map.remove", &[MAPID, ("key", P::K, Req)], R::V, C::Any, Op::MapRemove),
    s("map.keys", &[MAPID], R::ArrK, C::Any, Op::MapKeys),
    s("map.values", &[MAPID], R::ArrV, C::Any, Op::MapValues),
    s("map.size", &[MAPID], R::Int, C::Any, Op::MapSize),
    s("map.clear", &[MAPID], R::Void, C::Any, Op::MapClear),
    s("map.copy", &[MAPID], R::Map, C::Any, Op::MapCopy),
    s("map.put_all", &[MAPID, ("id2", P::Map2, Req)], R::Void, C::Any, Op::MapPutAll),
];

/// Where a parameter's value comes from.
#[derive(Clone, Debug)]
pub(crate) enum Src {
    /// The caller's argument at this index, converted to the type.
    Arg(usize, Ty),
    /// A default value.
    Default(Value),
}

/// A typed collection call.
#[derive(Clone, Debug)]
pub(crate) struct Resolved {
    pub op: Op,
    /// One entry per parameter, in parameter order.
    pub args: Vec<Src>,
    pub ret: Ty,
    /// The element type is `int` (integer sums, ranges, …).
    pub int_elem: bool,
}

/// Whether `name` is a collection function or constructor.
pub(crate) fn is_collection_fn(name: &str) -> bool {
    name.starts_with("array.new_")
        || matches!(name, "array.new" | "array.from" | "matrix.new" | "map.new")
        || SIGS.iter().any(|s| s.name == name)
}

/// A type usable as an element, key or value (no tuples, `void`, plots).
pub(crate) fn storable(t: &Ty) -> bool {
    !matches!(t, Ty::Na | Ty::Void | Ty::Tuple(_) | Ty::Plot | Ty::Hline)
}

/// Value types allowed as map keys.
pub(crate) fn key_type(t: &Ty) -> bool {
    matches!(
        t,
        Ty::Int | Ty::Float | Ty::Bool | Ty::Str | Ty::Color | Ty::Enum(_)
    )
}

fn arg_err(fname: &str, pname: &str, got: &Ty, want: &str) -> String {
    format!("Cannot call '{fname}' with argument '{pname}' of type '{got}'; '{want}' is expected")
}

/// Types a call of a collection function. `args` are `(name, type)` of the
/// caller's arguments; the receiver of a method call is the first one.
pub(crate) fn resolve(
    name: &str,
    type_args: &[Ty],
    args: &[(Option<&str>, &Ty)],
) -> Result<Resolved, String> {
    for t in type_args {
        if !storable(t) {
            return Err(format!("'{t}' cannot be used as a type argument"));
        }
    }
    if let Some(word) = name.strip_prefix("array.new_") {
        let Some(t) = Ty::from_word(word) else {
            return Err(format!(
                "Could not find function or function reference '{name}'"
            ));
        };
        if !type_args.is_empty() {
            return Err(format!("'{name}' takes no type arguments"));
        }
        return constructor(name, Op::ArrNew, &[t], args);
    }
    match name {
        "array.new" => return constructor(name, Op::ArrNew, type_args, args),
        "matrix.new" => return constructor(name, Op::MNew, type_args, args),
        "map.new" => return constructor(name, Op::MapNew, type_args, args),
        "array.from" => return from(args, type_args),
        _ => {}
    }
    if !type_args.is_empty() {
        return Err(format!("'{name}' takes no type arguments"));
    }
    let mut first_err = None;
    let mut ok = Vec::new();
    for sig in SIGS.iter().filter(|s| s.name == name) {
        match bind(sig, args) {
            Ok(r) => ok.push(r),
            Err(e) => {
                first_err.get_or_insert(e);
            }
        }
    }
    // Overloads (`matrix.mult(m, x)`): the first that binds wins, in table order.
    match ok.into_iter().next() {
        Some(r) => Ok(r),
        None => Err(first_err
            .unwrap_or_else(|| format!("Could not find function or function reference '{name}'"))),
    }
}

/// Matches named/positional arguments to parameter names.
fn assign(
    fname: &str,
    pnames: &[&str],
    args: &[(Option<&str>, &Ty)],
) -> Result<Vec<Option<usize>>, String> {
    let mut slots = vec![None; pnames.len()];
    let mut pos = 0;
    for (ai, (n, _)) in args.iter().enumerate() {
        let pi = match n {
            None => {
                let p = pos;
                pos += 1;
                p
            }
            Some(n) => pnames
                .iter()
                .position(|p| p == n)
                .ok_or_else(|| format!("'{fname}' has no argument named '{n}'"))?,
        };
        if pi >= pnames.len() {
            return Err(format!(
                "Too many arguments for '{fname}': it takes at most {}",
                pnames.len()
            ));
        }
        if slots[pi].is_some() {
            return Err(format!("The argument '{}' is given twice", pnames[pi]));
        }
        slots[pi] = Some(ai);
    }
    Ok(slots)
}

fn default_value(d: D) -> Value {
    match d {
        D::Req | D::Na => Value::Na,
        D::Int(i) => Value::Int(i),
        D::Bool(b) => Value::Bool(b),
        D::Str(s) => Value::str(s),
    }
}

fn int_like(t: &Ty) -> bool {
    matches!(t, Ty::Int | Ty::Na)
}

fn bind(sig: &Sig, args: &[(Option<&str>, &Ty)]) -> Result<Resolved, String> {
    let fname = sig.name;
    let pnames: Vec<&str> = sig.params.iter().map(|p| p.0).collect();
    let slots = assign(fname, &pnames, args)?;
    // Bind T / K / V from the receiver.
    let (mut t, mut k, mut v) = (None, None, None);
    let recv = slots[0].map(|ai| args[ai].1);
    match (sig.params[0].1, recv) {
        (_, None) => {
            return Err(format!(
                "Missing required argument '{}' in call to '{fname}'",
                pnames[0]
            ));
        }
        (P::Arr, Some(Ty::Array(e))) | (P::Mat, Some(Ty::Matrix(e))) => t = Some((**e).clone()),
        (P::Map, Some(Ty::Map(a, b))) => {
            k = Some((**a).clone());
            v = Some((**b).clone());
        }
        (p, Some(got)) => {
            let want = match p {
                P::Arr => "array",
                P::Mat => "matrix",
                _ => "map",
            };
            if *got == Ty::Na {
                return Err(format!(
                    "Cannot call '{fname}' with an 'na' {want}; declare its type, e.g. '{want}<float> x = na'"
                ));
            }
            return Err(arg_err(fname, pnames[0], got, want));
        }
    }
    if let Some(t) = &t {
        let ok = match sig.cons {
            C::Any => true,
            C::Num => matches!(t, Ty::Int | Ty::Float),
            C::NumStr => matches!(t, Ty::Int | Ty::Float | Ty::Str),
            C::Bool => *t == Ty::Bool,
        };
        if !ok {
            let what = match sig.cons {
                C::Num => "int or float",
                C::NumStr => "int, float or string",
                _ => "bool",
            };
            return Err(format!(
                "'{fname}' needs elements of type {what}, but the {} holds '{t}'",
                if sig.params[0].1 == P::Mat {
                    "matrix"
                } else {
                    "array"
                }
            ));
        }
    }
    let tt = t.clone().unwrap_or(Ty::Float);
    let mut out = Vec::new();
    for (pi, (pname, pat, def)) in sig.params.iter().enumerate() {
        let Some(ai) = slots[pi] else {
            if matches!(def, D::Req) {
                return Err(format!(
                    "Missing required argument '{pname}' in call to '{fname}'"
                ));
            }
            out.push(Src::Default(default_value(*def)));
            continue;
        };
        let got = args[ai].1;
        let want: Ty = match pat {
            P::Arr | P::Mat | P::Map => got.clone(),
            P::T => tt.clone(),
            P::K => k.clone().unwrap_or(Ty::Na),
            P::V => v.clone().unwrap_or(Ty::Na),
            P::Int => Ty::Int,
            P::Float => Ty::Float,
            P::Bool => Ty::Bool,
            P::Str => Ty::Str,
            P::Arr2 => Ty::Array(Box::new(tt.clone())),
            P::Mat2 => Ty::Matrix(Box::new(tt.clone())),
            P::Map2 => Ty::Map(
                Box::new(k.clone().unwrap_or(Ty::Na)),
                Box::new(v.clone().unwrap_or(Ty::Na)),
            ),
            P::ArrNum => match got {
                Ty::Array(e) if matches!(**e, Ty::Int | Ty::Float) => got.clone(),
                Ty::Na => got.clone(),
                _ => return Err(arg_err(fname, pname, got, "array<float>")),
            },
        };
        if !want.accepts(got) {
            return Err(arg_err(fname, pname, got, &want.to_string()));
        }
        out.push(Src::Arg(ai, want));
    }
    let arr = |t: Ty| Ty::Array(Box::new(t));
    let ret = match sig.ret {
        R::Void => Ty::Void,
        R::T => tt.clone(),
        R::V => v.clone().unwrap_or(Ty::Float),
        R::Int => Ty::Int,
        R::Float => Ty::Float,
        R::Bool => Ty::Bool,
        R::Str => Ty::Str,
        R::Arr => arr(tt.clone()),
        R::ArrInt => arr(Ty::Int),
        R::ArrFloat => arr(Ty::Float),
        R::ArrK => arr(k.clone().unwrap_or(Ty::Float)),
        R::ArrV => arr(v.clone().unwrap_or(Ty::Float)),
        R::Mat => Ty::Matrix(Box::new(tt.clone())),
        R::MatFloat => Ty::Matrix(Box::new(Ty::Float)),
        R::Map => Ty::Map(
            Box::new(k.unwrap_or(Ty::Float)),
            Box::new(v.unwrap_or(Ty::Float)),
        ),
    };
    Ok(Resolved {
        op: sig.op,
        args: out,
        ret,
        int_elem: tt == Ty::Int,
    })
}

fn constructor(
    fname: &str,
    op: Op,
    type_args: &[Ty],
    args: &[(Option<&str>, &Ty)],
) -> Result<Resolved, String> {
    let need = if op == Op::MapNew { 2 } else { 1 };
    if type_args.len() != need {
        let example = match op {
            Op::MapNew => "map.new<string, float>()",
            Op::MNew => "matrix.new<float>(2, 2, 0)",
            _ => "array.new<float>(0)",
        };
        return Err(format!(
            "'{fname}' needs {need} type argument{}, e.g. '{example}'",
            if need == 1 { "" } else { "s" }
        ));
    }
    let t = type_args[0].clone();
    let (params, ret): (&[(&str, Ty, D)], Ty) = match op {
        Op::ArrNew => (
            &[
                ("size", Ty::Int, D::Int(0)),
                ("initial_value", t.clone(), D::Na),
            ],
            Ty::Array(Box::new(t.clone())),
        ),
        Op::MNew => (
            &[
                ("rows", Ty::Int, D::Int(0)),
                ("columns", Ty::Int, D::Int(0)),
                ("initial_value", t.clone(), D::Na),
            ],
            Ty::Matrix(Box::new(t.clone())),
        ),
        _ => {
            if !key_type(&t) {
                return Err(format!(
                    "'{t}' cannot be a map key; keys must be int, float, bool, string, color or an enum"
                ));
            }
            (
                &[],
                Ty::Map(Box::new(t.clone()), Box::new(type_args[1].clone())),
            )
        }
    };
    let pnames: Vec<&str> = params.iter().map(|p| p.0).collect();
    let slots = assign(fname, &pnames, args)?;
    let mut out = Vec::new();
    for ((pname, want, def), slot) in params.iter().zip(slots) {
        match slot {
            Some(ai) => {
                let got = args[ai].1;
                if !want.accepts(got) {
                    return Err(arg_err(fname, pname, got, &want.to_string()));
                }
                out.push(Src::Arg(ai, want.clone()));
            }
            None => out.push(Src::Default(default_value(*def))),
        }
    }
    Ok(Resolved {
        op,
        args: out,
        ret,
        int_elem: t == Ty::Int,
    })
}

fn from(args: &[(Option<&str>, &Ty)], type_args: &[Ty]) -> Result<Resolved, String> {
    if args.iter().any(|(n, _)| n.is_some()) {
        return Err("'array.from' takes positional arguments only".to_owned());
    }
    let mut t = type_args.first().cloned().unwrap_or(Ty::Na);
    for (_, a) in args {
        if !storable(a) && **a != Ty::Na {
            return Err(format!("Cannot put a value of type '{a}' in an array"));
        }
        if type_args.is_empty() {
            t = Ty::unify(&t, a).ok_or_else(|| {
                format!("'array.from' arguments must have one type; got '{t}' and '{a}'")
            })?;
        } else if !t.accepts(a) {
            return Err(arg_err("array.from", "arg", a, &t.to_string()));
        }
    }
    if t == Ty::Na {
        t = Ty::Float;
    }
    Ok(Resolved {
        op: Op::ArrFrom,
        args: (0..args.len()).map(|i| Src::Arg(i, t.clone())).collect(),
        int_elem: int_like(&t),
        ret: Ty::Array(Box::new(t)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arr(t: Ty) -> Ty {
        Ty::Array(Box::new(t))
    }

    #[test]
    fn binds_receiver_element_types_and_promotes_ints() {
        let a = arr(Ty::Float);
        let r = resolve("array.push", &[], &[(None, &a), (None, &Ty::Int)]).unwrap();
        assert_eq!(r.op, Op::Push);
        assert!(matches!(&r.args[1], Src::Arg(1, Ty::Float)));
        let e = resolve("array.push", &[], &[(None, &a), (None, &Ty::Str)]).unwrap_err();
        assert!(e.contains("'float' is expected"), "{e}");
        let r = resolve("array.get", &[], &[(None, &arr(Ty::Int)), (None, &Ty::Int)]).unwrap();
        assert_eq!(r.ret, Ty::Int);
        assert!(r.int_elem);
    }

    #[test]
    fn constraints_and_constructors() {
        let e = resolve("array.sum", &[], &[(None, &arr(Ty::Str))]).unwrap_err();
        assert!(e.contains("int or float"), "{e}");
        let e = resolve("array.new", &[], &[]).unwrap_err();
        assert!(e.contains("type argument"), "{e}");
        let r = resolve("array.new_string", &[], &[(None, &Ty::Int)]).unwrap();
        assert_eq!(r.ret, arr(Ty::Str));
        let r = resolve("array.from", &[], &[(None, &Ty::Int), (None, &Ty::Float)]).unwrap();
        assert_eq!(r.ret, arr(Ty::Float));
        let e = resolve("map.new", &[arr(Ty::Int), Ty::Float], &[]).unwrap_err();
        assert!(e.contains("cannot be a map key"), "{e}");
        let m = Ty::Matrix(Box::new(Ty::Float));
        let r = resolve("matrix.mult", &[], &[(None, &m), (None, &arr(Ty::Float))]).unwrap();
        assert_eq!(r.op, Op::MMultV);
        let r = resolve("matrix.mult", &[], &[(None, &m), (None, &Ty::Int)]).unwrap();
        assert_eq!(r.op, Op::MMultS);
        let r = resolve(
            "array.sort",
            &[],
            &[(None, &arr(Ty::Float)), (Some("order"), &Ty::Str)],
        )
        .unwrap();
        assert_eq!(r.op, Op::Sort);
    }
}
