//! Drawing tools: lines, channels and pitchforks, Fibonacci and Gann tools, positions,
//! shapes and brushes, notes and ranges, patterns, and the measure and zoom tools. The
//! kinds and their defaults are in `kinds.rs`.
//!
//! Drawings live on the price pane and are stored as `(time, price)` points
//! ([`DrawingPoint`]), never pixels, so they survive zooming, scrolling, resizing and
//! history paging. Points past the latest bar are extrapolated with the last bar interval,
//! so drawings may reach into the future. The JSON format is in [`model`].
//!
//! Interaction (see `interact.rs`):
//! - **Create:** pick a tool ([`Chart::set_drawing_tool`]), then click/tap each point, or
//!   press on the first point and drag to the second. One-point kinds finish on the first
//!   click; positions too, with a default size. Paths and polylines end with a click on
//!   their last point ([`Chart::finish_drawing`]); a click on the first one closes a
//!   polyline. Brushes follow the pointer until it is released, without snapping.
//!   `Shift` (or [`Chart::set_angle_snap`]) constrains lines and fibs to 45° steps; the magnet
//!   ([`Chart::set_magnet`]) snaps to the bar's open/high/low/close, and holding `Mod`
//!   (⌘/Ctrl) toggles it while drawing. The tool returns to the cursor after one drawing
//!   unless "stay in drawing mode" is on. `Esc` cancels.
//! - **Edit:** click a drawing to select it (handles appear); drag it or a handle; `Shift`
//!   constrains moves to one axis and handles of lines to 45°; `Delete`/`Backspace`
//!   removes it. Locked drawings are selectable but not editable.
//! - **Touch:** tap-tap or drag to create; tap selects; a selected drawing (or its handles)
//!   drags directly, an unselected one after a long press. Handles have a 44 px target.
//! - **Measure:** the measure tool or `Shift`+click: price, percent, bar and time deltas
//!   ([`Chart::measurement`]); transient, never saved, cleared by the next click or `Esc`.
//! - **Zoom:** drag a box to fill the pane with it; [`Chart::zoom_back`] undoes it.
//!
//! Changes made by the user (not by API calls) are reported through
//! [`Chart::take_drawing_changes`] so the host can persist them.

mod fib;
pub(crate) mod geom;
mod handles;
mod interact;
mod kinds;
mod lines;
pub mod model;
mod notes;
pub(crate) mod paint;
mod patterns;
mod position;
mod shapes;
mod stroke;
mod zoom;

use std::collections::{BTreeMap, HashMap};

pub use geom::{
    HANDLE_HIT_MOUSE, HANDLE_HIT_TOUCH, LINE_HIT_MOUSE, LINE_HIT_TOUCH, MAGNET_WEAK_DISTANCE,
    fib_price,
};
pub use kinds::{DrawingKind, DrawingOption, MAX_POINTS, ToolKind};
pub use model::{
    DEFAULT_FIB_LEVELS, DRAWING_FORMAT_VERSION, Drawing, DrawingFormatError, DrawingPoint,
    DrawingStyle, FibLevel, LineDash, MAX_LEVELS, MagnetMode, PositionSettings, RiskUnit,
};
pub use position::{PositionStats, position_stats};

use crate::chart::Chart;

/// What changed since the last [`Chart::take_drawing_changes`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DrawingChanges {
    /// Drawings the user created.
    pub created: Vec<String>,
    /// Drawings the user moved or edited (not newly created ones).
    pub updated: Vec<String>,
    /// Drawings the user deleted (not ones created and deleted in between).
    pub removed: Vec<String>,
    /// The active tool changed (e.g. back to the cursor after a drawing was finished).
    pub tool: bool,
    /// The selection changed.
    pub selection: bool,
    /// "Hide all drawings" was toggled with the keyboard.
    pub hidden: bool,
    /// [`Chart::drawing_progress`] changed.
    pub progress: bool,
}

impl DrawingChanges {
    /// Whether nothing changed.
    pub fn is_empty(&self) -> bool {
        self.created.is_empty()
            && self.updated.is_empty()
            && self.removed.is_empty()
            && !self.tool
            && !self.selection
            && !self.hidden
            && !self.progress
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    Created,
    Updated,
    Removed,
}

#[derive(Debug, Clone, Default)]
struct ChangeLog {
    items: BTreeMap<String, Change>,
    tool: bool,
    selection: bool,
    hidden: bool,
}

impl ChangeLog {
    fn created(&mut self, id: &str) {
        let next = match self.items.get(id) {
            // removed and created again within one poll: the host knows the id
            Some(Change::Removed) => Change::Updated,
            _ => Change::Created,
        };
        self.items.insert(id.to_owned(), next);
    }

