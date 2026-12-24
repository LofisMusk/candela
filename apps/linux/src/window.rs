//! One window with the web app. Pages of the server stay in it; links elsewhere
//! open in the default browser; `window.open` on the server opens another window
//! of the app. Downloads ask where to save (`app.rs`). File inputs and the
//! page's alert, confirm and prompt are WebKitGTK's own dialogs.

use std::cell::Cell;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use adw::prelude::*;
use candela_linux::server;
use gtk::{gio, glib};
use url::Url;
use webkit::prelude::*;
use webkit::{
    LoadEvent, NavigationPolicyDecision, NetworkError, PolicyDecision, PolicyDecisionType,
    PolicyError, ResponsePolicyDecision, WebProcessTerminationReason, WebView,
};

use crate::app::{App, WeakApp};
use crate::web;

/// Keys of the window. They are handled after the page: a key the page takes
/// (`preventDefault`) never gets here, as in a browser.
const SHORTCUTS: [(&str, &str); 13] = [
    ("<Control>n", "app.new-window"),
    ("<Control>w", "win.close"),
    ("<Control>r", "win.reload"),
    ("F5", "win.reload"),
    ("<Control>0", "win.zoom-reset"),
    ("<Control>KP_0", "win.zoom-reset"),
    ("<Control>equal", "win.zoom-in"),
    ("<Control>plus", "win.zoom-in"),
    ("<Control>KP_Add", "win.zoom-in"),
    ("<Control>minus", "win.zoom-out"),
    ("<Control>KP_Subtract", "win.zoom-out"),
    ("F11", "win.fullscreen"),
    ("<Control>q", "app.quit"),
];

