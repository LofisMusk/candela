//! Platform-agnostic input: platforms forward raw pointer, wheel, pinch and key events and
//! the chart turns them into pan, zoom, scale and crosshair changes.
//!
//! Gestures:
//! - **Mouse / pen:** hover moves the crosshair; drag in the pane pans (vertically too when
//!   auto-scale is off); drag on the price axis scales prices; drag on the time axis zooms;
//!   the wheel zooms around the cursor (horizontal wheel or `Shift`+wheel pans); the wheel
//!   over the price axis scales prices.
//! - **Touch:** one finger pans; two fingers pinch-zoom around their midpoint and pan; a
//!   long press (500 ms within 8 px) shows the crosshair, which then follows the finger and
//!   stays after lifting it; a tap hides it again.
//!
//! - **Drawings and trading lines:** on the price pane, a press goes to the drawing tools
//!   (see [`crate::drawings`]) when a tool is active, a drawing is being created or `Shift`
//!   is held (measure); else to a trading line or label under the pointer (see
//!   [`crate::trading`]); else to a drawing under the pointer; otherwise the gestures
//!   above apply.
//!
//! The chart does not read a clock. Events carry `time_ms` (any monotonic milliseconds);
//! while a touch waits for a long press, [`Chart::next_deadline`] says when to call
//! [`Chart::tick`] so the press is recognised without further movement.

use crate::chart::Chart;
use crate::keymap::{Action, Key, Modifiers, action_for};
use crate::layout::HitArea;

/// How long a touch must be held still to become a long press.
pub const LONG_PRESS_MS: f64 = 500.0;
/// How far (logical px) a touch may move and still count as a tap or long press.
pub const TOUCH_SLOP: f64 = 8.0;
/// Half the height of the zone around a separator that a finger grabs (logical px).
pub const TOUCH_SEPARATOR_HIT: f64 = 12.0;
/// Zoom sensitivity of wheel deltas in pixels (`factor = exp(-dy * WHEEL_ZOOM_SPEED)`).
pub const WHEEL_ZOOM_SPEED: f64 = 0.002;
/// Sensitivity of axis drags (`factor = exp(d * AXIS_DRAG_SPEED)`).
pub const AXIS_DRAG_SPEED: f64 = 0.005;

/// The kind of device behind a pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PointerKind {
    /// Mouse or trackpad cursor.
    #[default]
    Mouse,
    /// Finger on a touch screen.
    Touch,
    /// Stylus (handled like a mouse).
    Pen,
}

/// Which button changed state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PointerButton {
    /// Primary (left) button, or a touch contact.
    #[default]
    Primary,
    /// Secondary (right) button.
    Secondary,
    /// Middle button.
    Middle,
}

/// Mouse cursor the host should show over a point (see [`Chart::cursor_at`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cursor {
    /// Normal arrow (outside the panes).
    Default,
    /// Crosshair over a pane.
    Crosshair,
    /// Dragging the chart.
    Grabbing,
    /// Over a price axis (vertical scaling).
    NsResize,
    /// Over the time axis (horizontal zoom).
    EwResize,
    /// Over a pane separator.
    RowResize,
    /// Over a drawing (click selects it).
    Pointer,
    /// Over a drawing handle, or dragging a drawing.
    Move,
}

impl Cursor {
    /// The CSS `cursor` value.
    pub fn css(self) -> &'static str {
        match self {
            Cursor::Default => "default",
            Cursor::Crosshair => "crosshair",
            Cursor::Grabbing => "grabbing",
            Cursor::NsResize => "ns-resize",
            Cursor::EwResize => "ew-resize",
            Cursor::RowResize => "row-resize",
            Cursor::Pointer => "pointer",
            Cursor::Move => "move",
        }
    }
}

