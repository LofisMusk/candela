//! The widget that shows a chart.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use candela_chart::Chart;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene};

use crate::host::{ChartHost, Frame};
use crate::input::{self, Handled};

/// Shared by the widget and whoever feeds it.
pub type SharedChart = Rc<RefCell<Chart>>;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct ChartView {
        pub chart: RefCell<Option<SharedChart>>,
        pub host: RefCell<Option<ChartHost>>,
        pub texture: RefCell<Option<gdk::Texture>>,
        /// Physical pixels of the last frame.
        pub size: Cell<(u32, u32)>,
        /// Called after input and after a new frame.
        pub changed: RefCell<Option<Rc<dyn Fn()>>>,
        /// A long press is being waited for.
        pub timer: Cell<bool>,
        /// Scale of the touchpad pinch under way.
        pub pinch: Cell<f64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ChartView {
        const NAME: &'static str = "CandelaChartView";
        type Type = super::ChartView;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for ChartView {
        fn constructed(&self) {
            self.parent_constructed();
            let events = gtk::EventControllerLegacy::new();
            let view = self.downgrade();
            events.connect_event(move |_, event| match view.upgrade() {
                Some(view) => view.on_event(event),
                None => glib::Propagation::Proceed,
            });
            self.obj().add_controller(events);
            // The controller above does not get these.
            let crossing = gtk::EventControllerMotion::new();
            let view = self.downgrade();
            crossing.connect_leave(move |_| {
                let Some(view) = view.upgrade() else { return };
                if let Some(chart) = &*view.chart.borrow() {
                    chart.borrow_mut().pointer_leave();
                }
                view.obj().update();
            });
            self.obj().add_controller(crossing);
        }
    }

    impl WidgetImpl for ChartView {
        fn realize(&self) {
            self.parent_realize();
            let widget = self.obj();
            let renderer = widget.native().and_then(|n| n.renderer());
            match ChartHost::new(&widget.display(), renderer.as_ref()) {
                Ok(host) => {
                    self.host.replace(Some(host));
                }
                Err(e) => eprintln!("chart: nothing to draw with: {e:#}"),
            }
        }

        fn unrealize(&self) {
            self.texture.take();
            self.host.take();
            self.parent_unrealize();
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let Some(place) = super::device_rect(&*self.obj()) else {
                return;
            };
            self.draw(&place);
            if let Some(texture) = &*self.texture.borrow() {
                // Not `append_scaled_texture`: at fractional scales GTK draws that through an
                // intermediate image, which blurs it. This one is exact on the pixel grid.
                snapshot.append_texture(texture, &place.logical);
            }
        }
    }

    impl ChartView {
        fn on_event(&self, event: &gdk::Event) -> glib::Propagation {
            let widget = self.obj();
            let Some(chart) = self.chart.borrow().clone() else {
                return glib::Propagation::Proceed;
            };
            let mut pinch = self.pinch.get();
            let handled = input::pointer(
                &mut chart.borrow_mut(),
                event,
                widget.upcast_ref(),
                &mut pinch,
            );
            self.pinch.set(pinch);
            match handled {
                Handled::No => return glib::Propagation::Proceed,
                Handled::Yes => {}
                Handled::Press => {
                    widget.grab_focus();
                }
                Handled::Title => {
                    let _ = widget.activate_action("win.search", None);
                }
            }
            widget.update();
            glib::Propagation::Stop
        }

        /// Wakes the chart up for a long press, the only thing it waits for.
        pub fn set_timer(&self, deadline: Option<f64>) {
            let Some(deadline) = deadline else { return };
            if self.timer.replace(true) {
                return;
            }
            let wait = Duration::from_secs_f64((deadline - input::now_ms()).max(1.0) / 1000.0);
            let view = self.downgrade();
            glib::timeout_add_local_once(wait, move || {
                let Some(view) = view.upgrade() else { return };
                view.timer.set(false);
                if let Some(chart) = &*view.chart.borrow() {
                    chart.borrow_mut().tick(input::now_ms());
                }
                view.obj().update();
            });
        }

        /// Draws the chart again if it changed.
        fn draw(&self, place: &Place) {
            let (Some(chart), Some(host)) = (&*self.chart.borrow(), &mut *self.host.borrow_mut())
            else {
                return;
            };
            let mut chart = chart.borrow_mut();
            let (w, h) = place.pixels;
            if self.size.replace(place.pixels) != place.pixels
                || chart.scale_factor() != place.scale
            {
                chart.resize(
                    f64::from(w) / place.scale,
                    f64::from(h) / place.scale,
                    place.scale,
                );
            }
            if !chart.is_dirty() && self.texture.borrow().is_some() {
                return;
            }
            match host.render(&mut chart, w, h) {
                Ok(Frame::New(texture)) => {
                    self.texture.replace(Some(texture));
                    if let Some(changed) = self.changed.borrow().clone() {
                        glib::idle_add_local_once(move || changed());
                    }
                }
                Ok(Frame::Busy) => {
                    // Not from inside of a frame: it would be dropped.
                    let widget = self.obj().clone();
                    glib::idle_add_local_once(move || widget.queue_draw());
                }
                Err(e) => eprintln!("chart: {e:#}"),
            }
        }
    }
}

glib::wrapper! {
    /// Shows a [`Chart`] and passes it the pointer. Call [`ChartView::update`] after changing it.
    pub struct ChartView(ObjectSubclass<imp::ChartView>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl ChartView {
    /// Shows `chart`.
    pub fn new(chart: SharedChart) -> Self {
        let view: Self = glib::Object::builder()
            .property("hexpand", true)
            .property("vexpand", true)
            .property("focusable", true)
            .property("accessible-role", gtk::AccessibleRole::Img)
            .build();
        view.update_property(&[gtk::accessible::Property::Label("Chart")]);
        view.imp().chart.replace(Some(chart));
        view
    }

    /// Calls `f` after the pointer or a new frame changed something in the chart.
    pub fn connect_changed(&self, f: impl Fn() + 'static) {
        self.imp().changed.replace(Some(Rc::new(f)));
    }

    /// Brings the widget up to date with the chart: the picture, the mouse cursor and timers.
    pub fn update(&self) {
        let Some(chart) = self.imp().chart.borrow().clone() else {
            return;
        };
        let (dirty, deadline) = {
            let chart = chart.borrow();
            (chart.is_dirty(), chart.next_deadline())
        };
        if let Some((x, y)) = self.pointer() {
            let cursor = chart.borrow().cursor_at(x, y).css();
            if self.cursor().and_then(|c| c.name()).as_deref() != Some(cursor) {
                self.set_cursor_from_name(Some(cursor));
            }
        }
        self.imp().set_timer(deadline);
        if dirty {
            self.queue_draw();
        }
        if let Some(changed) = self.imp().changed.borrow().clone() {
            changed();
        }
    }

    /// Where the mouse is over the chart.
    fn pointer(&self) -> Option<(f64, f64)> {
        input::pointer_position(self.upcast_ref())
    }

    /// What it draws with, for logs.
    pub fn describe(&self) -> String {
        let (w, h) = self.imp().size.get();
        match &*self.imp().host.borrow() {
            Some(host) => format!("{w}x{h} px, {}", host.describe()),
            None => "no host".to_owned(),
        }
    }
}

struct Place {
    scale: f64,
    pixels: (u32, u32),
    logical: graphene::Rect,
}

/// The widget's area in whole device pixels, so that a texture of that size is shown without
/// resampling when the scale is fractional.
fn device_rect(widget: &impl IsA<gtk::Widget>) -> Option<Place> {
    let native = widget.native()?;
    let scale = native.surface()?.scale();
    let (tx, ty) = native.surface_transform();
    let origin = widget.compute_point(&native, &graphene::Point::zero())?;
    let (x, y) = (f64::from(origin.x()) + tx, f64::from(origin.y()) + ty);
    let edge = |v: f64| (v * scale).round();
    let (x0, y0) = (edge(x), edge(y));
    let x1 = edge(x + f64::from(widget.width()));
    let y1 = edge(y + f64::from(widget.height()));
    let (w, h) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
    Some(Place {
        scale,
        pixels: (w as u32, h as u32),
        logical: graphene::Rect::new(
            (x0 / scale - x) as f32,
            (y0 / scale - y) as f32,
            (w / scale) as f32,
            (h / scale) as f32,
        ),
    })
}
