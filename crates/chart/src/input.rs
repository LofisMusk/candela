//! Platform-agnostic input: platforms forward raw pointer, wheel, pinch and key events and
//! the chart turns them into pan, zoom, scale and crosshair changes.
//!
//! Gestures:
//! - **Mouse / pen:** hover moves the crosshair; drag in the pane pans; drag on the price
//!   axis scales prices; drag on the time axis zooms; the wheel zooms around the cursor
//!   (horizontal wheel or `Shift`+wheel pans); the wheel over the price axis scales prices.
//! - **Touch:** one finger pans; two fingers pinch-zoom around their midpoint and pan; a
//!   long press (500 ms within 8 px) shows the crosshair, which then follows the finger and
//!   stays after lifting it; a tap hides it again.
//! - **Auto-scale:** a pane's price range follows its visible bars until the user moves it:
//!   dragging that pane vertically (once the drag has moved [`AUTO_SCALE_RELEASE_MOUSE`] /
//!   [`AUTO_SCALE_RELEASE_TOUCH`] px up or down, so a sideways drag with some wobble keeps
//!   auto-scale), dragging its price axis or scrolling over it turns that pane's auto-scale
//!   off. A double click (double tap) on the price axis turns it back on. Two-finger pinches
//!   move prices only while auto-scale is already off. With
//!   [`Chart::set_free_touch_scroll`] (phones) a finger turns auto-scale off as soon as it
//!   moves, keeping the range on screen, and then moves prices with the finger like a
//!   map: no held-back vertical movement and no price range changing under a sideways
//!   drag. A pinch there only zooms time around the fingers: it neither pans nor touches
//!   prices.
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
/// Price zoom per pixel of a price axis drag (`exp(dy * speed)`): 100 px change the range
/// by about a fifth.
pub const PRICE_AXIS_DRAG_SPEED: f64 = 0.002;
/// Price zoom per pixel of wheel movement over a price axis: about 8 % per wheel notch.
pub const PRICE_AXIS_WHEEL_SPEED: f64 = 0.0007;
/// Vertical distance (logical px) a mouse drag in an auto-scaling pane must cover before it
/// turns auto-scale off and moves prices.
pub const AUTO_SCALE_RELEASE_MOUSE: f64 = 8.0;
/// Same as [`AUTO_SCALE_RELEASE_MOUSE`] for a finger, which wobbles more.
pub const AUTO_SCALE_RELEASE_TOUCH: f64 = 24.0;
/// Longest time between the two presses of a double click (or double tap) on the price axis.
pub const DOUBLE_CLICK_MS: f64 = 400.0;
/// How far apart (logical px) the two presses of a double click may be (mouse, pen).
pub const DOUBLE_CLICK_SLOP: f64 = 6.0;
/// Same as [`DOUBLE_CLICK_SLOP`] for a double tap.
pub const DOUBLE_TAP_SLOP: f64 = 24.0;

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
    /// Over a drawing (click selects it) or the title (see [`Chart::title_at`]).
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
    /// Dragging a pane (vertical moves go to that pane's scale). `held` is the vertical
    /// movement not applied yet because the pane is still auto-scaling.
    Pan { id: u64, pane: usize, held: f64 },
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
    /// Last press on a price axis: (time, x, y, pane), for double clicks.
    axis_press: Option<(f64, f64, f64, usize)>,
    /// Fingers move prices freely ([`Chart::set_free_touch_scroll`]).
    free_touch: bool,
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