    fn updated(&mut self, id: &str) {
        if !matches!(self.items.get(id), Some(Change::Created)) {
            self.items.insert(id.to_owned(), Change::Updated);
        }
    }

    fn removed(&mut self, id: &str) {
        if matches!(self.items.get(id), Some(Change::Created)) {
            self.items.remove(id);
        } else {
            self.items.insert(id.to_owned(), Change::Removed);
        }
    }

    fn take(&mut self) -> DrawingChanges {
        let mut out = DrawingChanges {
            tool: self.tool,
            selection: self.selection,
            hidden: self.hidden,
            ..DrawingChanges::default()
        };
        for (id, c) in std::mem::take(&mut self.items) {
            match c {
                Change::Created => out.created.push(id),
                Change::Updated => out.updated.push(id),
                Change::Removed => out.removed.push(id),
            }
        }
        self.tool = false;
        self.selection = false;
        self.hidden = false;
        out
    }
}

/// How far the drawing being created is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrawingProgress {
    /// What is being created.
    pub tool: ToolKind,
    /// Points placed so far (at least 1).
    pub placed: usize,
    /// Fewest clicks that finish it.
    pub min: usize,
    /// Most clicks; more than `min` when the user decides (paths and polylines).
    pub max: usize,
    /// Whether [`Chart::finish_drawing`] would finish it now.
    pub can_finish: bool,
}

/// The result of the measure tool.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measurement {
    /// Start point.
    pub from: DrawingPoint,
    /// End point (follows the pointer while measuring).
    pub to: DrawingPoint,
    /// `to.price - from.price`.
    pub price_change: f64,
    /// Change in percent of `from.price` (`NaN` when it is 0).
    pub percent: f64,
    /// Bars between the points (negative when `to` is earlier).
    pub bars: i64,
    /// `to.time - from.time` in milliseconds.
    pub duration_ms: i64,
    /// Whether the user is still measuring (the end follows the pointer).
    pub active: bool,
}

/// Press position of a creation click.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Press {
    x: f64,
    y: f64,
    /// The first point was placed by this press.
    placed: bool,
}

/// The pointer interaction in progress.
#[derive(Debug, Clone, Default)]
enum Op {
    #[default]
    Idle,
    /// Placing the points of a new drawing (or measurement).
    Create {
        tool: ToolKind,
        points: Vec<DrawingPoint>,
        cursor: Option<DrawingPoint>,
        press: Option<Press>,
    },
    /// Dragging a drawing (`handle: None`) or one of its handles.
    Drag {
        id: String,
        handle: Option<usize>,
        orig: Box<Drawing>,
        start: (f64, f64),
        moved: bool,
    },
    /// A press that only selected something or cleared the measurement.
    Swallow,
}

/// All drawing state kept by a chart.
#[derive(Debug, Clone)]
pub(crate) struct DrawingState {
    list: Vec<Drawing>,
    tool: Option<ToolKind>,
    magnet: MagnetMode,
    /// Constrain angles as if `Shift` were held ([`Chart::set_angle_snap`]).
    angle_snap: bool,
    stay: bool,
    hidden: bool,
    locked_all: bool,
    selected: Option<String>,
    op: Op,
    /// A finished measurement, shown until the next click.
    measure: Option<(DrawingPoint, DrawingPoint)>,
    /// Touch down on an unselected drawing: becomes a drag after a long press.
    touch_pending: Option<(String, geom::HitPart)>,
    changes: ChangeLog,
    /// The progress last reported in [`Chart::take_drawing_changes`].
    reported_progress: Option<DrawingProgress>,
    /// Views to go back to after zooming to a box.
    views: Vec<zoom::View>,
    id_prefix: String,
    next_id: u64,
    /// What new drawings of a kind start with ([`Chart::set_drawing_defaults`]).
    defaults: HashMap<DrawingKind, (DrawingStyle, Option<PositionSettings>)>,
}

