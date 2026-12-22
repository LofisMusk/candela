//! Pine drawing objects: `line`, `label`, `box`, `table`, `polyline`,
//! `linefill` and `chart.point`.
//!
//! **Values.** A drawing object is a handle, `Value::Obj(Handle { kind, id })`;
//! `na` is `Value::Na`. Ids are global and increase in creation order. The
//! objects themselves live in a [`Store`] owned by the runtime. A
//! `chart.point` is not stored: it is an immutable value,
//! `Value::Point(Arc<ChartPoint>)`.
//!
//! **Rollback.** The runtime keeps the store as of the last confirmed bar; an
//! unconfirmed update works on a clone (like the strategy broker), so objects
//! created or moved on a realtime tick are rolled back on the next tick.
//!
//! **Garbage collection.** When a script creates more lines, labels, boxes
//! or polylines than its `max_*_count` (from `indicator()` / `strategy()`,
//! default 50), the oldest objects of that kind are deleted. Deleting a line
//! also deletes the linefills that use it.
//!
//! **Output.** [`crate::Runtime::drawings`] returns a [`Drawings`] snapshot of
//! what exists now (not a per-bar series); [`crate::Runtime::drawings_revision`]
//! changes whenever that snapshot may have changed.

mod fns;
pub mod model;
mod store;

use std::fmt;

pub use model::*;

pub(crate) use fns::{
    DrawEnv, DrawFn, NAMESPACES, all_vars, constants, point_field, read_point_field, rows,
    with_point_field,
};
pub(crate) use store::Store;

/// Kind of a drawing object handle (and of `chart.point`): the Pine type
/// of [`crate::Ty::Obj`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ObjKind {
    /// `line`
    Line,
    /// `label`
    Label,
    /// `box`
    Box,
    /// `table`
    Table,
    /// `polyline`
    Polyline,
    /// `linefill`
    Linefill,
    /// `chart.point`
    ChartPoint,
}

impl ObjKind {
    /// The Pine type name, which is also the namespace of its functions.
    pub fn name(self) -> &'static str {
        match self {
            ObjKind::Line => "line",
            ObjKind::Label => "label",
            ObjKind::Box => "box",
            ObjKind::Table => "table",
            ObjKind::Polyline => "polyline",
            ObjKind::Linefill => "linefill",
            ObjKind::ChartPoint => "chart.point",
        }
    }

    /// Parses a type name used in declarations and registry signatures.
    pub fn from_name(s: &str) -> Option<Self> {
        Some(match s {
            "line" => ObjKind::Line,
            "label" => ObjKind::Label,
            "box" => ObjKind::Box,
            "table" => ObjKind::Table,
            "polyline" => ObjKind::Polyline,
            "linefill" => ObjKind::Linefill,
            "chart.point" => ObjKind::ChartPoint,
            _ => return None,
        })
    }
}

impl fmt::Display for ObjKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A reference to a drawing object in the [`Store`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Handle {
    pub kind: ObjKind,
    pub id: u32,
}

/// A `chart.point`: a position given by bar index and/or time, and a price.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ChartPoint {
    pub index: Option<i64>,
    pub time: Option<i64>,
    pub price: f64,
}
