//! Pointer handling for drawings. `input.rs` routes events here when the pointer is on the
//! price pane and a drawing tool is active or a drawing is hit; otherwise the chart pans.

use super::geom::{HANDLE_HIT_MOUSE, HANDLE_HIT_TOUCH, HitPart, Pt};
use super::kinds::{DrawingKind, MAX_POINTS, ToolKind};
use super::model::{DrawingPoint, MagnetMode};
use super::stroke::simplify;
use super::{Op, Press};
use crate::chart::Chart;
use crate::input::{Cursor, PointerEvent, PointerKind, TOUCH_SLOP};
use crate::keymap::Modifiers;

/// How far (logical px) a mouse may move and still count as a click.
pub const DRAG_SLOP: f64 = 3.0;

/// Distance (logical px) between the recorded points of a freehand stroke.
const STROKE_STEP: f64 = 1.5;
/// Most points recorded of a freehand stroke before it is simplified.
const STROKE_MAX: usize = 4000;

fn slop(kind: PointerKind) -> f64 {
    if kind == PointerKind::Touch {
        TOUCH_SLOP
    } else {
        DRAG_SLOP
    }
}

/// The point `Shift` constrains against while creating: the last placed point, for a path;
/// the first one, for the second point of a line.
fn constrain_anchor(tool: ToolKind, points: &[DrawingPoint], shift: bool) -> Option<DrawingPoint> {
    match tool {
        ToolKind::Draw(k)
            if shift && k.angle_constrained() && (points.len() == 1 || k.is_open_ended()) =>
        {
            points.last().copied()
        }
        _ => None,
    }
}

impl Chart {
    /// The magnet for this event: holding `Mod` toggles the configured mode.
    fn effective_magnet(&self, mods: Modifiers) -> MagnetMode {
        let m = self.drawings.magnet;
        if mods.primary(self.apple_keys) {
            if m == MagnetMode::Off {
                MagnetMode::Strong
            } else {
                MagnetMode::Off
            }
        } else {
            m
        }
    }

    /// The point `tool` places at the pointer.
    fn tool_point(
        &self,
        tool: ToolKind,
        points: &[DrawingPoint],
        ev: &PointerEvent,
    ) -> Option<DrawingPoint> {
        if tool.is_free() {
            return self.d_point_free(ev.x, ev.y);
        }
        let anchor = constrain_anchor(tool, points, ev.mods.shift || self.drawings.angle_snap);
        self.pointer_point(ev.x, ev.y, self.effective_magnet(ev.mods), anchor)
    }

    fn point_xy(&self, p: &DrawingPoint) -> Option<Pt> {
        Some((self.d_x(p.time)?, self.d_y(p.price)))
    }

    fn create_down(&mut self, tool: ToolKind, ev: &PointerEvent) {
        let mut points = match std::mem::take(&mut self.drawings.op) {
            Op::Create {
                tool: t, points, ..
            } if t == tool => points,
            _ => Vec::new(),
        };
        let Some(p) = self.tool_point(tool, &points, ev) else {
            self.drawings.op = Op::Swallow;
            return;
        };
        let placed = points.is_empty();
        if placed {
            points.push(p);
        }
        self.drawings.op = Op::Create {
            tool,
            points,
            cursor: Some(p),
            press: Some(Press {
                x: ev.x,
                y: ev.y,
                placed,
            }),
        };
        self.dirty = true;
    }

    fn start_drag(&mut self, i: usize, part: HitPart, x: f64, y: f64) {
        let d = self.drawings.list[i].clone();
        self.drawings.select(Some(d.id.clone()));
        self.drawings.op = if self.drawings.is_locked(&d) {
            Op::Swallow
        } else {
            Op::Drag {
                id: d.id.clone(),
                handle: match part {
                    HitPart::Handle(k) => Some(k),
                    HitPart::Body => None,
                },
                orig: Box::new(d),
                start: (x, y),
                moved: false,
            }
        };
        self.dirty = true;
    }

