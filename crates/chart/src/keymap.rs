//! Shared keyboard shortcuts for chart navigation (see `docs/keybindings.md`).
//!
//! Platforms pass the *unmodified* key: for letters the lowercase character of the physical
//! key (on the web derive it from `KeyboardEvent.code`, because `Alt+R` on macOS produces
//! `®` in `KeyboardEvent.key`). Rebinding (stored on the server) is not implemented yet.
//!
//! Drawing tools: `Alt+T` trend line, `Alt+H` horizontal line, `Alt+J` horizontal ray,
//! `Alt+V` vertical line, `Alt+F` fib retracement, `Alt+Shift+R` rectangle; `Delete` /
//! `Backspace` delete the selected drawing; `Mod+Alt+H` hides all drawings.
//!
//! Verification against current platform conventions (per keybindings.md): the bindings
//! below follow the table in keybindings.md and have not been re-verified yet.

/// A key relevant to the chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    /// Left arrow.
    ArrowLeft,
    /// Right arrow.
    ArrowRight,
    /// Up arrow.
    ArrowUp,
    /// Down arrow.
    ArrowDown,
    /// Escape.
    Escape,
    /// Delete (forward delete).
    Delete,
    /// Backspace.
    Backspace,
    /// A character key, lowercase and unmodified.
    Character(char),
}

use crate::drawings::{DrawingKind, ToolKind};

/// Modifier keys held during an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Modifiers {
    /// Shift.
    pub shift: bool,
    /// Control.
    pub ctrl: bool,
    /// Alt / Option.
    pub alt: bool,
    /// Command (macOS) / Windows / Super.
    pub meta: bool,
}

impl Modifiers {
    /// Whether `Mod` (⌘ on Apple platforms, Ctrl elsewhere) is held.
    pub fn primary(&self, apple: bool) -> bool {
        if apple { self.meta } else { self.ctrl }
    }

    fn none(&self) -> bool {
        !(self.shift || self.ctrl || self.alt || self.meta)
    }
}

/// A chart action triggered by a shortcut.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    /// Scroll towards older bars (`←`).
    ScrollLeft,
    /// Scroll towards newer bars (`→`).
    ScrollRight,
    /// Zoom in (`Mod+↑`).
    ZoomIn,
    /// Zoom out (`Mod+↓`).
    ZoomOut,
    /// Reset the chart view (`Alt+R`).
    ResetView,
    /// Scroll to the latest bar (`Alt+Shift+→`, tentative).
    ScrollToLatest,
    /// Invert the price scale (`Alt+I`).
    ToggleInvert,
    /// Toggle the logarithmic scale (`Alt+L`).
    ToggleLog,
    /// Toggle the percent scale (`Alt+P`).
    TogglePercent,
    /// Cancel a drawing, the measure tool or the selection, else hide the crosshair (`Esc`).
    Cancel,
    /// Delete the selected drawing (`Delete` / `Backspace`).
    DeleteDrawing,
    /// Pick a drawing tool (`Alt+T`, `Alt+H`, ...).
    SelectTool(ToolKind),
    /// Hide or show all drawings (`Mod+Alt+H`, tentative).
    ToggleDrawingsHidden,
}