/// One pointer event in logical pixels relative to the chart's top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PointerEvent {
    /// Stable id of the pointer for the duration of a contact (touch identifier).
    pub id: u64,
    /// Device kind.
    pub kind: PointerKind,
    /// Button that changed (ignored for moves).
    pub button: PointerButton,
    /// X in logical px.
    pub x: f64,
    /// Y in logical px.
    pub y: f64,
    /// Timestamp in milliseconds from any monotonic clock.
    pub time_ms: f64,
    /// Modifier keys held (`Shift` constrains drawings, `Mod` toggles the magnet).
    pub mods: Modifiers,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Contact {
    id: u64,
    kind: PointerKind,
    x: f64,
    y: f64,
    down_x: f64,
    down_y: f64,
    down_time: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Gesture {
    #[default]
    Idle,
    /// Touch down, waiting to become a pan, tap or long press.
    Pending { id: u64 },
    /// Dragging a pane (vertical moves go to that pane's scale).
    Pan { id: u64, pane: usize },
    /// Dragging a pane's price axis.
    PriceAxis { id: u64, pane: usize },
    /// Dragging the separator above a pane.
    Separator { id: u64, pane: usize },
    /// Dragging the time axis.
    TimeAxis { id: u64 },
    /// Two-finger pinch.
    Pinch { a: u64, b: u64 },
    /// Finger moving the crosshair.
    Crosshair { id: u64, moved: bool },
    /// Creating, moving or editing a drawing (or measuring).
    Drawing { id: u64 },
    /// Dragging a trading line, a bracket out of a position, or pressing a cancel button.
    Trading { id: u64 },
}

/// Pointer and gesture state kept inside the chart.
#[derive(Debug, Clone, Default)]
pub struct InputState {
    contacts: Vec<Contact>,
    gesture: Gesture,
    /// Crosshair was summoned by a long press and stays until a tap.
    pub(crate) touch_crosshair: bool,
}

impl InputState {
    fn contact(&self, id: u64) -> Option<Contact> {
        self.contacts.iter().copied().find(|c| c.id == id)
    }

    fn touches(&self) -> impl Iterator<Item = &Contact> {
        self.contacts
            .iter()
            .filter(|c| c.kind == PointerKind::Touch)
    }
}

fn dist(a: &Contact, b: &Contact) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

impl Chart {
    /// A pointer was pressed.
    pub fn pointer_down(&mut self, ev: PointerEvent) {
        let contact = Contact {
            id: ev.id,
            kind: ev.kind,
            x: ev.x,
            y: ev.y,
            down_x: ev.x,
            down_y: ev.y,
            down_time: ev.time_ms,
        };
        self.input.contacts.retain(|c| c.id != ev.id);
        self.input.contacts.push(contact);

        if ev.kind == PointerKind::Touch {
            self.touch_down(ev);
            return;
        }
        if ev.button != PointerButton::Primary || self.input.gesture != Gesture::Idle {
            return;
        }
        let hit = self.layout.hit(ev.x, ev.y);
        if hit == HitArea::Pane(0)
            && !self.drawing_engaged(ev.mods.shift)
            && self.trading_pointer_down(&ev)
        {
            self.input.gesture = Gesture::Trading { id: ev.id };
            return;
        }
        if hit == HitArea::Pane(0) && self.drawing_pointer_down(&ev) {
            self.input.gesture = Gesture::Drawing { id: ev.id };
            return;
        }
        self.input.gesture = match hit {
            HitArea::Pane(pane) => Gesture::Pan { id: ev.id, pane },
            HitArea::PriceAxis(pane) => Gesture::PriceAxis { id: ev.id, pane },
            HitArea::Separator(pane) => Gesture::Separator { id: ev.id, pane },
            HitArea::TimeAxis => Gesture::TimeAxis { id: ev.id },
            HitArea::None => Gesture::Idle,
        };
    }

    fn touch_down(&mut self, ev: PointerEvent) {
        let touches: Vec<Contact> = self.input.touches().copied().collect();
        match (touches.len(), self.input.gesture) {
            (1, _) => {
                let sep = self.layout.panes.iter().enumerate().skip(1).find(|(_, p)| {
                    (ev.y - p.rect.y).abs() <= TOUCH_SEPARATOR_HIT && ev.x < self.layout.size.w
                });
                let hit = self.layout.hit(ev.x, ev.y);
                self.input.gesture = if let Some((pane, _)) = sep {
                    Gesture::Separator { id: ev.id, pane }
                } else if let HitArea::PriceAxis(pane) = hit {
                    Gesture::PriceAxis { id: ev.id, pane }
                } else if hit == HitArea::Pane(0)
                    && !self.drawing_engaged(false)
                    && self.trading_touch_down(&ev)
                {
                    Gesture::Trading { id: ev.id }
                } else if hit == HitArea::Pane(0) && self.drawing_touch_down(&ev) {
                    Gesture::Drawing { id: ev.id }
                } else if self.input.touch_crosshair
                    && !self.drawing_touch_pending()
                    && !self.trading_touch_pending()
                {
                    Gesture::Crosshair {
                        id: ev.id,
                        moved: false,
                    }
                } else {
                    Gesture::Pending { id: ev.id }
                };
            }
            (2, Gesture::Pending { .. } | Gesture::Pan { .. } | Gesture::Crosshair { .. }) => {
                self.input.gesture = Gesture::Pinch {
                    a: touches[0].id,
                    b: touches[1].id,
                };
            }
            _ => {}
        }
    }

    /// A pointer moved (with or without a button pressed).
    pub fn pointer_move(&mut self, ev: PointerEvent) {
        let Some(prev) = self.input.contact(ev.id) else {
            // Hover (mouse/pen without a button pressed).
            if ev.kind != PointerKind::Touch {
                self.drawing_pointer_move(&ev);
                self.set_crosshair(ev.x, ev.y);
            }
            return;
        };
        if let Some(c) = self.input.contacts.iter_mut().find(|c| c.id == ev.id) {
            c.x = ev.x;
            c.y = ev.y;
        }
        let (dx, dy) = (ev.x - prev.x, ev.y - prev.y);

        match self.input.gesture {
            Gesture::Pending { id } if id == ev.id => {
                let moved = (ev.x - prev.down_x).hypot(ev.y - prev.down_y);
                if moved > TOUCH_SLOP {
                    self.drawing_pan_started();
                    self.trading_touch_cleared();
                    let pane = self.layout.pane_at_y(prev.down_y).unwrap_or(0);
                    self.input.gesture = Gesture::Pan { id, pane };
                    self.pan(ev.x - prev.down_x, ev.y - prev.down_y);
                } else if ev.time_ms - prev.down_time >= LONG_PRESS_MS {
                    self.long_press(id, ev.x, ev.y);
                }
            }
            Gesture::Pan { id, pane } if id == ev.id => {
                self.pan_pane(pane, dx, dy);
                if ev.kind != PointerKind::Touch {
                    self.set_crosshair(ev.x, ev.y);
                }
            }
            Gesture::PriceAxis { id, pane } if id == ev.id => {
                self.scale_pane_price(pane, (dy * AXIS_DRAG_SPEED).exp());
            }
            Gesture::Separator { id, pane } if id == ev.id => {
                self.drag_separator(pane, dy);
            }
            Gesture::TimeAxis { id } if id == ev.id => {
                let anchor = self.layout.pane.w;
                self.zoom(anchor, (dx * AXIS_DRAG_SPEED).exp());
            }
            Gesture::Pinch { a, b } if a == ev.id || b == ev.id => {
                let (Some(ca), Some(cb)) = (self.input.contact(a), self.input.contact(b)) else {
                    return;
                };
                // The other finger's position is unchanged; reconstruct the previous pair.
                let (pa, pb) = if a == ev.id { (prev, cb) } else { (ca, prev) };
                let (old_d, new_d) = (dist(&pa, &pb), dist(&ca, &cb));
                let old_mid = ((pa.x + pb.x) / 2.0, (pa.y + pb.y) / 2.0);
                let new_mid = ((ca.x + cb.x) / 2.0, (ca.y + cb.y) / 2.0);
                self.time.pan(new_mid.0 - old_mid.0);
                self.price.pan(new_mid.1 - old_mid.1);
                if old_d > 1.0 && new_d > 1.0 {
                    self.time.zoom(new_mid.0, new_d / old_d);
                }
                self.relayout();
            }
            Gesture::Crosshair { id, .. } if id == ev.id => {
                self.input.gesture = Gesture::Crosshair { id, moved: true };
                self.set_crosshair(ev.x, ev.y);
            }
            Gesture::Trading { id } if id == ev.id => {
                self.trading_pointer_move(&ev);
                if ev.kind != PointerKind::Touch || self.input.touch_crosshair {
                    self.set_crosshair(ev.x, ev.y);
                }
            }
            Gesture::Drawing { id } if id == ev.id => {
                self.drawing_pointer_move(&ev);
                if ev.kind != PointerKind::Touch || self.input.touch_crosshair {
                    self.set_crosshair(ev.x, ev.y);
                }
            }
            _ => {
                if ev.kind != PointerKind::Touch {
                    self.set_crosshair(ev.x, ev.y);
                }
            }
        }
    }

    /// A pointer was released.
    pub fn pointer_up(&mut self, ev: PointerEvent) {
        let contact = self.input.contact(ev.id);
        self.input.contacts.retain(|c| c.id != ev.id);
        match self.input.gesture {
            Gesture::Pending { id } if id == ev.id => {
                // A tap: selects a drawing (or deselects) and hides a long-press crosshair.
                self.input.gesture = Gesture::Idle;
                self.trading_touch_cleared();
                self.drawing_tap();
                self.pine_tap(ev.x, ev.y);
                if self.input.touch_crosshair {
                    self.hide_crosshair();
                }
            }
            Gesture::Drawing { id } if id == ev.id => {
                self.input.gesture = Gesture::Idle;
                self.drawing_pointer_up(&ev);
            }
            Gesture::Trading { id } if id == ev.id => {
                self.input.gesture = Gesture::Idle;
                self.trading_pointer_up(&ev);
            }
            Gesture::Crosshair { id, moved } if id == ev.id => {
                self.input.gesture = Gesture::Idle;
                let held = contact.is_some_and(|c| ev.time_ms - c.down_time >= LONG_PRESS_MS);
                if !moved && !held {
                    self.hide_crosshair();
                }
            }
            Gesture::Pinch { a, b } if a == ev.id || b == ev.id => {
                let other = if a == ev.id { b } else { a };
                self.input.gesture = if let Some(c) = self.input.contact(other) {
                    let pane = self.layout.pane_at_y(c.y).unwrap_or(0);
                    Gesture::Pan { id: other, pane }
                } else {
                    Gesture::Idle
                };
            }
            Gesture::Pan { id, .. }
            | Gesture::PriceAxis { id, .. }
            | Gesture::Separator { id, .. }
            | Gesture::TimeAxis { id }
                if id == ev.id =>
            {
                self.input.gesture = Gesture::Idle;
            }
            _ => {}
        }
    }

    /// A pointer contact was cancelled by the system (treated like a release without tap).
    pub fn pointer_cancel(&mut self, id: u64) {
        self.input.contacts.retain(|c| c.id != id);
        if self.input.gesture == (Gesture::Drawing { id }) {
            self.drawing_pointer_cancel();
        }
        if self.input.gesture == (Gesture::Trading { id }) {
            self.trading_pointer_cancel();
        }
        let involved = match self.input.gesture {
            Gesture::Idle => false,
            Gesture::Drawing { id: g } | Gesture::Trading { id: g } => g == id,
            Gesture::Pending { id: g }
            | Gesture::Pan { id: g, .. }
            | Gesture::PriceAxis { id: g, .. }
            | Gesture::Separator { id: g, .. }
            | Gesture::TimeAxis { id: g }
            | Gesture::Crosshair { id: g, .. } => g == id,
            Gesture::Pinch { a, b } => a == id || b == id,
        };
        if involved {
            self.input.gesture = Gesture::Idle;
        }
    }

    /// The (mouse) pointer left the chart: hides the hover crosshair.
    pub fn pointer_leave(&mut self) {
        if !self.input.touch_crosshair && self.input.gesture == Gesture::Idle {
            self.hide_crosshair();
        }
    }

    /// Wheel or trackpad scroll at (x, y). Deltas are in pixels (positive `dy` = scroll
    /// down = zoom out). Browsers report trackpad pinch as `Ctrl`+wheel, which zooms too.
    pub fn wheel(&mut self, x: f64, y: f64, dx: f64, dy: f64, mods: Modifiers) {
        if !(dx.is_finite() && dy.is_finite()) {
            return;
        }
        match self.layout.hit(x, y) {
            HitArea::PriceAxis(pane) => self.scale_pane_price(pane, (dy * WHEEL_ZOOM_SPEED).exp()),
            HitArea::Pane(_) | HitArea::TimeAxis => {
                if mods.shift && dx == 0.0 {
                    self.pan(-dy, 0.0);
                } else if dy.abs() >= dx.abs() {
                    self.zoom(x, (-dy * WHEEL_ZOOM_SPEED).exp());
                } else {
                    self.pan(-dx, 0.0);
                }
            }
            HitArea::None | HitArea::Separator(_) => {}
        }
    }

    /// The mouse cursor to show at (x, y), taking an active drag into account.
    pub fn cursor_at(&self, x: f64, y: f64) -> Cursor {
        match self.input.gesture {
            Gesture::Pan { .. } => return Cursor::Grabbing,
            Gesture::PriceAxis { .. } => return Cursor::NsResize,
            Gesture::TimeAxis { .. } => return Cursor::EwResize,
            Gesture::Separator { .. } => return Cursor::RowResize,
            Gesture::Trading { .. } => return self.trading_op_cursor().unwrap_or(Cursor::Default),
            _ => {}
        }
        if !self.drawing_engaged(false)
            && let Some(c) = self.trading_cursor(x, y)
        {
            return c;
        }
        if let Some(c) = self.drawing_cursor(x, y) {
            return c;
        }
        match self.layout.hit(x, y) {
            HitArea::Pane(_) => Cursor::Crosshair,
            HitArea::PriceAxis(_) => Cursor::NsResize,
            HitArea::TimeAxis => Cursor::EwResize,
            HitArea::Separator(_) => Cursor::RowResize,
            HitArea::None => Cursor::Default,
        }
    }

    /// A native pinch gesture (trackpad magnify, platform gesture recognisers): zooms by
    /// `scale` (> 1 zooms in) around (cx, cy). Touch pointers do not need this; two touch
    /// pointers are recognised as a pinch automatically.
    pub fn pinch(&mut self, cx: f64, _cy: f64, scale: f64) {
        self.zoom(cx, scale);
    }

    /// A key press. Returns `true` if the chart handled it (the platform should then
    /// suppress its default action).
    pub fn key(&mut self, key: Key, mods: Modifiers) -> bool {
        match action_for(key, mods, self.apple_keys) {
            Some(Action::DeleteDrawing) => self.delete_selected_drawing(),
            Some(action) => {
                self.apply(action);
                true
            }
            None => false,
        }
    }

    /// Advances timers (long press) to `now_ms` (same clock as the events).
    pub fn tick(&mut self, now_ms: f64) {
        if let Gesture::Pending { id } = self.input.gesture
            && let Some(c) = self.input.contact(id)
            && now_ms - c.down_time >= LONG_PRESS_MS
        {
            self.long_press(id, c.x, c.y);
        }
    }

    /// When the platform should call [`Chart::tick`] next, if a timer is pending.
    pub fn next_deadline(&self) -> Option<f64> {
        match self.input.gesture {
            Gesture::Pending { id } => self.input.contact(id).map(|c| c.down_time + LONG_PRESS_MS),
            _ => None,
        }
    }

    /// A touch held still: drags a trading line or drawing it started on, else shows the
    /// crosshair.
    fn long_press(&mut self, id: u64, x: f64, y: f64) {
        let ev = PointerEvent {
            id,
            kind: PointerKind::Touch,
            x,
            y,
            ..PointerEvent::default()
        };
        if self.trading_long_press(&ev) {
            self.drawing_pan_started();
            self.input.gesture = Gesture::Trading { id };
        } else if self.drawing_long_press(x, y) {
            self.input.gesture = Gesture::Drawing { id };
        } else {
            self.start_touch_crosshair(id, x, y);
        }
    }

    fn start_touch_crosshair(&mut self, id: u64, x: f64, y: f64) {
        self.input.gesture = Gesture::Crosshair { id, moved: false };
        self.input.touch_crosshair = true;
        self.set_crosshair(x, y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::tests::chart;

    fn ev(id: u64, kind: PointerKind, x: f64, y: f64, t: f64) -> PointerEvent {
        PointerEvent {
            id,
            kind,
            button: PointerButton::Primary,
            x,
            y,
            time_ms: t,
            mods: Modifiers::default(),
        }
    }

    fn mouse(x: f64, y: f64) -> PointerEvent {
        ev(1, PointerKind::Mouse, x, y, 0.0)
    }

    fn touch(id: u64, x: f64, y: f64, t: f64) -> PointerEvent {
        ev(id, PointerKind::Touch, x, y, t)
    }

    #[test]
    fn mouse_hover_and_leave() {
        let mut c = chart(300);
        c.pointer_move(mouse(300.0, 200.0));
        assert!(c.crosshair().is_some());
        c.pointer_leave();
        assert!(c.crosshair().is_none());
    }

    #[test]
    fn mouse_drag_pans() {
        let mut c = chart(500);
        let ro = c.time_scale().right_offset();
        c.pointer_down(mouse(400.0, 300.0));
        c.pointer_move(mouse(460.0, 320.0));
        c.pointer_up(mouse(460.0, 320.0));
        assert!((c.time_scale().right_offset() - (ro - 10.0)).abs() < 1e-9);
        assert!(c.price_scale().auto_scale());
        // after release, moving only moves the crosshair
        c.pointer_move(mouse(100.0, 100.0));
        assert!((c.time_scale().right_offset() - (ro - 10.0)).abs() < 1e-9);
    }

    #[test]
    fn price_axis_drag_scales_prices() {
        let mut c = chart(300);
        let (lo, hi) = c.price_scale().price_range();
        let x = c.layout().price_axis.x + 10.0;
        c.pointer_down(mouse(x, 200.0));
        c.pointer_move(mouse(x, 260.0));
        c.pointer_up(mouse(x, 260.0));
        let (lo2, hi2) = c.price_scale().price_range();
        assert!(!c.price_scale().auto_scale());
        assert!(hi2 - lo2 > hi - lo);
    }

    #[test]
    fn time_axis_drag_zooms() {
        let mut c = chart(300);
        let y = c.layout().time_axis.y + 5.0;
        c.pointer_down(mouse(300.0, y));
        c.pointer_move(mouse(400.0, y));
        assert!(c.time_scale().bar_spacing() > 6.0);
    }

    #[test]
    fn wheel_zooms_around_cursor_and_pans() {
        let mut c = chart(500);
        let x = 300.0;
        let idx = c.time_scale().x_to_index(x);
        c.wheel(x, 200.0, 0.0, -100.0, Modifiers::default());
        assert!(c.time_scale().bar_spacing() > 6.0);
        assert!((c.time_scale().x_to_index(x) - idx).abs() < 1e-6);
        let ro = c.time_scale().right_offset();
        c.wheel(x, 200.0, 50.0, 0.0, Modifiers::default());
        assert!(c.time_scale().right_offset() > ro);
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        let ro = c.time_scale().right_offset();
        c.wheel(x, 200.0, 0.0, 50.0, shift);
        assert!(c.time_scale().right_offset() > ro);
        // over the price axis: scales prices
        c.wheel(
            c.layout().price_axis.x + 5.0,
            200.0,
            0.0,
            50.0,
            Modifiers::default(),
        );
        assert!(!c.price_scale().auto_scale());
    }

    #[test]
    fn native_pinch_zooms() {
        let mut c = chart(500);
        c.pinch(200.0, 200.0, 2.0);
        assert_eq!(c.time_scale().bar_spacing(), 12.0);
    }

    #[test]
    fn one_finger_pans_after_slop() {
        let mut c = chart(500);
        let ro = c.time_scale().right_offset();
        c.pointer_down(touch(7, 400.0, 300.0, 0.0));
        c.pointer_move(touch(7, 405.0, 300.0, 16.0)); // within slop
        assert_eq!(c.time_scale().right_offset(), ro);
        c.pointer_move(touch(7, 430.0, 300.0, 32.0)); // beyond slop: whole distance applies
        assert!((c.time_scale().right_offset() - (ro - 5.0)).abs() < 1e-9);
        c.pointer_move(touch(7, 460.0, 300.0, 48.0));
        assert!((c.time_scale().right_offset() - (ro - 10.0)).abs() < 1e-9);
        c.pointer_up(touch(7, 460.0, 300.0, 64.0));
        assert!(c.crosshair().is_none());
        assert_eq!(c.next_deadline(), None);
    }

    #[test]
    fn two_finger_pinch_zooms() {
        let mut c = chart(500);
        c.pointer_down(touch(1, 300.0, 300.0, 0.0));
        c.pointer_down(touch(2, 400.0, 300.0, 10.0));
        let mid_index = c.time_scale().x_to_index(350.0);
        c.pointer_move(touch(2, 500.0, 300.0, 20.0)); // distance 100 -> 200, midpoint 350 -> 400
        assert!((c.time_scale().bar_spacing() - 12.0).abs() < 1e-9);
        assert!((c.time_scale().x_to_index(400.0) - mid_index).abs() < 1e-6);
        // lifting one finger continues as a pan without a jump
        c.pointer_up(touch(1, 300.0, 300.0, 30.0));
        let ro = c.time_scale().right_offset();
        c.pointer_move(touch(2, 524.0, 300.0, 40.0));
        assert!((c.time_scale().right_offset() - (ro - 2.0)).abs() < 1e-9);
    }

    #[test]
    fn long_press_shows_crosshair_until_tap() {
        let mut c = chart(500);
        c.pointer_down(touch(1, 300.0, 200.0, 1000.0));
        assert_eq!(c.next_deadline(), Some(1500.0));
        c.tick(1400.0);
        assert!(c.crosshair().is_none());
        c.tick(1500.0);
        assert!(c.crosshair().is_some());
        // moving now drags the crosshair, not the chart
        let ro = c.time_scale().right_offset();
        c.pointer_move(touch(1, 360.0, 250.0, 1600.0));
        assert_eq!(c.time_scale().right_offset(), ro);
        assert_eq!(c.crosshair().unwrap().y, 250.0);
        c.pointer_up(touch(1, 360.0, 250.0, 1700.0));
        assert!(c.crosshair().is_some(), "stays after lifting");
        // dragging again moves it
        c.pointer_down(touch(2, 100.0, 100.0, 2000.0));
        c.pointer_move(touch(2, 120.0, 120.0, 2050.0));
        c.pointer_up(touch(2, 120.0, 120.0, 2100.0));
        assert_eq!(c.crosshair().unwrap().y, 120.0);
        // a tap hides it
        c.pointer_down(touch(3, 50.0, 50.0, 3000.0));
        c.pointer_up(touch(3, 50.0, 50.0, 3050.0));
        assert!(c.crosshair().is_none());
    }

    #[test]
    fn long_press_detected_on_move_without_tick() {
        let mut c = chart(500);
        c.pointer_down(touch(1, 300.0, 200.0, 0.0));
        c.pointer_move(touch(1, 302.0, 201.0, 600.0));
        assert!(c.crosshair().is_some());
    }

    #[test]
    fn cancel_resets_gesture() {
        let mut c = chart(500);
        c.pointer_down(touch(1, 300.0, 200.0, 0.0));
        c.pointer_cancel(1);
        assert_eq!(c.next_deadline(), None);
        c.tick(10_000.0);
        assert!(c.crosshair().is_none());
    }

    #[test]
    fn keys_drive_actions() {
        let mut c = chart(500);
        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        assert!(c.key(Key::Character('l'), alt));
        assert_eq!(
            c.price_scale().mode(),
            crate::price_scale::PriceScaleMode::Logarithmic
        );
        assert!(!c.key(Key::Character('x'), alt));
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        assert!(c.key(Key::ArrowUp, ctrl));
        assert!(c.time_scale().bar_spacing() > 6.0);
        c.set_apple_keymap(true);
        assert!(!c.key(Key::ArrowUp, ctrl));
    }
}
