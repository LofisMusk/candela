//! Buttons and menus of the toolbars. All of them run actions of the window, which also say
//! which one is on, so nothing here keeps any state.

use gtk::glib::variant::ToVariant;
use gtk::prelude::*;

use crate::icon::{Icon, TOOLBAR};

/// A button that is on while `action` is in the state `target`.
pub fn toggle(action: &str, target: &str) -> gtk::ToggleButton {
    gtk::ToggleButton::builder()
        .action_name(action)
        .action_target(&target.to_variant())
        .css_classes(["tool"])
        .focus_on_click(false)
        .build()
}

/// A button for an action that is on or off.
pub fn switch(action: &str, icon: &str, size: i32, tip: &str) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::builder()
        .action_name(action)
        .css_classes(["tool"])
        .focus_on_click(false)
        .child(&Icon::new(icon, size))
        .build();
    describe(&button, tip);
    button
}

/// A button that runs `action`.
pub fn button(action: &str, icon: &str, size: i32, tip: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .action_name(action)
        .css_classes(["tool"])
        .focus_on_click(false)
        .child(&Icon::new(icon, size))
        .build();
    describe(&button, tip);
    button
}

/// A tooltip that is also the name for screen readers.
pub fn describe(widget: &impl IsA<gtk::Widget>, text: &str) {
    widget.set_tooltip_text(Some(text));
    widget
        .upcast_ref::<gtk::Widget>()
        .update_property(&[gtk::accessible::Property::Label(text)]);
}

/// A one pixel line, to be put between things in a row or a column.
pub fn line() -> gtk::Box {
    gtk::Box::builder()
        .css_classes(["separator-line"])
        .margin_start(4)
        .margin_end(4)
        .margin_top(4)
        .margin_bottom(4)
        .build()
}

/// A popover with a column of items.
pub struct Menu {
    pub popover: gtk::Popover,
    list: gtk::Box,
}

impl Menu {
    pub fn new(position: gtk::PositionType) -> Self {
        let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(640)
            .child(&list)
            .build();
        let popover = gtk::Popover::builder()
            .has_arrow(false)
            .position(position)
            .child(&scroll)
            .build();
        // The next key is for the chart, not for the button that opened the menu.
        popover.connect_closed(|popover| {
            let _ = popover.activate_action("win.focus-chart", None);
        });
        Self { popover, list }
    }

    /// Text above a group of items.
    pub fn heading(&self, text: &str) -> gtk::Label {
        let label = gtk::Label::builder()
            .label(text)
            .xalign(0.0)
            .css_classes(["menu-heading"])
            .build();
        self.list.append(&label);
        label
    }

    pub fn separator(&self) {
        self.list.append(&line());
    }

    /// An item; with a `target` it is marked while the action is in that state.
    pub fn item(&self, icon: &str, label: &str, keys: &str, action: &str, target: Option<&str>) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        if !icon.is_empty() {
            row.append(&Icon::new(icon, TOOLBAR));
        }
        let text = gtk::Label::builder()
            .label(label)
            .xalign(0.0)
            .hexpand(true)
            .build();
        row.append(&text);
        if !keys.is_empty() {
            let keys = gtk::Label::builder()
                .label(crate::shortcuts::label(keys))
                .margin_start(16)
                .css_classes(["keys"])
                .build();
            row.append(&keys);
        }
        let button: gtk::Button = match target {
            Some(target) => gtk::ToggleButton::builder()
                .action_target(&target.to_variant())
                .build()
                .upcast(),
            None => gtk::Button::new(),
        };
        button.set_action_name(Some(action));
        button.set_child(Some(&row));
        button.set_css_classes(&["menu-item"]);
        let popover = self.popover.downgrade();
        button.connect_clicked(move |_| {
            if let Some(popover) = popover.upgrade() {
                popover.popdown();
            }
        });
        self.list.append(&button);
    }
}

/// Takes all rows off the list. `remove_all` would take the placeholder too.
pub fn clear_rows(list: &gtk::ListBox) {
    while let Some(row) = list.row_at_index(0) {
        list.remove(&row);
    }
}
