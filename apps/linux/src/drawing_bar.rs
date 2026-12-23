//! The drawing tools at the left. A group shows the tool used last and opens a flyout with the
//! others.

use std::cell::Cell;

use candela_chart::ToolKind;
use gtk::prelude::*;

use crate::generated::TOOL_GROUPS;
use crate::icon::{Icon, SIDE_BAR};
use crate::shortcuts;
use crate::tools::Tool;
use crate::widgets::{Menu, button, describe, line, switch, toggle};

/// Size of the marker on buttons with a flyout.
const CORNER: i32 = 10;

struct Group {
    index: usize,
    button: gtk::ToggleButton,
    icon: Icon,
    shown: Cell<&'static Tool>,
}

pub struct DrawingBar {
    pub root: gtk::ScrolledWindow,
    groups: Vec<Group>,
    pub zoom_out: gtk::Button,
}

/// `button` with a small one in its corner that opens `menu`; so does a right click.
fn with_flyout(button: &gtk::ToggleButton, menu: &Menu, label: &str) -> gtk::Overlay {
    let more = gtk::MenuButton::builder()
        .popover(&menu.popover)
        .direction(gtk::ArrowType::Right)
        .halign(gtk::Align::End)
        .valign(gtk::Align::End)
        .css_classes(["more"])
        .child(&Icon::new("corner", CORNER))
        .build();
    describe(&more, label);
    let right_click = gtk::GestureClick::builder()
        .button(gtk::gdk::BUTTON_SECONDARY)
        .build();
    let opened = more.downgrade();
    right_click.connect_pressed(move |_, _, _, _| {
        if let Some(more) = opened.upgrade() {
            more.popup();
        }
    });
    button.add_controller(right_click);
    let overlay = gtk::Overlay::builder()
        .child(button)
        .halign(gtk::Align::Center)
        .build();
    overlay.add_overlay(&more);
    overlay
}

impl DrawingBar {
    pub fn new() -> Self {
        let bar = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .css_classes(["side-bar", "left"])
            .build();

        let cursor = toggle("win.tool", "cursor");
        cursor.set_child(Some(&Icon::new("cursor", SIDE_BAR)));
        cursor.set_halign(gtk::Align::Center);
        describe(&cursor, "Cursor");
        bar.append(&cursor);

        let mut groups = Vec::new();
        for (index, group) in TOOL_GROUPS.iter().enumerate() {
            let first = &group.sections[0].tools[0];
            let icon = Icon::new(first.icon, SIDE_BAR);
            let button = toggle("win.tool", first.id);
            button.set_child(Some(&icon));
            if group.tools().count() > 1 {
                let menu = Menu::new(gtk::PositionType::Right);
                for section in group.sections {
                    menu.heading(section.label);
                    for t in section.tools {
                        menu.item(t.icon, t.label, t.shortcut, "win.tool", Some(t.id));
                    }
                }
                let label = format!("More {}", group.label.to_lowercase());
                bar.append(&with_flyout(&button, &menu, &label));
            } else {
                button.set_halign(gtk::Align::Center);
                bar.append(&button);
            }
            let shown = Cell::new(first);
            groups.push(Group {
                index,
                button,
                icon,
                shown,
            });
        }
        let zoom_out = button("win.zoom-out", "d-zoomout", SIDE_BAR, "Zoom out");
        zoom_out.set_halign(gtk::Align::Center);
        zoom_out.set_visible(false);
        bar.append(&zoom_out);
        bar.append(&line());

        let menu = Menu::new(gtk::PositionType::Right);
        for (id, label) in [
            ("off", "No magnet"),
            ("weak", "Weak magnet"),
            ("strong", "Strong magnet"),
        ] {
            menu.item("", label, "", "win.magnet", Some(id));
        }
        let magnet = switch(
            "win.magnet-on",
            "magnet",
            SIDE_BAR,
            "Magnet (hold Ctrl to toggle while drawing)",
        );
        bar.append(&with_flyout(&magnet, &menu, "Magnet mode"));
        for (action, icon, tip) in [
            ("win.stay", "stay", "Stay in drawing mode"),
            ("win.lock", "lock", "Lock all drawings"),
            ("win.hide", "eye-off", "Hide all drawings (Ctrl+Alt+H)"),
        ] {
            let button = switch(action, icon, SIDE_BAR, tip);
            button.set_halign(gtk::Align::Center);
            bar.append(&button);
        }
        let remove = button(
            "win.remove-drawings",
            "trash",
            SIDE_BAR,
            "Remove all drawings",
        );
        remove.set_halign(gtk::Align::Center);
        bar.append(&remove);

        // Low windows: it scrolls instead of making the window higher.
        let root = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::External)
            .propagate_natural_width(true)
            .child(&bar)
            .build();
        let bar = Self {
            root,
            groups,
            zoom_out,
        };
        for group in &bar.groups {
            group.show(group.shown.get());
        }
        bar
    }

    /// Shows `tool` on the button of its group from now on.
    pub fn remember(&self, tool: Option<ToolKind>) {
        let Some(tool) = tool.and_then(crate::tools::tool) else {
            return;
        };
        for group in &self.groups {
            if TOOL_GROUPS[group.index].tools().any(|t| t == tool) {
                group.show(tool);
            }
        }
    }
}

impl Group {
    fn show(&self, tool: &'static Tool) {
        self.shown.set(tool);
        self.icon.show_icon(tool.icon);
        self.button
            .set_action_target_value(Some(&tool.id.to_variant()));
        let tip = match tool.shortcut {
            "" => tool.label.to_owned(),
            keys => format!("{} ({})", tool.label, shortcuts::label(keys)),
        };
        describe(&self.button, &tip);
    }
}