    /// Common start of a press: continues a creation, clears a finished measurement or
    /// starts creating with the active tool. `Some(true)` = consumed.
    fn creation_down(&mut self, ev: &PointerEvent) -> Option<bool> {
        if let Op::Create { tool, .. } = self.drawings.op {
            self.create_down(tool, ev);
            return Some(true);
        }
        if self.drawings.measure.take().is_some() {
            self.dirty = true;
            if self.drawings.tool.is_none() {
                self.drawings.op = Op::Swallow;
                return Some(true);
            }
        }
        if let Some(tool) = self.drawings.tool {
            self.create_down(tool, ev);
            return Some(true);
        }
        None
    }

    /// Primary mouse/pen press on the price pane. Returns `true` if a drawing interaction
    /// took it (otherwise the chart pans).
    pub(crate) fn drawing_pointer_down(&mut self, ev: &PointerEvent) -> bool {
        if let Some(consumed) = self.creation_down(ev) {
            return consumed;
        }
        if let Some((i, part)) = self.hit_drawing(ev.x, ev.y, false) {
            self.start_drag(i, part, ev.x, ev.y);
            return true;
        }
        if ev.mods.shift {
            self.create_down(ToolKind::Measure, ev);
            return true;
        }
        if self.drawings.selected.is_some() {
            self.drawings.select(None);
            self.dirty = true;
        }
        false
    }

    /// Single touch on the price pane. Returns `true` if consumed. A touch on an unselected
    /// drawing is remembered: a tap selects it, a long press drags it
    /// ([`Chart::drawing_long_press`]), a move pans as usual.
    pub(crate) fn drawing_touch_down(&mut self, ev: &PointerEvent) -> bool {
        self.drawings.touch_pending = None;
        if let Some(consumed) = self.creation_down(ev) {
            return consumed;
        }
        let Some((i, part)) = self.hit_drawing(ev.x, ev.y, true) else {
            return false;
        };
        if self.drawings.selected_index() == Some(i)
            && !self.drawings.is_locked(&self.drawings.list[i])
        {
            self.start_drag(i, part, ev.x, ev.y);
            return true;
        }
        self.drawings.touch_pending = Some((self.drawings.list[i].id.clone(), part));
        false
    }

    /// Whether a touch is waiting on a drawing (tap selects, long press drags).
    pub(crate) fn drawing_touch_pending(&self) -> bool {
        self.drawings.touch_pending.is_some()
    }

    /// A long press on a remembered drawing: selects it and starts dragging.
    pub(crate) fn drawing_long_press(&mut self, x: f64, y: f64) -> bool {
        let Some((id, part)) = self.drawings.touch_pending.take() else {
            return false;
        };
        let Some(i) = self.drawings.index_of(&id) else {
            return false;
        };
        self.start_drag(i, part, x, y);
        true
    }

    /// A tap that was not consumed: selects the remembered drawing or deselects.
    pub(crate) fn drawing_tap(&mut self) {
        match self.drawings.touch_pending.take() {
            Some((id, _)) if self.drawings.index_of(&id).is_some() => {
                self.drawings.select(Some(id));
            }
            _ => self.drawings.select(None),
        }
        self.dirty = true;
    }

    /// The touch became a pan: forget the remembered drawing.
    pub(crate) fn drawing_pan_started(&mut self) {
        self.drawings.touch_pending = None;
    }