/// What a new window shows.
pub enum Load<'a> {
    /// A page of the server.
    Page(&'a Url),
    /// What `window.open` of this view asked for; WebKit loads it.
    Related(&'a WebView),
    /// A page of its own, as if it came from the server (the smoke test).
    Html(&'a str),
}

pub struct BrowserWindow {
    pub window: adw::ApplicationWindow,
    pub view: WebView,
    server: Url,
    stack: gtk::Stack,
    failure: adw::StatusPage,
    last_crash: Cell<Option<Instant>>,
}

impl BrowserWindow {
    pub fn new(app: &App, server: &Url, load: Load<'_>) -> Rc<BrowserWindow> {
        let view = app.web().view(match load {
            Load::Related(related) => Some(related),
            _ => None,
        });
        let window = adw::ApplicationWindow::builder()
            .application(app.application())
            .title("Candela")
            .default_width(1440)
            .default_height(900)
            .width_request(800)
            .height_request(560)
            .build();

        let menu = gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .menu_model(&menu_model())
            .primary(true)
            .tooltip_text("Main Menu")
            .build();
        let header = adw::HeaderBar::new();
        header.pack_end(&menu);

        let change = gtk::Button::builder()
            .label("Change Server…")
            .action_name("app.change-server")
            .css_classes(["pill"])
            .build();
        let retry = gtk::Button::builder()
            .label("Try Again")
            .action_name("win.reload")
            .css_classes(["pill", "suggested-action"])
            .build();
        let buttons = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .halign(gtk::Align::Center)
            .build();
        buttons.append(&change);
        buttons.append(&retry);
        let failure = adw::StatusPage::builder()
            .icon_name("network-offline-symbolic")
            .child(&buttons)
            .build();

        let stack = gtk::Stack::new();
        stack.add_named(&view, Some("web"));
        stack.add_named(&failure, Some("failure"));
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&stack));
        window.set_content(Some(&toolbar));
        // The page has all the room in full screen.
        window.connect_fullscreened_notify(glib::clone!(
            #[weak]
            toolbar,
            move |window| toolbar.set_reveal_top_bars(!window.is_fullscreen())
        ));

        let this = Rc::new(BrowserWindow {
            window,
            view,
            server: server.clone(),
            stack,
            failure,
            last_crash: Cell::new(None),
        });
        this.add_actions();
        this.add_shortcuts();
        this.connect_view(app.downgrade());

        match load {
            Load::Page(url) => {
                this.view.load_uri(url.as_str());
                this.window.present();
            }
            Load::Related(_) => {
                // Shown once WebKit has what it needs (`ready-to-show`).
                let window = this.window.downgrade();
                this.view.connect_ready_to_show(move |_| {
                    if let Some(window) = window.upgrade() {
                        window.present();
                    }
                });
            }
            Load::Html(html) => {
                this.view.load_html(html, Some(server.as_str()));
                this.window.present();
            }
        }
        this.view.grab_focus();
        this
    }

    fn add_actions(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let action = move |name: &str, run: fn(&BrowserWindow)| {
            let weak: Weak<BrowserWindow> = weak.clone();
            gio::ActionEntry::builder(name)
                .activate(move |_: &adw::ApplicationWindow, _, _| {
                    if let Some(this) = weak.upgrade() {
                        run(&this);
                    }
                })
                .build()
        };
        self.window.add_action_entries([
            action("reload", BrowserWindow::reload),
            action("zoom-in", |this| this.zoom_by(0.1)),
            action("zoom-out", |this| this.zoom_by(-0.1)),
            action("zoom-reset", |this| this.set_zoom(1.0)),
            action("fullscreen", |this| {
                this.window.set_fullscreened(!this.window.is_fullscreen());
            }),
            action("close", |this| this.window.close()),
        ]);
    }

    fn add_shortcuts(&self) {
        let controller = gtk::ShortcutController::new();
        controller.set_propagation_phase(gtk::PropagationPhase::Bubble);
        for (trigger, action) in SHORTCUTS {
            if let Some(trigger) = gtk::ShortcutTrigger::parse_string(trigger) {
                controller.add_shortcut(gtk::Shortcut::new(
                    Some(trigger),
                    Some(gtk::NamedAction::new(action)),
                ));
            }
        }
        self.window.add_controller(controller);
    }

    fn connect_view(self: &Rc<Self>, app: WeakApp) {
        let view = &self.view;

        let window = self.window.downgrade();
        view.connect_title_notify(move |view| {
            if let Some(window) = window.upgrade() {
                let title = view.title().unwrap_or_default();
                window.set_title(Some(if title.is_empty() { "Candela" } else { &title }));
            }
        });

        let server = self.server.clone();
        let window = self.window.downgrade();
        view.connect_decide_policy(move |_, decision, kind| {
            let parent = window.upgrade().map(|w| w.upcast::<gtk::Window>());
            decide(decision, kind, &server, parent.as_ref())
        });

        let weak = Rc::downgrade(self);
        view.connect_load_changed(move |_, event| {
            if event == LoadEvent::Committed
                && let Some(this) = weak.upgrade()
            {
                this.stack.set_visible_child_name("web");
            }
        });

        let weak = Rc::downgrade(self);
        view.connect_load_failed(move |_, _, _, error| {
            // A load replaced by another, or one that became a download.
            if error.matches(NetworkError::Cancelled)
                || error.matches(PolicyError::FrameLoadInterruptedByPolicyChange)
            {
                return false;
            }
            if let Some(this) = weak.upgrade() {
                this.show_failure(error.message());
            }
            true
        });

        let weak = Rc::downgrade(self);
        view.connect_web_process_terminated(move |view, reason| {
            let Some(this) = weak.upgrade() else { return };
            if reason == WebProcessTerminationReason::TerminatedByApi {
                return;
            }
            // Once is bad luck; twice in a row is a page that cannot run here.
            let now = Instant::now();
            let again = this
                .last_crash
                .replace(Some(now))
                .is_some_and(|last| now.duration_since(last) < Duration::from_secs(10));
            if again {
                this.show_failure("The page stopped working twice in a row.");
            } else {
                view.reload();
            }
        });

        let server = self.server.clone();
        view.connect_create(move |view, action| {
            let uri = action.request().and_then(|r| r.uri())?;
            if !server::same_origin(&uri, &server) {
                return None;
            }
            let app = app.upgrade()?;
            app.open_related(view).map(|view| view.upcast())
        });

        let window = self.window.downgrade();
        view.connect_close(move |_| {
            if let Some(window) = window.upgrade() {
                window.close();
            }
        });
    }

    fn reload(&self) {
        if self.stack.visible_child_name().as_deref() == Some("failure") {
            self.stack.set_visible_child_name("web");
            match self.view.uri() {
                Some(uri) if !uri.is_empty() => self.view.reload(),
                _ => self.view.load_uri(self.server.as_str()),
            }
        } else {
            self.view.reload();
        }
    }

    fn zoom_by(&self, step: f64) {
        self.set_zoom(self.view.zoom_level() + step);
    }

    fn set_zoom(&self, zoom: f64) {
        self.view
            .set_zoom_level(((zoom * 10.0).round() / 10.0).clamp(0.5, 2.0));
    }

    fn show_failure(&self, reason: &str) {
        self.failure
            .set_title(&format!("Can’t reach {}", server::display(&self.server)));
        self.failure
            .set_description(Some(&glib::markup_escape_text(reason)));
        self.stack.set_visible_child_name("failure");
    }
}

