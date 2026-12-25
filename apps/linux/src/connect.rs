//! Asks for the server on the first start and from the menu's "Change Server…".
//! It checks `/healthz` before it gives the address back.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use candela_linux::server;
use gtk::glib;
use url::Url;
use webkit::soup;
use webkit::soup::prelude::*;

/// How long the check may take.
const PROBE_TIMEOUT_SECS: u32 = 8;

enum Probe {
    Ok,
    NotCandela,
    Unreachable(String),
}

/// Gets the checked server, or `None` when the dialog closed without one.
type OnDone = Box<dyn FnOnce(Option<Url>)>;

struct Dialog {
    window: adw::Window,
    entry: gtk::Entry,
    status: gtk::Label,
    connect: gtk::Button,
    spinner: gtk::Spinner,
    /// Counts the checks, so the answer of an older one is dropped.
    probe: Cell<u32>,
    finished: Cell<bool>,
    on_done: RefCell<Option<OnDone>>,
}

/// Shows the dialog. `on_done` gets the checked server, or `None` when the
/// dialog was closed without one.
pub fn show(
    app: &adw::Application,
    current: Option<&Url>,
    can_cancel: bool,
    on_done: impl FnOnce(Option<Url>) + 'static,
) -> adw::Window {
    let heading = gtk::Label::builder()
        .label("Which Candela server do you use?")
        .xalign(0.0)
        .css_classes(["title-4"])
        .build();
    let entry = gtk::Entry::builder()
        .text(current.map_or_else(|| server::DEFAULT_SERVER.to_owned(), server::display))
        .placeholder_text(server::DEFAULT_SERVER)
        .activates_default(true)
        .input_purpose(gtk::InputPurpose::Url)
        .build();
    let hint = gtk::Label::builder()
        .label("For example candelatrade.online, or http://localhost:8080 for a server on this computer.")
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dim-label", "caption"])
        .build();
    let status = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .selectable(true)
        .visible(false)
        .css_classes(["error", "caption"])
        .build();
    let spinner = gtk::Spinner::new();
    let cancel = gtk::Button::with_label(if can_cancel { "Cancel" } else { "Quit" });
    let connect = gtk::Button::builder()
        .label("Connect")
        .css_classes(["suggested-action"])
        .build();
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.append(&spinner);
    buttons.append(&gtk::Box::builder().hexpand(true).build());
    buttons.append(&cancel);
    buttons.append(&connect);

    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .margin_top(12)
        .margin_bottom(20)
        .margin_start(20)
        .margin_end(20)
        .build();
    body.append(&heading);
    body.append(&entry);
    body.append(&hint);
    body.append(&status);
    body.append(&buttons);

    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&body));
    let window = adw::Window::builder()
        .application(app)
        .title("Candela Server")
        .default_width(440)
        .resizable(false)
        .content(&toolbar)
        .default_widget(&connect)
        .build();

    let dialog = Rc::new(Dialog {
        window: window.clone(),
        entry: entry.clone(),
        status,
        connect: connect.clone(),
        spinner,
        probe: Cell::new(0),
        finished: Cell::new(false),
        on_done: RefCell::new(Some(Box::new(on_done))),
    });

    connect.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| dialog.start()
    ));
    cancel.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| window.close()
    ));
    entry.connect_changed(glib::clone!(
        #[weak]
        dialog,
        move |_| dialog.status.set_visible(false)
    ));
    window.connect_close_request(glib::clone!(
        #[weak]
        dialog,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_| {
            dialog.finish(None);
            glib::Propagation::Proceed
        }
    ));
    let escape = gtk::ShortcutController::new();
    escape.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string("Escape"),
        Some(gtk::NamedAction::new("window.close")),
    ));
    window.add_controller(escape);

    window.present();
    entry.grab_focus();
    window
}

impl Dialog {
    fn start(self: &Rc<Self>) {
        let Some(server) = server::parse(&self.entry.text()) else {
            self.fail("Enter an https:// address, or http:// for this computer (localhost).");
            return;
        };
        self.status.set_visible(false);
        self.connect.set_sensitive(false);
        self.spinner.start();
        let probe = self.probe.get().wrapping_add(1);
        self.probe.set(probe);
        let this = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = check(&server).await;
            let Some(this) = this.upgrade() else { return };
            if this.finished.get() || this.probe.get() != probe {
                return;
            }
            this.spinner.stop();
            this.connect.set_sensitive(true);
            let shown = server::display(&server);
            match result {
                Probe::Ok => {
                    this.finish(Some(server));
                    this.window.close();
                }
                Probe::NotCandela => {
                    this.fail(&format!(
                        "{shown} answered, but it is not a Candela server."
                    ));
                }
                Probe::Unreachable(reason) => {
                    this.fail(&format!("Can’t reach {shown}: {reason}"));
                }
            }
        });
    }

    fn fail(&self, message: &str) {
        self.status.set_label(message);
        self.status.set_visible(true);
    }

    fn finish(&self, server: Option<Url>) {
        if self.finished.replace(true) {
            return;
        }
        if let Some(on_done) = self.on_done.take() {
            on_done(server);
        }
    }
}

/// Asks `GET /healthz`, which a Candela server answers with `{"status":"ok"}`.
async fn check(server: &Url) -> Probe {
    let Some(url) = server::health_url(server) else {
        return Probe::NotCandela;
    };
    let Ok(message) = soup::Message::new("GET", url.as_str()) else {
        return Probe::NotCandela;
    };
    let session = soup::Session::new();
    session.set_timeout(PROBE_TIMEOUT_SECS);
    match session
        .send_and_read_future(&message, glib::Priority::DEFAULT)
        .await
    {
        Ok(body) if message.status() == soup::Status::Ok && server::is_healthy(&body) => Probe::Ok,
        Ok(_) => Probe::NotCandela,
        Err(error) => Probe::Unreachable(error.message().to_owned()),
    }
}