    /// Pointer moved, with or without a button (hover updates the creation preview).
    pub(crate) fn drawing_pointer_move(&mut self, ev: &PointerEvent) {
        match &self.drawings.op {
            Op::Create { tool, points, .. } => {
                let freehand = tool.kind().is_some_and(DrawingKind::is_freehand);
                let Some(p) = self.tool_point(*tool, points, ev) else {
                    return;
                };
                let step = points
                    .last()
                    .and_then(|q| self.point_xy(q))
                    .map_or(f64::INFINITY, |q| (q.0 - ev.x).hypot(q.1 - ev.y));
                if let Op::Create { cursor, points, .. } = &mut self.drawings.op {
                    *cursor = Some(p);
                    if freehand && step >= STROKE_STEP && points.len() < STROKE_MAX {
                        points.push(p);
                    }
                    self.dirty = true;
                }
            }
            Op::Drag { .. } => self.drag_to(ev),
            Op::Idle | Op::Swallow => {}
        }
    }

    fn drag_to(&mut self, ev: &PointerEvent) {
        let Op::Drag {
            id,
            handle,
            orig,
            start,
            moved,
        } = &mut self.drawings.op
        else {
            return;
        };
        let (mut dx, mut dy) = (ev.x - start.0, ev.y - start.1);
        if !*moved {
            if dx.hypot(dy) < slop(ev.kind) {
                return;
            }
            *moved = true;
        }
        let (id, handle, orig) = (id.clone(), *handle, orig.clone());
        let d = match handle {
            None => {
                if ev.mods.shift {
                    if dx.abs() >= dy.abs() {
                        dy = 0.0;
                    } else {
                        dx = 0.0;
                    }
                }
                self.move_drawing(&orig, dx, dy)
            }
            Some(h) => {
                let anchor = (ev.mods.shift || self.drawings.angle_snap)
                    .then(|| Self::handle_anchor(&orig, h))
                    .flatten();
                let magnet = self.effective_magnet(ev.mods);
                let Some(d) = self
                    .pointer_point(ev.x, ev.y, magnet, anchor)
                    .and_then(|p| self.drag_handle(&orig, h, p, (ev.x, ev.y)))
                else {
                    return;
                };
                d
            }
        };
        if let Some(i) = self.drawings.index_of(&id) {
            self.drawings.list[i] = d;
            self.dirty = true;
        }
    }

    /// Pointer released after a drawing interaction.
    pub(crate) fn drawing_pointer_up(&mut self, ev: &PointerEvent) {
        match std::mem::take(&mut self.drawings.op) {
            Op::Create {
                tool,
                mut points,
                cursor,
                press,
            } => {
                let cursor = self.tool_point(tool, &points, ev).or(cursor);
                let Some(press) = press else {
                    self.drawings.op = Op::Create {
                        tool,
                        points,
                        cursor,
                        press: None,
                    };
                    return;
                };
                let dragged = (ev.x - press.x).hypot(ev.y - press.y) > slop(ev.kind);
                self.dirty = true;
                if tool.kind().is_some_and(DrawingKind::is_freehand) {
                    self.finish_stroke(tool, points);
                    return;
                }
                let (min, max) = tool.click_range();
                let clicked = !press.placed && !dragged;
                if clicked && min < max && points.len() >= min {
                    let near = |p: Option<&DrawingPoint>| {
                        let tol = if ev.kind == PointerKind::Touch {
                            HANDLE_HIT_TOUCH
                        } else {
                            HANDLE_HIT_MOUSE
                        };
                        p.and_then(|p| self.point_xy(p))
                            .is_some_and(|q| (q.0 - ev.x).hypot(q.1 - ev.y) <= tol)
                    };
                    let polyline = tool == ToolKind::Draw(DrawingKind::Polyline);
                    let close = polyline && points.len() > 2 && near(points.first());
                    if close || near(points.last()) {
                        self.finish_create(tool, points, close);
                        return;
                    }
                }
                if let Some(c) = cursor {
                    if max == 1 {
                        points = vec![c];
                    } else if (!press.placed || dragged)
                        // a double click does not place two points of a longer drawing
                        && !(max > 2 && points.last() == Some(&c))
                    {
                        points.push(c);
                    }
                }
                if points.len() >= max {
                    points.truncate(max);
                    self.finish_create(tool, points, false);
                } else {
                    self.drawings.op = Op::Create {
                        tool,
                        points,
                        cursor,
                        press: None,
                    };
                }
            }
            Op::Drag { id, moved, .. } => {
                if moved {
                    self.drawings.changes.updated(&id);
                }
                self.dirty = true;
            }
            Op::Idle | Op::Swallow => {}
        }
    }

