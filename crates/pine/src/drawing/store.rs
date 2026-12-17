//! The set of live drawing objects of one script run.

use std::collections::BTreeMap;

use super::model::{
    BoxObj, CellMerge, Drawings, LabelObj, LineObj, LinefillObj, PolylineObj, Position, TableCell,
    TableObj,
};
use super::{Handle, ObjKind};
use crate::output::Prop;
use crate::types::{Lit, Value};

/// Default of `max_lines_count`, `max_labels_count`, `max_boxes_count` and
/// `max_polylines_count`.
pub(crate) const DEFAULT_MAX: usize = 50;
/// Upper bound of `max_lines_count`, `max_labels_count` and `max_boxes_count`.
pub(crate) const MAX_COUNT: usize = 500;
/// Upper bound of `max_polylines_count`.
pub(crate) const MAX_POLYLINES: usize = 100;

#[derive(Clone, Debug)]
pub(crate) struct Table {
    pub obj: TableObj,
    pub cells: BTreeMap<(u32, u32), TableCell>,
}

/// Live objects by id (id order = creation order) and the GC limits.
#[derive(Clone, Debug)]
pub(crate) struct Store {
    next_id: u32,
    pub lines: BTreeMap<u32, LineObj>,
    pub labels: BTreeMap<u32, LabelObj>,
    pub boxes: BTreeMap<u32, BoxObj>,
    pub tables: BTreeMap<u32, Table>,
    pub polylines: BTreeMap<u32, PolylineObj>,
    pub linefills: BTreeMap<u32, LinefillObj>,
    max_lines: usize,
    max_labels: usize,
    max_boxes: usize,
    max_polylines: usize,
    /// Set by every mutation; the runtime clears it.
    pub changed: bool,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            next_id: 1,
            lines: BTreeMap::new(),
            labels: BTreeMap::new(),
            boxes: BTreeMap::new(),
            tables: BTreeMap::new(),
            polylines: BTreeMap::new(),
            linefills: BTreeMap::new(),
            max_lines: DEFAULT_MAX,
            max_labels: DEFAULT_MAX,
            max_boxes: DEFAULT_MAX,
            max_polylines: DEFAULT_MAX,
            changed: false,
        }
    }
}

impl Store {
    /// A store with the limits of the `indicator()` / `strategy()` props.
    pub fn new(props: &[Prop]) -> Self {
        let get = |name: &str, max: usize| {
            props
                .iter()
                .find(|p| p.name == name)
                .and_then(|p| match p.value {
                    Lit::Int(n) => Some(n.clamp(1, max as i64) as usize),
                    _ => None,
                })
                .unwrap_or(DEFAULT_MAX)
        };
        Self {
            max_lines: get("max_lines_count", MAX_COUNT),
            max_labels: get("max_labels_count", MAX_COUNT),
            max_boxes: get("max_boxes_count", MAX_COUNT),
            max_polylines: get("max_polylines_count", MAX_POLYLINES),
            ..Self::default()
        }
    }

    /// Reserves the next object id.
    pub fn alloc(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.changed = true;
        id
    }

    /// Inserts an object created with [`Store::alloc`] and collects garbage.
    pub fn insert_line(&mut self, l: LineObj) -> Value {
        let id = l.id;
        self.lines.insert(id, l);
        while self.lines.len() > self.max_lines {
            if let Some((old, _)) = self.lines.pop_first() {
                self.drop_linefills_of(old);
            }
        }
        handle(ObjKind::Line, id)
    }

    pub fn insert_label(&mut self, l: LabelObj) -> Value {
        let id = l.id;
        self.labels.insert(id, l);
        while self.labels.len() > self.max_labels {
            self.labels.pop_first();
        }
        handle(ObjKind::Label, id)
    }

    pub fn insert_box(&mut self, b: BoxObj) -> Value {
        let id = b.id;
        self.boxes.insert(id, b);
        while self.boxes.len() > self.max_boxes {
            self.boxes.pop_first();
        }
        handle(ObjKind::Box, id)
    }

    pub fn insert_polyline(&mut self, p: PolylineObj) -> Value {
        let id = p.id;
        self.polylines.insert(id, p);
        while self.polylines.len() > self.max_polylines {
            self.polylines.pop_first();
        }
        handle(ObjKind::Polyline, id)
    }

    pub fn insert_table(&mut self, t: Table) -> Value {
        let id = t.obj.id;
        self.tables.insert(id, t);
        handle(ObjKind::Table, id)
    }

