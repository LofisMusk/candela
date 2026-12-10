//! Pointer handling for drawings. `input.rs` routes events here when the pointer is on the
//! price pane and a drawing tool is active or a drawing is hit; otherwise the chart pans.

use super::geom::{HitPart, handle_map, time_at_index};
use super::model::{Drawing, DrawingPoint, MagnetMode, ToolKind};
use super::{Op, Press};
use crate::chart::Chart;
use crate::input::{Cursor, PointerEvent, PointerKind, TOUCH_SLOP};
use crate::keymap::Modifiers;
use crate::time_scale::time_to_index;

/// How far (logical px) a mouse may move and still count as a click.
pub const DRAG_SLOP: f64 = 3.0;

fn slop(kind: PointerKind) -> f64 {
    if kind == PointerKind::Touch {
        TOUCH_SLOP
    } else {
        DRAG_SLOP
    }
}

/// The point `Shift` constrains against while creating: the last placed point.
fn constrain_anchor(tool: ToolKind, points: &[DrawingPoint], shift: bool) -> Option<DrawingPoint> {
    match tool {
        ToolKind::Draw(k) if shift && k.angle_constrained() => points.last().copied(),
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

    fn create_down(&mut self, tool: ToolKind, ev: &PointerEvent) {
        let mut points = match std::mem::take(&mut self.drawings.op) {
            Op::Create {
                tool: t, points, ..
            } if t == tool => points,
            _ => Vec::new(),
        };
        let anchor = constrain_anchor(tool, &points, ev.mods.shift);
        let magnet = self.effective_magnet(ev.mods);
        let Some(p) = self.pointer_point(ev.x, ev.y, magnet, anchor) else {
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
                orig: d,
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
                let anchor = constrain_anchor(*tool, points, ev.mods.shift);
                let magnet = self.effective_magnet(ev.mods);
                if let Some(p) = self.pointer_point(ev.x, ev.y, magnet, anchor)
                    && let Op::Create { cursor, .. } = &mut self.drawings.op
                {
                    *cursor = Some(p);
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
        let mut d = orig.clone();
        match handle {
            None => {
                if ev.mods.shift {
                    if dx.abs() >= dy.abs() {
                        dy = 0.0;
                    } else {
                        dx = 0.0;
                    }
                }
                let dbars = (dx / self.time.bar_spacing()).round();
                for p in &mut d.points {
                    if dbars != 0.0
                        && let Some(t) = time_to_index(&self.bars, p.time)
                            .and_then(|i| time_at_index(&self.bars, i + dbars))
                    {
                        p.time = t;
                    }
                    if dy != 0.0 {
                        let price = self.d_price(self.d_y(p.price) + dy);
                        if price.is_finite() {
                            p.price = price;
                        }
                    }
                }
            }
            Some(h) => {
                let Some(&(ts, ps)) = handle_map(d.kind).get(h) else {
                    return;
                };
                let anchor = (ev.mods.shift && d.kind.angle_constrained() && h < 2)
                    .then(|| orig.points[1 - h]);
                let magnet = self.effective_magnet(ev.mods);
                let Some(p) = self.pointer_point(ev.x, ev.y, magnet, anchor) else {
                    return;
                };
                d.points[ts].time = p.time;
                d.points[ps].price = p.price;
            }
        }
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
                let anchor = constrain_anchor(tool, &points, ev.mods.shift);
                let magnet = self.effective_magnet(ev.mods);
                let cursor = self.pointer_point(ev.x, ev.y, magnet, anchor).or(cursor);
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
                let needed = tool.point_count();
                if let Some(c) = cursor {
                    if needed == 1 {
                        points = vec![c];
                    } else if !press.placed || dragged {
                        points.push(c);
                    }
                }
                if points.len() >= needed {
                    points.truncate(needed);
                    self.finish_create(tool, points);
                } else {
                    self.drawings.op = Op::Create {
                        tool,
                        points,
                        cursor,
                        press: None,
                    };
                }
                self.dirty = true;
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

    fn finish_create(&mut self, tool: ToolKind, points: Vec<DrawingPoint>) {
        let st = &mut self.drawings;
        match tool {
            ToolKind::Measure => st.measure = Some((points[0], points[1])),
            ToolKind::Draw(kind) => {
                let id = st.new_id();
                st.list.push(Drawing::new(id.clone(), kind, points));
                st.changes.created(&id);
                st.select(Some(id));
            }
        }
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
                    self.drawings.list[i] = orig;
                }
            }
            Op::Create {
                tool,
                points,
                cursor,
                ..
            } if !points.is_empty() => {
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
