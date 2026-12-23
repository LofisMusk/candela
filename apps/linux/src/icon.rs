//! The app's icons (docs/design.md): lines in the colour of the text around them.
//!
//! They are drawn here because the symbolic icons of the oldest GTK we support take only filled
//! shapes.

use std::cell::{Cell, RefCell};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, gsk};

use crate::generated::ICONS;

/// Size in toolbars and menus.
pub const TOOLBAR: i32 = 18;
/// Size in the bars at the sides.
pub const SIDE_BAR: i32 = 24;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Icon {
        pub size: Cell<i32>,
        /// Lines and solid shapes.
        pub paths: RefCell<Option<(gsk::Path, gsk::Path)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Icon {
        const NAME: &'static str = "CandelaIcon";
        type Type = super::Icon;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Icon {}

    impl WidgetImpl for Icon {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (self.size.get(), self.size.get(), -1, -1)
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let Some((lines, solid)) = &*self.paths.borrow() else {
                return;
            };
            let widget = self.obj();
            let size = self.size.get() as f32;
            let (w, h) = (widget.width() as f32, widget.height() as f32);
            snapshot.translate(&gtk::graphene::Point::new(
                ((w - size) / 2.0).round(),
                ((h - size) / 2.0).round(),
            ));
            snapshot.scale(size / 24.0, size / 24.0);
            // 1.5 px on screen, but never more than Lucide's own 2 units of the grid.
            let stroke = gsk::Stroke::new((1.5 * 24.0 / size).min(2.0));
            stroke.set_line_cap(gsk::LineCap::Round);
            stroke.set_line_join(gsk::LineJoin::Round);
            let color = widget.color();
            snapshot.append_stroke(lines, &stroke, &color);
            snapshot.append_fill(solid, gsk::FillRule::Winding, &color);
        }
    }
}

glib::wrapper! {
    /// An icon by its name in `generated.rs`.
    pub struct Icon(ObjectSubclass<imp::Icon>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Icon {
    /// The icon `name`, `size` pixels large. Decoration for screen readers: label the button.
    pub fn new(name: &str, size: i32) -> Self {
        let icon: Self = glib::Object::builder()
            .property("accessible-role", gtk::AccessibleRole::Presentation)
            .property("can-target", false)
            .build();
        icon.imp().size.set(size);
        icon.show_icon(name);
        icon
    }

    /// Shows another one.
    pub fn show_icon(&self, name: &str) {
        let paths = find(name).and_then(|(lines, solid)| {
            Some((gsk::Path::parse(lines).ok()?, gsk::Path::parse(solid).ok()?))
        });
        debug_assert!(paths.is_some(), "no icon {name}");
        self.imp().paths.replace(paths);
        self.queue_draw();
    }
}

fn find(name: &str) -> Option<(&'static str, &'static str)> {
    let i = ICONS.binary_search_by_key(&name, |i| i.0).ok()?;
    Some((ICONS[i].1, ICONS[i].2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gtk_can_read_every_icon() {
        assert!(ICONS.is_sorted_by_key(|i| i.0));
        for (name, lines, solid) in ICONS {
            assert!(!lines.is_empty() || !solid.is_empty(), "{name}");
            assert!(gsk::Path::parse(lines).is_ok(), "{name}: {lines}");
            assert!(gsk::Path::parse(solid).is_ok(), "{name}: {solid}");
        }
        assert!(find("trend").is_some() && find("nonsense").is_none());
    }
}
