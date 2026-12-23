//! Raw events of GTK for the chart, which recognises the gestures itself.

use candela_chart::{Chart, Key, Modifiers, PointerButton, PointerEvent, PointerKind};
use gtk::glib::translate::ToGlibPtr;
use gtk::prelude::*;
use gtk::{gdk, glib, graphene};

/// Pixels the chart scrolls for one notch of a wheel, as in browsers.
const WHEEL_NOTCH: f64 = 100.0;

/// What a pointer event did.
pub enum Handled {
    /// Not for the chart.
    No,
    /// The chart took it.
    Yes,
    /// The same, and a button or finger went down: the chart wants the keyboard.
    Press,
    /// The symbol in the corner was clicked.
    Title,
}

/// Milliseconds of the clock all events and timers use. Not the events' own time, which some
/// devices leave at 0.
pub fn now_ms() -> f64 {
    glib::monotonic_time() as f64 / 1000.0
}

fn modifiers(state: gdk::ModifierType) -> Modifiers {
    Modifiers {
        shift: state.contains(gdk::ModifierType::SHIFT_MASK),
        ctrl: state.contains(gdk::ModifierType::CONTROL_MASK),
        alt: state.contains(gdk::ModifierType::ALT_MASK),
        meta: state.intersects(gdk::ModifierType::SUPER_MASK | gdk::ModifierType::META_MASK),
    }
}

/// Where an event happened, in the coordinates of `widget`.
fn position(event: &gdk::Event, widget: &gtk::Widget) -> Option<(f64, f64)> {
    match event.position() {
        Some(at) => in_widget(at, widget),
        // Scrolling has none of its own.
        None => pointer_position(widget),
    }
}

/// Where the mouse is. Ask only the seat for it: an event's device may be the physical one,
/// and X11 ends the app for asking that.
pub fn pointer_position(widget: &gtk::Widget) -> Option<(f64, f64)> {
    let mouse = widget.display().default_seat()?.pointer()?;
    let (x, y, _) = widget.native()?.surface()?.device_position(&mouse)?;
    in_widget((x, y), widget)
}

fn in_widget((x, y): (f64, f64), widget: &gtk::Widget) -> Option<(f64, f64)> {
    let native = widget.native()?;
    let (tx, ty) = native.surface_transform();
    let point = graphene::Point::new((x - tx) as f32, (y - ty) as f32);
    let at = native.compute_point(widget, &point)?;
    Some((f64::from(at.x()), f64::from(at.y())))
}

/// Passes `event` on to `chart`. `pinch` keeps the scale of a touchpad gesture between calls.
pub fn pointer(
    chart: &mut Chart,
    event: &gdk::Event,
    widget: &gtk::Widget,
    pinch: &mut f64,
) -> Handled {
    use gdk::EventType as T;
    let kind = event.event_type();
    if kind == T::GrabBroken {
        // E.g. a dialog opened while a button was down.
        chart.pointer_cancel(0);
        return Handled::Yes;
    }
    let Some((x, y)) = position(event, widget) else {
        return Handled::No;
    };
    let mods = modifiers(event.modifier_state());
    let touch = matches!(
        kind,
        T::TouchBegin | T::TouchUpdate | T::TouchEnd | T::TouchCancel
    );
    // The sequence is an opaque id. Mice are 0, and no touch is.
    let id = if touch {
        let sequence = event.event_sequence();
        let pointer: *mut gdk::ffi::GdkEventSequence = sequence.to_glib_none().0;
        (pointer as usize as u64).max(1)
    } else {
        0
    };
    let button = match event.downcast_ref::<gdk::ButtonEvent>().map(|e| e.button()) {
        None | Some(gdk::BUTTON_PRIMARY) => PointerButton::Primary,
        Some(gdk::BUTTON_SECONDARY) => PointerButton::Secondary,
        Some(gdk::BUTTON_MIDDLE) => PointerButton::Middle,
        Some(_) => return Handled::No,
    };
    let pointer = PointerEvent {
        id,
        kind: if touch {
            PointerKind::Touch
        } else if event.device_tool().is_some() {
            PointerKind::Pen
        } else {
            PointerKind::Mouse
        },
        button,
        x,
        y,
        time_ms: now_ms(),
        mods,
    };
    match kind {
        T::ButtonPress | T::TouchBegin => {
            if button == PointerButton::Primary && chart.title_at(x, y) {
                return Handled::Title;
            }
            chart.pointer_down(pointer);
            return Handled::Press;
        }
        T::MotionNotify | T::TouchUpdate => chart.pointer_move(pointer),
        T::ButtonRelease | T::TouchEnd => chart.pointer_up(pointer),
        T::TouchCancel => chart.pointer_cancel(id),
        T::Scroll => {
            let Some(scroll) = event.downcast_ref::<gdk::ScrollEvent>() else {
                return Handled::No;
            };
            let unit = match scroll.unit() {
                gdk::ScrollUnit::Wheel => WHEEL_NOTCH,
                _ => 1.0,
            };
            let (dx, dy) = match scroll.direction() {
                gdk::ScrollDirection::Up => (0.0, -1.0),
                gdk::ScrollDirection::Down => (0.0, 1.0),
                gdk::ScrollDirection::Left => (-1.0, 0.0),
                gdk::ScrollDirection::Right => (1.0, 0.0),
                _ => scroll.deltas(),
            };
            chart.wheel(x, y, dx * unit, dy * unit, mods);
        }
        T::TouchpadPinch => {
            let Some(touchpad) = event.downcast_ref::<gdk::TouchpadEvent>() else {
                return Handled::No;
            };
            // The scale counts from the start of the gesture.
            let scale = touchpad.pinch_scale();
            match touchpad.gesture_phase() {
                gdk::TouchpadGesturePhase::Update if scale > 0.0 => {
                    chart.pinch(x, y, scale / pinch.max(f64::MIN_POSITIVE));
                    *pinch = scale;
                }
                _ => *pinch = 1.0,
            }
        }
        _ => return Handled::No,
    }
    Handled::Yes
}

/// The key as the shared keymap knows it: without what the modifiers make of it, and on a
/// keyboard without Latin letters the one a Latin layout has in that place.
pub fn key(
    display: &gdk::Display,
    keyval: gdk::Key,
    keycode: u32,
    state: gdk::ModifierType,
) -> Option<(Key, Modifiers)> {
    let key = match keyval {
        gdk::Key::Left | gdk::Key::KP_Left => Key::ArrowLeft,
        gdk::Key::Right | gdk::Key::KP_Right => Key::ArrowRight,
        gdk::Key::Up | gdk::Key::KP_Up => Key::ArrowUp,
        gdk::Key::Down | gdk::Key::KP_Down => Key::ArrowDown,
        gdk::Key::Escape => Key::Escape,
        gdk::Key::Delete | gdk::Key::KP_Delete => Key::Delete,
        gdk::Key::BackSpace => Key::Backspace,
        _ => {
            let latin = |k: gdk::Key| k.to_lower().to_unicode().filter(char::is_ascii_graphic);
            let other_layout = || {
                let keys = display.map_keycode(keycode)?;
                keys.iter()
                    .filter(|(place, _)| place.level() == 0)
                    .find_map(|&(_, k)| latin(k))
            };
            Key::Character(latin(keyval).or_else(other_layout)?)
        }
    };
    Some((key, modifiers(state)))
}