impl Default for DrawingState {
    fn default() -> Self {
        Self {
            list: Vec::new(),
            tool: None,
            magnet: MagnetMode::Off,
            angle_snap: false,
            stay: false,
            hidden: false,
            locked_all: false,
            selected: None,
            op: Op::Idle,
            measure: None,
            touch_pending: None,
            changes: ChangeLog::default(),
            reported_progress: None,
            views: Vec::new(),
            id_prefix: "d".to_owned(),
            next_id: 0,
            defaults: HashMap::new(),
        }
    }
}

impl DrawingState {
    fn index_of(&self, id: &str) -> Option<usize> {
        self.list.iter().position(|d| d.id == id)
    }

    fn selected_index(&self) -> Option<usize> {
        self.index_of(self.selected.as_deref()?)
    }

    fn is_locked(&self, d: &Drawing) -> bool {
        self.locked_all || d.locked
    }

    fn new_id(&mut self) -> String {
        loop {
            self.next_id += 1;
            let id = format!("{}{}", self.id_prefix, self.next_id);
            if self.index_of(&id).is_none() {
                return id;
            }
        }
    }

    fn select(&mut self, id: Option<String>) {
        if self.selected != id {
            self.selected = id;
            self.changes.selection = true;
        }
    }

    fn set_tool(&mut self, tool: Option<ToolKind>) {
        if self.tool != tool {
            self.tool = tool;
            self.changes.tool = true;
        }
    }

    /// A new drawing in the style new drawings of `kind` have. The text and whether a
    /// polyline is closed belong to one drawing, so they are always the kind's.
    fn new_drawing(&self, id: &str, kind: DrawingKind, points: Vec<DrawingPoint>) -> Drawing {
        let mut d = Drawing::new(id, kind, points);
        if let Some((style, position)) = self.defaults.get(&kind) {
            let own = std::mem::replace(&mut d.style, style.clone());
            d.style.text = own.text;
            d.style.closed = own.closed;
            d.position = *position;
        }
        d
    }

    /// Assigns an id when missing and inserts or replaces by id.
    fn upsert(&mut self, mut d: Drawing) -> String {
        if d.id.is_empty() {
            d.id = self.new_id();
        }
        let id = d.id.clone();
        match self.index_of(&id) {
            Some(i) => self.list[i] = d,
            None => self.list.push(d),
        }
        id
    }
}

impl Chart {
    // ----- tools and modes --------------------------------------------------------------

    /// Picks a drawing tool (`None` = the cursor). Cancels a drawing in progress.
    pub fn set_drawing_tool(&mut self, tool: Option<ToolKind>) {
        if matches!(self.drawings.op, Op::Create { .. }) {
            self.drawings.op = Op::Idle;
        }
        self.drawings.measure = None;
        self.drawings.tool = tool;
        self.dirty = true;
    }

    /// The active drawing tool (`None` = the cursor).
    pub fn drawing_tool(&self) -> Option<ToolKind> {
        self.drawings.tool
    }

    /// Sets the magnet mode.
    pub fn set_magnet(&mut self, mode: MagnetMode) {
        self.drawings.magnet = mode;
    }

    /// The magnet mode.
    pub fn magnet(&self) -> MagnetMode {
        self.drawings.magnet
    }

    /// Constrains new points and dragged handles of lines and fibs to 45° steps as if
    /// `Shift` were held: for touch screens, which have no `Shift`. Moving a whole
    /// drawing and panning are not affected.
    pub fn set_angle_snap(&mut self, on: bool) {
        self.drawings.angle_snap = on;
    }

    /// Whether angles snap to 45° steps without `Shift`.
    pub fn angle_snap(&self) -> bool {
        self.drawings.angle_snap
    }

    /// Keeps the tool after a drawing is finished (instead of returning to the cursor).
    pub fn set_stay_in_drawing_mode(&mut self, stay: bool) {
        self.drawings.stay = stay;
    }

    /// Whether the tool stays active after a drawing is finished.
    pub fn stay_in_drawing_mode(&self) -> bool {
        self.drawings.stay
    }

    /// Hides (or shows) all drawings; hidden drawings cannot be hit.
    pub fn set_drawings_hidden(&mut self, hidden: bool) {
        self.drawings.hidden = hidden;
        if hidden {
            self.drawings.select(None);
        }
        self.dirty = true;
    }

    /// Whether all drawings are hidden.
    pub fn drawings_hidden(&self) -> bool {
        self.drawings.hidden
    }