/// Where a navigation goes: the server's pages (and `about:`, `blob:`, `data:`
/// documents of them) in the app, other sites in the browser. Answers the server
/// sends as attachments, or cannot show, become downloads.
fn decide(
    decision: &PolicyDecision,
    kind: PolicyDecisionType,
    server: &Url,
    parent: Option<&gtk::Window>,
) -> bool {
    match kind {
        PolicyDecisionType::NavigationAction | PolicyDecisionType::NewWindowAction => {
            let Some(action) = decision
                .downcast_ref::<NavigationPolicyDecision>()
                .and_then(|d| d.navigation_action())
            else {
                return false;
            };
            let uri = action
                .request()
                .and_then(|r| r.uri())
                .map(|u| u.to_string())
                .unwrap_or_default();
            let new_window = kind == PolicyDecisionType::NewWindowAction;
            let scheme = uri.split(':').next().unwrap_or("").to_ascii_lowercase();
            let document = matches!(scheme.as_str(), "about" | "blob" | "data");
            if server::same_origin(&uri, server) || (document && !new_window) {
                decision.use_();
            } else {
                // A frame that loads by itself has no gesture; only what the
                // user clicked opens the browser.
                if !document && (new_window || action.is_user_gesture()) {
                    web::open_outside(&uri, parent);
                }
                decision.ignore();
            }
            true
        }
        PolicyDecisionType::Response => {
            let Some(response) = decision.downcast_ref::<ResponsePolicyDecision>() else {
                return false;
            };
            let attachment = response
                .response()
                .and_then(|r| r.http_headers())
                .and_then(|h| h.one("Content-Disposition"))
                .is_some_and(|v| {
                    v.trim_start()
                        .to_ascii_lowercase()
                        .starts_with("attachment")
                });
            if attachment || !response.is_mime_type_supported() {
                decision.download();
                return true;
            }
            false
        }
        _ => false,
    }
}

fn menu_model() -> gio::Menu {
    let item = |label: &str, action: &str, accel: Option<&str>| {
        let item = gio::MenuItem::new(Some(label), Some(action));
        if let Some(accel) = accel {
            item.set_attribute_value("accel", Some(&accel.to_variant()));
        }
        item
    };
    let windows = gio::Menu::new();
    windows.append_item(&item("New Window", "app.new-window", Some("<Control>n")));
    let page = gio::Menu::new();
    page.append_item(&item("Reload", "win.reload", Some("<Control>r")));
    page.append_item(&item("Zoom In", "win.zoom-in", Some("<Control>plus")));
    page.append_item(&item("Zoom Out", "win.zoom-out", Some("<Control>minus")));
    page.append_item(&item("Actual Size", "win.zoom-reset", Some("<Control>0")));
    page.append_item(&item("Full Screen", "win.fullscreen", Some("F11")));
    let app = gio::Menu::new();
    app.append_item(&item("Change Server…", "app.change-server", None));
    app.append_item(&item("About Candela", "app.about", None));
    let menu = gio::Menu::new();
    menu.append_section(None, &windows);
    menu.append_section(None, &page);
    menu.append_section(None, &app);
    menu
}