    /// Creates a linefill; an existing one between the same two lines is
    /// replaced (it keeps its id).
    pub fn insert_linefill(&mut self, line1: u32, line2: u32, color: Option<u32>) -> Value {
        self.changed = true;
        let existing = self
            .linefills
            .values_mut()
            .find(|f| (f.line1, f.line2) == (line1, line2) || (f.line1, f.line2) == (line2, line1));
        if let Some(f) = existing {
            f.color = color;
            return handle(ObjKind::Linefill, f.id);
        }
        let id = self.alloc();
        self.linefills.insert(
            id,
            LinefillObj {
                id,
                line1,
                line2,
                color,
            },
        );
        handle(ObjKind::Linefill, id)
    }

    /// Deletes an object; deleting a deleted object does nothing.
    pub fn delete(&mut self, h: Handle) {
        self.changed = true;
        match h.kind {
            ObjKind::Line => {
                self.lines.remove(&h.id);
                self.drop_linefills_of(h.id);
            }
            ObjKind::Label => {
                self.labels.remove(&h.id);
            }
            ObjKind::Box => {
                self.boxes.remove(&h.id);
            }
            ObjKind::Table => {
                self.tables.remove(&h.id);
            }
            ObjKind::Polyline => {
                self.polylines.remove(&h.id);
            }
            ObjKind::Linefill => {
                self.linefills.remove(&h.id);
            }
            ObjKind::ChartPoint => {}
        }
    }

    /// Copies the object `h` as it is in `src` (a preview store derived
    /// from this one) into this store, or deletes it here when `src` no
    /// longer has it. Used for objects held by `varip` variables after a
    /// realtime tick; ids allocated in `src` are never handed out again.
    pub fn adopt(&mut self, src: &Store, h: Handle) {
        fn copy<T: Clone>(dst: &mut BTreeMap<u32, T>, src: &BTreeMap<u32, T>, id: u32) {
            match src.get(&id) {
                Some(o) => {
                    dst.insert(id, o.clone());
                }
                None => {
                    dst.remove(&id);
                }
            }
        }
        if h.id >= self.next_id {
            self.next_id = src.next_id.max(h.id.wrapping_add(1).max(1));
        }
        match h.kind {
            ObjKind::Line => {
                copy(&mut self.lines, &src.lines, h.id);
                if !self.lines.contains_key(&h.id) {
                    self.drop_linefills_of(h.id);
                }
            }
            ObjKind::Label => copy(&mut self.labels, &src.labels, h.id),
            ObjKind::Box => copy(&mut self.boxes, &src.boxes, h.id),
            ObjKind::Table => copy(&mut self.tables, &src.tables, h.id),
            ObjKind::Polyline => copy(&mut self.polylines, &src.polylines, h.id),
            ObjKind::Linefill => copy(&mut self.linefills, &src.linefills, h.id),
            ObjKind::ChartPoint => return,
        }
        self.changed = true;
    }

    fn drop_linefills_of(&mut self, line: u32) {
        self.linefills
            .retain(|_, f| f.line1 != line && f.line2 != line);
    }

    /// Handles of every live object of `kind`, oldest first (`line.all`, …).
    pub fn all(&self, kind: ObjKind) -> Vec<Value> {
        let ids: Vec<u32> = match kind {
            ObjKind::Line => self.lines.keys().copied().collect(),
            ObjKind::Label => self.labels.keys().copied().collect(),
            ObjKind::Box => self.boxes.keys().copied().collect(),
            ObjKind::Table => self.tables.keys().copied().collect(),
            ObjKind::Polyline => self.polylines.keys().copied().collect(),
            ObjKind::Linefill => self.linefills.keys().copied().collect(),
            ObjKind::ChartPoint => Vec::new(),
        };
        ids.into_iter().map(|id| handle(kind, id)).collect()
    }

    /// What exists now.
    pub fn snapshot(&self) -> Drawings {
        Drawings {
            lines: self.lines.values().cloned().collect(),
            labels: self.labels.values().cloned().collect(),
            boxes: self.boxes.values().cloned().collect(),
            polylines: self.polylines.values().cloned().collect(),
            linefills: self.linefills.values().cloned().collect(),
            tables: self
                .tables
                .values()
                .map(|t| {
                    let mut obj = t.obj.clone();
                    let mut cells: Vec<TableCell> = t.cells.values().cloned().collect();
                    cells.sort_by_key(|c| (c.row, c.column));
                    obj.cells = cells;
                    obj
                })
                .collect(),
        }
    }
}

impl Table {
    pub fn new(id: u32, position: Position, columns: u32, rows: u32) -> Self {
        Table {
            obj: TableObj {
                id,
                position,
                columns,
                rows,
                bgcolor: None,
                frame_color: None,
                frame_width: 0,
                border_color: None,
                border_width: 0,
                cells: Vec::new(),
                merges: Vec::<CellMerge>::new(),
                force_overlay: false,
            },
            cells: BTreeMap::new(),
        }
    }
}

pub(crate) fn handle(kind: ObjKind, id: u32) -> Value {
    Value::Obj(Handle { kind, id })
}