/// The action bound to `key` with `mods`, if any. `apple` selects ⌘ as `Mod`.
pub fn action_for(key: Key, mods: Modifiers, apple: bool) -> Option<Action> {
    let alt_only = mods.alt && !mods.shift && !mods.ctrl && !mods.meta;
    let primary_only = mods.primary(apple) && !mods.shift && !mods.alt && {
        // the other of ctrl/meta must not be held
        if apple { !mods.ctrl } else { !mods.meta }
    };
    match key {
        Key::ArrowLeft if mods.none() => Some(Action::ScrollLeft),
        Key::ArrowRight if mods.none() => Some(Action::ScrollRight),
        Key::ArrowRight if mods.alt && mods.shift && !mods.ctrl && !mods.meta => {
            Some(Action::ScrollToLatest)
        }
        Key::ArrowUp if primary_only => Some(Action::ZoomIn),
        Key::ArrowDown if primary_only => Some(Action::ZoomOut),
        Key::Escape if mods.none() => Some(Action::Cancel),
        Key::Delete | Key::Backspace if mods.none() => Some(Action::DeleteDrawing),
        Key::Character(c) if alt_only => {
            let draw = |k| Some(Action::SelectTool(ToolKind::Draw(k)));
            match c.to_ascii_lowercase() {
                'r' => Some(Action::ResetView),
                'i' => Some(Action::ToggleInvert),
                'l' => Some(Action::ToggleLog),
                'p' => Some(Action::TogglePercent),
                't' => draw(DrawingKind::TrendLine),
                'h' => draw(DrawingKind::HorizontalLine),
                'j' => draw(DrawingKind::HorizontalRay),
                'v' => draw(DrawingKind::VerticalLine),
                'f' => draw(DrawingKind::FibRetracement),
                _ => None,
            }
        }
        Key::Character(c)
            if mods.alt
                && mods.shift
                && !mods.ctrl
                && !mods.meta
                && c.eq_ignore_ascii_case(&'r') =>
        {
            Some(Action::SelectTool(ToolKind::Draw(DrawingKind::Rectangle)))
        }
        Key::Character(c)
            if mods.alt
                && mods.primary(apple)
                && !mods.shift
                && (if apple { !mods.ctrl } else { !mods.meta })
                && c.eq_ignore_ascii_case(&'h') =>
        {
            Some(Action::ToggleDrawingsHidden)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers {
        shift: false,
        ctrl: false,
        alt: false,
        meta: false,
    };
    const ALT: Modifiers = Modifiers { alt: true, ..NONE };
    const CTRL: Modifiers = Modifiers { ctrl: true, ..NONE };
    const META: Modifiers = Modifiers { meta: true, ..NONE };

    #[test]
    fn bindings() {
        assert_eq!(
            action_for(Key::ArrowLeft, NONE, false),
            Some(Action::ScrollLeft)
        );
        assert_eq!(
            action_for(Key::ArrowRight, NONE, true),
            Some(Action::ScrollRight)
        );
        assert_eq!(
            action_for(Key::Character('r'), ALT, false),
            Some(Action::ResetView)
        );
        assert_eq!(
            action_for(Key::Character('I'), ALT, true),
            Some(Action::ToggleInvert)
        );
        assert_eq!(
            action_for(Key::Character('l'), ALT, false),
            Some(Action::ToggleLog)
        );
        assert_eq!(
            action_for(Key::Character('p'), ALT, false),
            Some(Action::TogglePercent)
        );
        assert_eq!(action_for(Key::Character('r'), NONE, false), None);
        assert_eq!(action_for(Key::Escape, NONE, false), Some(Action::Cancel));
        let alt_shift = Modifiers { shift: true, ..ALT };
        assert_eq!(
            action_for(Key::ArrowRight, alt_shift, false),
            Some(Action::ScrollToLatest)
        );
    }

    #[test]
    fn drawing_bindings() {
        let tool = |k| Some(Action::SelectTool(ToolKind::Draw(k)));
        assert_eq!(
            action_for(Key::Character('t'), ALT, false),
            tool(DrawingKind::TrendLine)
        );
        assert_eq!(
            action_for(Key::Character('f'), ALT, true),
            tool(DrawingKind::FibRetracement)
        );
        let alt_shift = Modifiers { shift: true, ..ALT };
        assert_eq!(
            action_for(Key::Character('r'), alt_shift, false),
            tool(DrawingKind::Rectangle)
        );
        assert_eq!(
            action_for(Key::Delete, NONE, false),
            Some(Action::DeleteDrawing)
        );
        assert_eq!(
            action_for(Key::Backspace, NONE, true),
            Some(Action::DeleteDrawing)
        );
        assert_eq!(action_for(Key::Backspace, CTRL, false), None);
        let ctrl_alt = Modifiers { alt: true, ..CTRL };
        let cmd_alt = Modifiers { alt: true, ..META };
        assert_eq!(
            action_for(Key::Character('h'), ctrl_alt, false),
            Some(Action::ToggleDrawingsHidden)
        );
        assert_eq!(
            action_for(Key::Character('h'), cmd_alt, true),
            Some(Action::ToggleDrawingsHidden)
        );
        assert_eq!(action_for(Key::Character('h'), cmd_alt, false), None);
    }

    #[test]
    fn mod_depends_on_platform() {
        assert_eq!(action_for(Key::ArrowUp, CTRL, false), Some(Action::ZoomIn));
        assert_eq!(action_for(Key::ArrowUp, META, false), None);
        assert_eq!(
            action_for(Key::ArrowDown, META, true),
            Some(Action::ZoomOut)
        );
        assert_eq!(action_for(Key::ArrowDown, CTRL, true), None);
    }
}
