//! The panel at the right with the bar of icons that opens and closes it.

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::icon::{Icon, SIDE_BAR};
use crate::widgets::{describe, toggle};

pub const MIN_WIDTH: f64 = 320.0;
const MAX_WIDTH: f64 = 600.0;

pub struct Panel {
    /// The chart with the panel beside it, or above it in a narrow window.
    pub split: adw::OverlaySplitView,
    pub rail: gtk::Box,
}

fn set_width(split: &adw::OverlaySplitView, width: f64) {
    let width = width.round().clamp(MIN_WIDTH, MAX_WIDTH);
    split.set_min_sidebar_width(width);
    split.set_max_sidebar_width(width);
}

impl Panel {
    /// `content` beside `panel`. `resized` gets the width the user dragged it to.
    pub fn new(
        content: &impl IsA<gtk::Widget>,
        panel: &impl IsA<gtk::Widget>,
        width: f64,
        resized: impl Fn(f64) + 'static,
    ) -> Self {
        let handle = gtk::Box::builder()
            .halign(gtk::Align::Start)
            .css_classes(["handle-line"])
            .build();
        handle.set_cursor_from_name(Some("col-resize"));
        let sidebar = gtk::Overlay::builder().child(panel).build();
        sidebar.add_overlay(&handle);

        let split = adw::OverlaySplitView::builder()
            .content(content)
            .sidebar(&sidebar)
            .sidebar_position(gtk::PackType::End)
            .sidebar_width_unit(adw::LengthUnit::Px)
            // The window decides when it opens and closes.
            .pin_sidebar(true)
            .enable_show_gesture(false)
            .enable_hide_gesture(false)
            .build();
        set_width(&split, width);

        let drag = gtk::GestureDrag::new();
        let resizing = split.downgrade();
        drag.connect_drag_update(move |drag, dx, _| {
            let (Some(split), Some(handle), Some((x, _))) =
                (resizing.upgrade(), drag.widget(), drag.start_point())
            else {
                return;
            };
            // The handle moves with the edge, so measure in the parent.
            let at = gtk::graphene::Point::new((x + dx) as f32, 0.0);
            if let Some(at) = handle.compute_point(&split, &at) {
                set_width(&split, f64::from(split.width()) - f64::from(at.x()));
            }
        });
        let resizing = split.downgrade();
        let resized = Rc::new(resized);
        drag.connect_drag_end(move |_, _, _| {
            if let Some(split) = resizing.upgrade() {
                resized(split.max_sidebar_width());
            }
        });
        handle.add_controller(drag);

        let rail = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(2)
            .css_classes(["side-bar", "right"])
            .build();
        let watchlist = toggle("win.panel", "watchlist");
        watchlist.set_child(Some(&Icon::new("list", SIDE_BAR)));
        watchlist.set_halign(gtk::Align::Center);
        describe(&watchlist, "Watchlist (Alt+W)");
        rail.append(&watchlist);
        Self { split, rail }
    }

    /// Calls `f` when it was closed by a click beside it, in a narrow window.
    pub fn connect_dismissed(&self, f: impl Fn() + 'static) -> glib::SignalHandlerId {
        self.split.connect_show_sidebar_notify(move |split| {
            if !split.shows_sidebar() {
                f();
            }
        })
    }
}