fn auto_scale_release(kind: PointerKind) -> f64 {
    match kind {
        PointerKind::Touch => AUTO_SCALE_RELEASE_TOUCH,
        PointerKind::Mouse | PointerKind::Pen => AUTO_SCALE_RELEASE_MOUSE,
    }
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
        if let HitArea::PriceAxis(pane) = hit
            && self.price_axis_double_press(&ev, pane)
        {
            return;
        }
        self.input.gesture = match hit {
            HitArea::Pane(pane) => Gesture::Pan {
                id: ev.id,
                pane,
                held: 0.0,
            },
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
                    if self.price_axis_double_press(&ev, pane) {
                        return;
                    }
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
                    self.input.gesture = Gesture::Pan {
                        id,
                        pane,
                        held: 0.0,
                    };
                    self.pan_gesture(ev.kind, ev.x - prev.down_x, ev.y - prev.down_y);
                } else if ev.time_ms - prev.down_time >= LONG_PRESS_MS {
                    self.long_press(id, ev.x, ev.y);
                }
            }
            Gesture::Pan { id, .. } if id == ev.id => {
                self.pan_gesture(ev.kind, dx, dy);
                if ev.kind != PointerKind::Touch {
                    self.set_crosshair(ev.x, ev.y);
                }
            }
            Gesture::PriceAxis { id, pane } if id == ev.id && dy != 0.0 => {
                self.scale_pane_price(pane, (dy * PRICE_AXIS_DRAG_SPEED).exp());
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
                let before = self.time.clone();
                // Phones: a pinch only zooms, around the fingers; moving the chart is
                // a one-finger drag.
                if !self.input.free_touch {
                    self.time.pan(new_mid.0 - old_mid.0);
                    if !self.price.auto_scale() {
                        self.price.pan(new_mid.1 - old_mid.1);
                    }
                }
                if old_d > 1.0 && new_d > 1.0 {
                    self.time.zoom(new_mid.0, new_d / old_d);
                }
                self.time_moved_from(&before);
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

    /// Applies a drag of the current [`Gesture::Pan`] by (`dx`, `dy`). While the pane
    /// auto-scales, vertical movement is held back until it reaches the release distance,
    /// then applied in full (auto-scale off), so the content catches up with the pointer.
    fn pan_gesture(&mut self, kind: PointerKind, dx: f64, dy: f64) {
        let Gesture::Pan { id, pane, held } = self.input.gesture else {
            return;
        };
        let mut auto = self.pane_price_scale(pane).is_some_and(|s| s.auto_scale());
        if auto && kind == PointerKind::Touch && self.input.free_touch {
            self.set_pane_auto_scale(pane, false);
            auto = false;
        }
        let (apply, held) = if !auto {
            (dy, 0.0)
        } else if (held + dy).abs() >= auto_scale_release(kind) {
            (held + dy, 0.0)
        } else {
            (0.0, held + dy)
        };
        self.input.gesture = Gesture::Pan { id, pane, held };
        self.pan_pane(pane, dx, apply);
    }

    /// Recognises the second press of a double click (tap) on pane `pane`'s price axis and
    /// turns that pane's auto-scale back on. Returns `true` if it did (the press starts no
    /// gesture then).
    fn price_axis_double_press(&mut self, ev: &PointerEvent, pane: usize) -> bool {
        let slop = match ev.kind {
            PointerKind::Touch => DOUBLE_TAP_SLOP,
            PointerKind::Mouse | PointerKind::Pen => DOUBLE_CLICK_SLOP,
        };
        let double = self.input.axis_press.is_some_and(|(t, x, y, p)| {
            p == pane
                && ev.time_ms - t <= DOUBLE_CLICK_MS
                && ev.time_ms >= t
                && (ev.x - x).hypot(ev.y - y) <= slop
        });
        if double {
            self.input.axis_press = None;
            self.input.gesture = Gesture::Idle;
            self.set_pane_auto_scale(pane, true);
        } else {
            self.input.axis_press = Some((ev.time_ms, ev.x, ev.y, pane));
        }
        double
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
                    Gesture::Pan {
                        id: other,
                        pane,
                        held: 0.0,
                    }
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
    /// down = zoom out). The wheel zooms with the right edge fixed, so history stretches
    /// to the left; with `Ctrl` or `Cmd` it zooms around the pointer. Browsers report a
    /// trackpad pinch as `Ctrl`+wheel, so that one follows the pointer too.
    pub fn wheel(&mut self, x: f64, y: f64, dx: f64, dy: f64, mods: Modifiers) {
        if !(dx.is_finite() && dy.is_finite()) {
            return;
        }
        match self.layout.hit(x, y) {
            HitArea::PriceAxis(pane) => {
                self.scale_pane_price(pane, (dy * PRICE_AXIS_WHEEL_SPEED).exp());
            }
            HitArea::Pane(_) | HitArea::TimeAxis => {
                if mods.shift && dx == 0.0 {
                    self.pan(-dy, 0.0);
                } else if dy.abs() >= dx.abs() {
                    let at_pointer = mods.ctrl || mods.meta;
                    let anchor = if at_pointer { x } else { self.layout.pane.w };
                    self.zoom(anchor, (-dy * WHEEL_ZOOM_SPEED).exp());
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
        if self.title_at(x, y) {
            return Cursor::Pointer;
        }
        match self.layout.hit(x, y) {
            HitArea::Pane(_) => Cursor::Crosshair,
            HitArea::PriceAxis(_) => Cursor::NsResize,
            HitArea::TimeAxis => Cursor::EwResize,
            HitArea::Separator(_) => Cursor::RowResize,
            HitArea::None => Cursor::Default,
        }
    }

    /// Fingers move the chart freely in time and price (for phones): the first move of a
    /// one-finger drag turns auto-scale off where the range is, instead of
    /// holding vertical moves back and refitting prices while the chart is dragged
    /// sideways. Fit, reset, new bars and a double tap on the price axis still turn
    /// auto-scale on; the next drag releases it again. A pinch only zooms time around
    /// the fingers (no pan, prices untouched).
    pub fn set_free_touch_scroll(&mut self, on: bool) {
        self.input.free_touch = on;
    }

    /// Whether fingers move prices freely.
    pub fn free_touch_scroll(&self) -> bool {
        self.input.free_touch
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
        c.pointer_move(mouse(460.0, 305.0)); // vertical wobble below the release distance
        c.pointer_up(mouse(460.0, 305.0));
        assert!((c.time_scale().right_offset() - (ro - 10.0)).abs() < 1e-9);
        assert!(c.price_scale().auto_scale());
        // after release, moving only moves the crosshair
        c.pointer_move(mouse(100.0, 100.0));
        assert!((c.time_scale().right_offset() - (ro - 10.0)).abs() < 1e-9);
    }

    #[test]
    fn vertical_drag_turns_auto_scale_off_and_moves_prices() {
        let mut c = chart(500);
        let price = c.price_scale().y_to_price(300.0);
        c.pointer_down(mouse(400.0, 300.0));
        c.pointer_move(mouse(400.0, 305.0));
        assert!(
            c.price_scale().auto_scale(),
            "held back below the release distance"
        );
        assert_eq!(c.price_scale().price_to_y(price), 300.0);
        c.pointer_move(mouse(400.0, 330.0));
        assert!(!c.price_scale().auto_scale());
        // the whole vertical distance applies: the price under the pointer stays under it
        assert!((c.price_scale().price_to_y(price) - 330.0).abs() < 1e-6);
        c.pointer_move(mouse(400.0, 280.0));
        assert!((c.price_scale().price_to_y(price) - 280.0).abs() < 1e-6);
        c.pointer_up(mouse(400.0, 280.0));
        // a new data load (symbol change) turns it back on
        let bars = c.bars().to_vec();
        c.set_bars(bars);
        assert!(c.price_scale().auto_scale());
    }

    #[test]
    fn touch_swipe_with_wobble_keeps_auto_scale() {
        let mut c = chart(500);
        c.pointer_down(touch(1, 400.0, 300.0, 0.0));
        c.pointer_move(touch(1, 340.0, 312.0, 16.0));
        c.pointer_move(touch(1, 280.0, 318.0, 32.0));
        c.pointer_up(touch(1, 280.0, 318.0, 48.0));
        assert!(c.price_scale().auto_scale());
        // a deliberate vertical swipe releases it
        c.pointer_down(touch(2, 400.0, 300.0, 1000.0));
        c.pointer_move(touch(2, 402.0, 340.0, 1016.0));
        assert!(!c.price_scale().auto_scale());
    }

    #[test]
    fn double_click_on_price_axis_restores_auto_scale() {
        let mut c = chart(300);
        let x = c.layout().price_axis.x + 10.0;
        let at = |y: f64, t: f64| ev(1, PointerKind::Mouse, x, y, t);
        c.pointer_down(at(200.0, 0.0));
        c.pointer_move(at(260.0, 10.0));
        c.pointer_up(at(260.0, 20.0));
        assert!(!c.price_scale().auto_scale());
        // two presses too slow: no double click
        c.pointer_down(at(260.0, 1000.0));
        c.pointer_up(at(260.0, 1050.0));
        c.pointer_down(at(260.0, 1600.0));
        c.pointer_up(at(260.0, 1650.0));
        assert!(!c.price_scale().auto_scale());
        // quick second press
        c.pointer_down(at(261.0, 1800.0));
        assert!(c.price_scale().auto_scale());
        // a jittery move during the second click does not scale again
        c.pointer_move(at(262.0, 1810.0));
        c.pointer_up(at(262.0, 1820.0));
        assert!(c.price_scale().auto_scale());
        // a resting finger on the axis (move with dy = 0) does not turn it off
        c.pointer_down(touch(5, x, 100.0, 5000.0));
        c.pointer_move(touch(5, x + 3.0, 100.0, 5016.0));
        c.pointer_up(touch(5, x + 3.0, 100.0, 5032.0));
        assert!(c.price_scale().auto_scale());
    }

    #[test]
    fn double_tap_on_price_axis_restores_auto_scale() {
        let mut c = chart(300);
        let x = c.layout().price_axis.x + 10.0;
        c.wheel(x, 200.0, 0.0, 40.0, Modifiers::default());
        assert!(!c.price_scale().auto_scale());
        c.pointer_down(touch(1, x, 200.0, 0.0));
        c.pointer_up(touch(1, x, 200.0, 80.0));
        c.pointer_down(touch(2, x + 10.0, 212.0, 250.0));
        c.pointer_up(touch(2, x + 10.0, 212.0, 300.0));
        assert!(c.price_scale().auto_scale());
    }

    #[test]
    fn pinch_moves_prices_only_without_auto_scale() {
        let mut c = chart(500);
        c.pointer_down(touch(1, 300.0, 300.0, 0.0));
        c.pointer_down(touch(2, 400.0, 300.0, 10.0));
        c.pointer_move(touch(2, 400.0, 360.0, 20.0));
        assert!(c.price_scale().auto_scale());
    }

    #[test]
    fn free_touch_scroll_moves_prices_at_once() {
        let mut c = chart(500);
        c.set_free_touch_scroll(true);
        assert!(c.free_touch_scroll());
        let (lo, hi) = c.price_scale().price_range();
        // a sideways drag keeps the range: no refit while bars come and go
        c.pointer_down(touch(1, 300.0, 300.0, 0.0));
        c.pointer_move(touch(1, 340.0, 300.0, 16.0));
        assert!(!c.price_scale().auto_scale());
        c.pointer_move(touch(1, 600.0, 300.0, 32.0));
        assert_eq!(c.price_scale().price_range(), (lo, hi));
        // a small vertical move goes through at once, nothing held back
        c.pointer_move(touch(1, 600.0, 310.0, 48.0));
        c.pointer_up(touch(1, 600.0, 310.0, 64.0));
        let (lo2, hi2) = c.price_scale().price_range();
        assert!(lo2 > lo && hi2 > hi);
        // fit turns auto-scale on again; a pinch leaves it on (it only zooms)
        c.fit();
        assert!(c.price_scale().auto_scale());
        c.pointer_down(touch(3, 300.0, 300.0, 100.0));
        c.pointer_down(touch(4, 400.0, 300.0, 110.0));
        c.pointer_move(touch(3, 360.0, 360.0, 120.0));
        c.pointer_move(touch(4, 460.0, 360.0, 121.0));
        assert!(c.price_scale().auto_scale());
        c.pointer_up(touch(3, 360.0, 360.0, 130.0));
        c.pointer_up(touch(4, 460.0, 360.0, 131.0));
        // a mouse drag still holds vertical moves back
        c.fit();
        c.pointer_down(mouse(300.0, 300.0));
        c.pointer_move(mouse(360.0, 302.0));
        assert!(c.price_scale().auto_scale());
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
    fn wheel_keeps_the_right_edge_and_pans() {
        let mut c = chart(500);
        let x = 300.0;
        // Also when scrolled back into history.
        c.pan(900.0, 0.0);
        let edge = c.layout().pane.w;
        let at_edge = c.time_scale().x_to_index(edge);
        for dy in [-100.0, 240.0] {
            c.wheel(x, 200.0, 0.0, dy, Modifiers::default());
            assert!((c.time_scale().x_to_index(edge) - at_edge).abs() < 1e-6);
        }
        assert!(c.time_scale().bar_spacing() < 6.0);
        // Ctrl (and a trackpad pinch) zooms at the pointer.
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let idx = c.time_scale().x_to_index(x);
        c.wheel(x, 200.0, 0.0, -100.0, ctrl);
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
    fn free_touch_pinch_only_zooms_around_the_fingers() {
        let mut c = chart(500);
        c.set_free_touch_scroll(true);
        c.pointer_down(touch(1, 300.0, 300.0, 0.0));
        c.pointer_down(touch(2, 400.0, 300.0, 10.0));
        // the fingers spread and drift up and to the right
        let under = c.time_scale().x_to_index(400.0);
        c.pointer_move(touch(2, 500.0, 340.0, 20.0)); // distance 100 -> ~208, midpoint x 350 -> 400
        assert!(c.time_scale().bar_spacing() > 6.0, "zoomed in");
        assert!(
            (c.time_scale().x_to_index(400.0) - under).abs() < 1e-6,
            "the bar under the new midpoint stays there: no pan"
        );
        assert!(
            c.price_scale().auto_scale(),
            "prices still follow the bars on screen: the vertical drift moved nothing"
        );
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