    /// Locks (or unlocks) all drawings on top of their own `locked` flag.
    pub fn set_drawings_locked(&mut self, locked: bool) {
        self.drawings.locked_all = locked;
    }

    /// Whether all drawings are locked.
    pub fn drawings_locked(&self) -> bool {
        self.drawings.locked_all
    }

    /// Prefix of ids the chart generates (`<prefix><n>`, default `d`). Hosts that store
    /// drawings of several charts should set a unique prefix per session.
    pub fn set_drawing_id_prefix(&mut self, prefix: impl Into<String>) {
        self.drawings.id_prefix = prefix.into();
    }

    // ----- data -------------------------------------------------------------------------

    /// All drawings, bottom to top.
    pub fn drawings(&self) -> &[Drawing] {
        &self.drawings.list
    }

    /// The drawing with `id`.
    pub fn drawing(&self, id: &str) -> Option<&Drawing> {
        self.drawings.list.iter().find(|d| d.id == id)
    }

    /// What new drawings start with: `style` and `position` of one example per kind, whose
    /// other fields (also the text and `closed`) are ignored. Replaces the last set; kinds
    /// without an example have [`DrawingKind::default_style`]. Existing drawings stay.
    pub fn set_drawing_defaults(&mut self, examples: Vec<Drawing>) {
        self.drawings.defaults = examples
            .into_iter()
            .map(|mut d| {
                d.sanitize();
                (d.kind, (d.style, d.position))
            })
            .collect();
        // One that is being drawn shows it.
        self.dirty = true;
    }

    /// Replaces all drawings (e.g. after switching symbols). Drawings without an id get
    /// one; later duplicates of an id replace earlier ones. Cancels the interaction in
    /// progress and clears the change log, selection and measurement.
    pub fn set_drawings(&mut self, drawings: Vec<Drawing>) {
        let st = &mut self.drawings;
        st.list.clear();
        st.op = Op::Idle;
        st.measure = None;
        st.touch_pending = None;
        st.selected = None;
        st.changes = ChangeLog::default();
        for mut d in drawings {
            d.sanitize();
            st.upsert(d);
        }
        self.dirty = true;
    }

    /// Adds a drawing (or replaces the one with the same id) and returns its id; an empty
    /// id is generated. Not reported in [`Chart::take_drawing_changes`].
    pub fn add_drawing(&mut self, mut d: Drawing) -> Result<String, DrawingFormatError> {
        d.validate()?;
        d.sanitize();
        self.dirty = true;
        Ok(self.drawings.upsert(d))
    }

    /// Replaces the drawing `id` (keeping its id). Returns `Ok(false)` for an unknown id.
    pub fn update_drawing(&mut self, id: &str, mut d: Drawing) -> Result<bool, DrawingFormatError> {
        d.validate()?;
        d.sanitize();
        let Some(i) = self.drawings.index_of(id) else {
            return Ok(false);
        };
        d.id = id.to_owned();
        if let Op::Drag { id: dragged, .. } = &self.drawings.op
            && dragged == id
        {
            self.drawings.op = Op::Swallow;
        }
        self.drawings.list[i] = d;
        self.dirty = true;
        Ok(true)
    }

    /// Removes a drawing. Returns `false` for an unknown id.
    pub fn remove_drawing(&mut self, id: &str) -> bool {
        let Some(i) = self.drawings.index_of(id) else {
            return false;
        };
        self.drawings.list.remove(i);
        if self.drawings.selected.as_deref() == Some(id) {
            self.drawings.select(None);
        }
        if matches!(&self.drawings.op, Op::Drag { id: d, .. } if d == id) {
            self.drawings.op = Op::Swallow;
        }
        self.drawings.touch_pending = None;
        self.dirty = true;
        true
    }

    /// Id of the selected drawing.
    pub fn selected_drawing(&self) -> Option<&str> {
        self.drawings.selected.as_deref()
    }

    /// Selects a drawing (`None` deselects). Unknown ids deselect.
    pub fn select_drawing(&mut self, id: Option<&str>) {
        let id = id.filter(|id| self.drawings.index_of(id).is_some());
        self.drawings.selected = id.map(str::to_owned);
        self.dirty = true;
    }

