//! The keyboard shortcuts as people read them, and the window that lists them. The chart's own
//! keys are defined in `crates/chart/src/keymap.rs`; a test compares them with this list.

use gtk::prelude::*;

use crate::generated::TOOL_GROUPS;
use crate::tools::ToolGroup;

/// Actions of the window with the keys that run them, in GTK's notation.
pub const ACCELS: &[(&str, &[&str])] = &[
    ("win.panel::watchlist", &["<Alt>w"]),
    ("win.fullscreen", &["F11"]),
    ("win.shortcuts", &["<Control>question"]),
    ("win.close", &["<Control>q", "<Control>w"]),
];

type Rows = &'static [(&'static str, &'static str)];

/// Keys of the chart, as in docs/keybindings.md.
const CHART: Rows = &[
    ("Scroll to older bars", "←"),
    ("Scroll to newer bars", "→"),
    ("Scroll to the latest bar", "Alt+Shift+→"),
    ("Zoom in", "Mod+↑"),
    ("Zoom out", "Mod+↓"),
    ("Reset chart view", "Alt+R"),
    ("Logarithmic scale", "Alt+L"),
    ("Percent scale", "Alt+P"),
    ("Invert scale", "Alt+I"),
    ("Remove the selected drawing", "Del"),
    ("Hide all drawings", "Mod+Alt+H"),
    ("Cancel the tool or selection", "Esc"),
];

/// Handled in `shell.rs`.
const WINDOW: Rows = &[
    ("Fullscreen", "Shift+F"),
    ("Watchlist", "Alt+W"),
    ("Next symbol of the watchlist", "Space"),
    ("Previous symbol of the watchlist", "Shift+Space"),
    ("Keyboard shortcuts", "Mod+?"),
    ("Quit", "Mod+Q"),
];

/// `Mod+Alt+H` in GTK's notation, `<Control><Alt>h`.
fn accelerator(keys: &str) -> String {
    let mut out = String::new();
    for part in keys.split('+') {
        out += match part {
            "Mod" => "<Control>",
            "Alt" => "<Alt>",
            "Shift" => "<Shift>",
            "←" => "Left",
            "→" => "Right",
            "↑" => "Up",
            "↓" => "Down",
            "Del" => "Delete",
            "Esc" => "Escape",
            "Space" => "space",
            "?" => "question",
            letter => return out + &letter.to_lowercase(),
        };
    }
    out
}

/// How a shortcut is written on tooltips: `Ctrl+Alt+H`.
pub fn label(keys: &str) -> String {
    keys.replace("Mod", "Ctrl")
}

/// The tools that have a key; measuring is a click with one, so it is not in the list.
fn tools() -> impl Iterator<Item = (&'static str, &'static str)> {
    TOOL_GROUPS
        .iter()
        .flat_map(ToolGroup::tools)
        .filter(|t| !t.shortcut.is_empty() && !t.shortcut.ends_with("click"))
        .map(|t| (t.label, t.shortcut))
}

/// Opens the list of shortcuts.
pub fn show(parent: &impl IsA<gtk::Window>) {
    let section = gtk::ShortcutsSection::builder()
        .section_name("shortcuts")
        .build();
    let add = |title: &str, rows: &mut dyn Iterator<Item = (&str, &str)>| {
        let group = gtk::ShortcutsGroup::builder().title(title).build();
        for (title, keys) in rows {
            let shortcut = gtk::ShortcutsShortcut::builder()
                .title(title)
                .accelerator(accelerator(keys))
                .build();
            group.add_shortcut(&shortcut);
        }
        section.add_group(&group);
    };
    let typed = [
        ("Symbol search: any letter", "a...z"),
        ("Interval: a number, then Enter", "0...9"),
    ];
    add("On the chart", &mut typed.into_iter());
    add("Chart", &mut CHART.iter().copied());
    add("Drawing", &mut tools());
    add("Window", &mut WINDOW.iter().copied());
    let window = gtk::ShortcutsWindow::builder()
        .transient_for(parent)
        .modal(true)
        .build();
    window.add_section(&section);
    window.present();
}

#[cfg(test)]
mod tests {
    use candela_chart::keymap::action_for;
    use candela_chart::{Action, Key, Modifiers, ToolKind};

    use super::*;

    fn action(keys: &str) -> Option<Action> {
        let mut mods = Modifiers::default();
        let mut key = None;
        for part in keys.split('+') {
            match part {
                "Mod" => mods.ctrl = true,
                "Alt" => mods.alt = true,
                "Shift" => mods.shift = true,
                "←" => key = Some(Key::ArrowLeft),
                "→" => key = Some(Key::ArrowRight),
                "↑" => key = Some(Key::ArrowUp),
                "↓" => key = Some(Key::ArrowDown),
                "Del" => key = Some(Key::Delete),
                "Esc" => key = Some(Key::Escape),
                "Space" => key = Some(Key::Character(' ')),
                c => key = c.to_lowercase().chars().next().map(Key::Character),
            }
        }
        action_for(key?, mods, false)
    }

    #[test]
    fn the_chart_knows_the_keys_of_the_list() {
        for (title, keys) in CHART {
            assert!(action(keys).is_some(), "{title}: {keys}");
        }
        for (title, keys) in tools() {
            let kind = match action(keys) {
                Some(Action::SelectTool(kind)) => kind,
                other => panic!("{title}: {keys} is {other:?}"),
            };
            assert_eq!(crate::tools::tool(kind).map(|t| t.label), Some(title));
            assert!(matches!(kind, ToolKind::Draw(_)));
        }
    }

    #[test]
    fn our_own_keys_are_free() {
        for (title, keys) in WINDOW {
            assert_eq!(action(keys), None, "{title}");
        }
    }

    #[test]
    fn notations() {
        assert_eq!(accelerator("Mod+Alt+H"), "<Control><Alt>h");
        assert_eq!(accelerator("Alt+Shift+→"), "<Alt><Shift>Right");
        assert_eq!(label("Mod+Alt+H"), "Ctrl+Alt+H");
    }
}