    /// Ends a path or polyline that has enough points (`Enter`, a "done" button). Returns
    /// `false` when there is none.
    pub fn finish_drawing(&mut self) -> bool {
        if !self.drawing_progress().is_some_and(|p| p.can_finish) {
            return false;
        }
        if let Op::Create { tool, points, .. } = std::mem::take(&mut self.drawings.op) {
            self.finish_create(tool, points, false);
        }
        self.dirty = true;
        true
    }

    /// Turns a freehand stroke into a drawing; a click without a stroke leaves nothing.
    fn finish_stroke(&mut self, tool: ToolKind, points: Vec<DrawingPoint>) {
        self.drawings.op = Op::Idle;
        let raw: Vec<Pt> = points.iter().filter_map(|p| self.point_xy(p)).collect();
        let points: Vec<DrawingPoint> = simplify(&raw, MAX_POINTS)
            .into_iter()
            .filter_map(|(x, y)| self.d_point_free(x, y))
            .collect();
        if points.len() >= 2 {
            self.finish_create(tool, points, false);
        }
    }

    fn finish_create(&mut self, tool: ToolKind, points: Vec<DrawingPoint>, closed: bool) {
        match tool {
            ToolKind::Measure => self.drawings.measure = Some((points[0], points[1])),
            ToolKind::Zoom => {
                self.drawings.op = Op::Idle;
                if !self.zoom_to_box(points[0], points[1]) {
                    return;
                }
            }
            ToolKind::Draw(kind) => {
                let id = self.drawings.new_id();
                let new = if kind.is_position() {
                    self.new_position(&id, kind, points[0])
                } else {
                    Some(self.drawings.new_drawing(&id, kind, points))
                };
                if let Some(mut d) = new {
                    d.style.closed = closed;
                    let st = &mut self.drawings;
                    st.list.push(d);
                    st.changes.created(&id);
                    st.select(Some(id));
                }
            }
        }
        let st = &mut self.drawings;
        st.op = Op::Idle;
        if !st.stay {
            st.set_tool(None);
        }
    }

    /// The pointer contact was cancelled: a drag snaps back, a creation keeps its points.
    pub(crate) fn drawing_pointer_cancel(&mut self) {
        self.drawings.touch_pending = None;
        match std::mem::take(&mut self.drawings.op) {
            Op::Drag { orig, .. } => {
                if let Some(i) = self.drawings.index_of(&orig.id) {
                    self.drawings.list[i] = *orig;
                }
            }
            Op::Create {
                tool,
                points,
                cursor,
                ..
            } if !points.is_empty() && !tool.is_free() => {
                self.drawings.op = Op::Create {
                    tool,
                    points,
                    cursor,
                    press: None,
                };
            }
            _ => {}
        }
        self.dirty = true;
    }

    /// Cursor for a drawing interaction at (x, y), if one applies.
    pub(crate) fn drawing_cursor(&self, x: f64, y: f64) -> Option<Cursor> {
        match &self.drawings.op {
            Op::Drag { .. } => return Some(Cursor::Move),
            Op::Create { .. } => return Some(Cursor::Crosshair),
            Op::Idle | Op::Swallow => {}
        }
        if !self.drawing_rect().contains(x, y) {
            return None;
        }
        if self.drawings.tool.is_some() {
            return Some(Cursor::Crosshair);
        }
        let (i, part) = self.hit_drawing(x, y, false)?;
        let locked = self.drawings.is_locked(&self.drawings.list[i]);
        Some(match part {
            HitPart::Handle(_) if !locked => Cursor::Move,
            _ => Cursor::Pointer,
        })
    }
}