    /// Deletes the selected drawing unless it is locked. Returns whether one was deleted
    /// (reported as removed in [`Chart::take_drawing_changes`]).
    pub fn delete_selected_drawing(&mut self) -> bool {
        let Some(i) = self.drawings.selected_index() else {
            return false;
        };
        if self.drawings.is_locked(&self.drawings.list[i]) {
            return false;
        }
        let d = self.drawings.list.remove(i);
        self.drawings.changes.removed(&d.id);
        self.drawings.select(None);
        self.drawings.op = Op::Idle;
        self.dirty = true;
        true
    }

    /// Changes made by the user since the last call (take semantics; cheap to poll every
    /// frame).
    pub fn take_drawing_changes(&mut self) -> DrawingChanges {
        let mut out = self.drawings.changes.take();
        let progress = self.drawing_progress();
        if self.drawings.reported_progress != progress {
            self.drawings.reported_progress = progress;
            out.progress = true;
        }
        out
    }

    /// How far the drawing being created is (`None` before its first point).
    pub fn drawing_progress(&self) -> Option<DrawingProgress> {
        let Op::Create { tool, points, .. } = &self.drawings.op else {
            return None;
        };
        if points.is_empty() || tool.is_free() {
            return None;
        }
        let (min, max) = tool.click_range();
        Some(DrawingProgress {
            tool: *tool,
            placed: points.len(),
            min,
            max,
            can_finish: min < max && points.len() >= min,
        })
    }

    /// Id of the topmost drawing at (x, y) for a mouse pointer (e.g. for a context menu).
    pub fn drawing_at(&self, x: f64, y: f64) -> Option<&str> {
        let (i, _) = self.hit_drawing(x, y, false)?;
        Some(&self.drawings.list[i].id)
    }

    /// The current measurement: the one being made, or the last finished one until the
    /// next click.
    pub fn measurement(&self) -> Option<Measurement> {
        let (from, to, active) = match &self.drawings.op {
            Op::Create {
                tool: ToolKind::Measure,
                points,
                cursor,
                ..
            } => {
                let from = *points.first()?;
                (from, cursor.unwrap_or(from), true)
            }
            _ => {
                let (a, b) = self.drawings.measure?;
                (a, b, false)
            }
        };
        let bars = match (self.index_at(from.time), self.index_at(to.time)) {
            (Some(a), Some(b)) => (b - a).round() as i64,
            _ => 0,
        };
        let change = to.price - from.price;
        Some(Measurement {
            from,
            to,
            price_change: change,
            percent: if from.price != 0.0 {
                change / from.price.abs() * 100.0
            } else {
                f64::NAN
            },
            bars,
            duration_ms: to.time - from.time,
            active,
        })
    }

    /// Whether drawings take a press before trading lines: a tool is active, a drawing is
    /// being created or dragged, or `Shift` (measure) is held.
    pub(crate) fn drawing_engaged(&self, shift: bool) -> bool {
        shift
            || self.drawings.tool.is_some()
            || matches!(self.drawings.op, Op::Create { .. } | Op::Drag { .. })
    }

    /// A keyboard shortcut picked a tool (reported, unlike API calls).
    pub(crate) fn select_tool_by_key(&mut self, tool: ToolKind) {
        self.set_drawing_tool(Some(tool));
        self.drawings.changes.tool = true;
    }

    /// The hide-all shortcut (reported, unlike API calls).
    pub(crate) fn toggle_drawings_hidden_by_key(&mut self) {
        self.set_drawings_hidden(!self.drawings.hidden);
        self.drawings.changes.hidden = true;
    }

    /// Escape: cancels a drawing in progress, a drag, the measurement, the tool or the
    /// selection (in that order). Returns `false` when there was nothing to cancel.
    pub fn cancel_drawing_interaction(&mut self) -> bool {
        let st = &mut self.drawings;
        self.dirty = true;
        match std::mem::take(&mut st.op) {
            Op::Create { .. } => {
                st.set_tool(None);
                return true;
            }
            Op::Drag { orig, .. } => {
                if let Some(i) = st.index_of(&orig.id) {
                    st.list[i] = *orig;
                }
                st.op = Op::Swallow;
                return true;
            }
            other => st.op = other,
        }
        if st.measure.take().is_some() {
            return true;
        }
        if st.tool.is_some() {
            st.set_tool(None);
            return true;
        }
        if st.selected.is_some() {
            st.select(None);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tool_tests;
