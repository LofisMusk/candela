//! The application: which server, its windows, the bridge and downloads. One
//! process per session (a second start opens a window in the first).

use std::cell::{Cell, OnceCell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::Duration;

use adw::prelude::*;
use candela_linux::{bridge, server};
use gtk::{gio, glib};
use url::Url;
use webkit::prelude::*;
use webkit::{Download, DownloadError, WebView};

use crate::connect;
use crate::web::{self, Web};
use crate::window::{BrowserWindow, Load};

pub const APP_ID: &str = "io.github.lofismusk.Candela";

/// The page of `--smoke`: shown as if it came from the server, so the bridge is
/// there, and posts a message through it.
const SMOKE_PAGE: &str = "<!doctype html><title>Candela smoke test</title><p>smoke";
const SMOKE_SCRIPT: &str = r#"(() => {
  const s = window.candelaShell;
  if (!s) return JSON.stringify({ shell: false });
  s.post({ v: 1, type: "smoke" });
  const gl = document.createElement("canvas").getContext("webgl2");
  return JSON.stringify({
    shell: true, platform: s.platform, version: s.version, frozen: Object.isFrozen(s),
    webgl2: !!gl, webgpu: "gpu" in navigator, userAgent: navigator.userAgent,
  });
})()"#;

#[derive(Clone)]
pub struct App(Rc<Inner>);

#[derive(Clone)]
pub struct WeakApp(Weak<Inner>);

struct Inner {
    application: adw::Application,
    web: OnceCell<Rc<Web>>,
    server: RefCell<Option<Url>>,
    windows: RefCell<Vec<Rc<BrowserWindow>>>,
    connect: RefCell<Option<adw::Window>>,
    smoke: bool,
    /// For `--smoke`: what the bridge received, and how it ended.
    smoke_message: Cell<bool>,
    exit: Cell<glib::ExitCode>,
}

pub fn run(args: &[String], smoke: bool) -> glib::ExitCode {
    let flags = if smoke {
        gio::ApplicationFlags::NON_UNIQUE
    } else {
        // `candela://` links (data/*.desktop) arrive here; for now they only
        // bring a window up.
        gio::ApplicationFlags::HANDLES_OPEN
    };
    // The X11 window class and the icon name follow the app id, so the desktop
    // entry (`StartupWMClass`, `Icon`) matches the windows.
    glib::set_prgname(Some(APP_ID));
    let application = adw::Application::builder()
        .application_id(APP_ID)
        .flags(flags)
        .build();
    let app = App(Rc::new(Inner {
        application: application.clone(),
        web: OnceCell::new(),
        server: RefCell::new(None),
        windows: RefCell::new(Vec::new()),
        connect: RefCell::new(None),
        smoke,
        smoke_message: Cell::new(false),
        exit: Cell::new(glib::ExitCode::SUCCESS),
    }));

    application.connect_startup(glib::clone!(
        #[strong]
        app,
        move |_| app.startup()
    ));
    application.connect_activate(glib::clone!(
        #[strong]
        app,
        move |_| app.activate()
    ));
    application.connect_open(glib::clone!(
        #[strong]
        app,
        move |_, _, _| app.activate()
    ));
    let code = application.run_with_args(args);
    if code != glib::ExitCode::SUCCESS {
        return code;
    }
    app.0.exit.get()
}

impl App {
    pub fn downgrade(&self) -> WeakApp {
        WeakApp(Rc::downgrade(&self.0))
    }

    pub fn application(&self) -> &adw::Application {
        &self.0.application
    }

    pub fn web(&self) -> Rc<Web> {
        self.0
            .web
            .get_or_init(|| Rc::new(Web::new(self.0.smoke)))
            .clone()
    }

    fn startup(&self) {
        // Installed by every package to share/icons/hicolor (data/icons).
        gtk::Window::set_default_icon_name(APP_ID);
        let web = self.web();
        let weak = self.downgrade();
        web.content
            .connect_script_message_received(Some(bridge::HANDLER), move |_, value| {
                if let (Some(app), Some(json)) = (weak.upgrade(), value.to_json(0)) {
                    app.message(&json);
                }
            });
        let weak = self.downgrade();
        web.session.connect_download_started(move |_, download| {
            if weak.upgrade().is_some() {
                save_download(download);
            }
        });

        let action = |name: &str, run: fn(&App)| {
            let weak = self.downgrade();
            gio::ActionEntry::builder(name)
                .activate(move |_: &adw::Application, _, _| {
                    if let Some(app) = weak.upgrade() {
                        run(&app);
                    }
                })
                .build()
        };
        self.0.application.add_action_entries([
            action("new-window", |app| app.open_window(None)),
            action("change-server", App::change_server),
            action("about", App::about),
            action("quit", |app| {
                for window in app.0.application.windows() {
                    window.close();
                }
            }),
        ]);

        if self.0.smoke {
            self.start_smoke();
        } else {
            *self.0.server.borrow_mut() = server::load(&config_dir());
        }
    }

    fn activate(&self) {
        if self.0.smoke {
            return;
        }
        if let Some(window) = self.0.windows.borrow().last() {
            window.window.present();
            return;
        }
        if let Some(connect) = self.0.connect.borrow().as_ref() {
            connect.present();
            return;
        }
        if self.0.server.borrow().is_some() {
            self.open_window(None);
        } else {
            self.change_server();
        }
    }

    /// A new window on `url`, or on the server's start page.
    pub fn open_window(&self, url: Option<Url>) {
        let Some(server) = self.0.server.borrow().clone() else {
            self.change_server();
            return;
        };
        let url = url.unwrap_or_else(|| server.clone());
        let window = BrowserWindow::new(self, &server, Load::Page(&url));
        self.track(window);
    }

    /// The window that answers `window.open` of `related`; returns its view.
    pub fn open_related(&self, related: &WebView) -> Option<WebView> {
        let server = self.0.server.borrow().clone()?;
        let window = BrowserWindow::new(self, &server, Load::Related(related));
        let view = window.view.clone();
        self.track(window);
        Some(view)
    }

    fn track(&self, window: Rc<BrowserWindow>) {
        let weak = self.downgrade();
        let closed = Rc::downgrade(&window);
        window.window.connect_close_request(move |_| {
            if let (Some(app), Some(closed)) = (weak.upgrade(), closed.upgrade()) {
                app.0
                    .windows
                    .borrow_mut()
                    .retain(|w| !Rc::ptr_eq(w, &closed));
            }
            glib::Propagation::Proceed
        });
        self.0.windows.borrow_mut().push(window);
    }

    /// Asks for the server (first start, or the menu). A new server closes the
    /// windows of the old one.
    fn change_server(&self) {
        if let Some(connect) = self.0.connect.borrow().as_ref() {
            connect.present();
            return;
        }
        let current = self.0.server.borrow().clone();
        let weak = self.downgrade();
        let dialog = connect::show(
            &self.0.application,
            current.as_ref(),
            current.is_some(),
            move |picked| {
                let Some(app) = weak.upgrade() else { return };
                app.0.connect.borrow_mut().take();
                // Closed without one: the app ends if nothing else is open.
                let Some(picked) = picked else { return };
                if let Err(error) = server::save(&config_dir(), &picked) {
                    eprintln!("candela: could not save the server: {error}");
                }
                let changed = app.0.server.borrow().as_ref() != Some(&picked);
                *app.0.server.borrow_mut() = Some(picked);
                if changed {
                    let old: Vec<_> = app.0.windows.borrow_mut().drain(..).collect();
                    for window in old {
                        window.window.close();
                    }
                }
                if app.0.windows.borrow().is_empty() {
                    app.open_window(None);
                }
            },
        );
        *self.0.connect.borrow_mut() = Some(dialog);
    }

    fn about(&self) {
        let about = adw::AboutDialog::builder()
            .application_name("Candela")
            .application_icon(APP_ID)
            .version(web::VERSION)
            .developer_name("LofisMusk")
            .copyright("© 2026 LofisMusk")
            .website("https://github.com/LofisMusk/candela")
            .issue_url("https://github.com/LofisMusk/candela/issues")
            .license_type(gtk::License::Custom)
            .license("PolyForm Noncommercial License 1.0.0")
            .build();
        if let Some(server) = self.0.server.borrow().as_ref() {
            about.set_comments(&format!("Connected to {}", server::display(server)));
        }
        about.present(self.0.application.active_window().as_ref());
    }

    /// A message of `candelaShell.post`.
    fn message(&self, json: &str) {
        let Some(server) = self.0.server.borrow().clone() else {
            return;
        };
        match bridge::read(json, &self.web().token, &server) {
            Some(bridge::Request::OpenWindow(url)) => {
                if !self.0.smoke {
                    self.open_window(Some(url));
                }
            }
            Some(bridge::Request::Unknown(_)) => self.0.smoke_message.set(true),
            None => {}
        }
    }

    /// `--smoke`: loads a page with the bridge in a window, checks that the
    /// bridge is there and answers, prints what the web view can do and quits.
    fn start_smoke(&self) {
        let Some(server) = server::parse(server::DEFAULT_SERVER) else {
            self.0.exit.set(glib::ExitCode::FAILURE);
            return;
        };
        *self.0.server.borrow_mut() = Some(server.clone());
        let web = self.web();
        println!(
            "WebKitGTK {}.{}.{}, WebGPU feature {}",
            webkit::functions::major_version(),
            webkit::functions::minor_version(),
            webkit::functions::micro_version(),
            if web.webgpu { "on" } else { "not found" },
        );
        let window = BrowserWindow::new(self, &server, Load::Html(SMOKE_PAGE));
        let weak = self.downgrade();
        window.view.connect_load_changed(move |view, event| {
            if event != webkit::LoadEvent::Finished {
                return;
            }
            let Some(app) = weak.upgrade() else { return };
            let view = view.clone();
            glib::spawn_future_local(async move {
                let result = view
                    .evaluate_javascript_future(SMOKE_SCRIPT, None, None)
                    .await;
                // Script messages arrive on their own; give them a moment.
                glib::timeout_future(Duration::from_millis(500)).await;
                let ok = match result {
                    Ok(value) => {
                        let text = value.to_str();
                        println!("page: {text}");
                        let shell: serde_json::Value =
                            serde_json::from_str(&text).unwrap_or_default();
                        shell["platform"] == "linux"
                            && shell["version"] == 1
                            && shell["frozen"] == true
                    }
                    Err(error) => {
                        println!("page: {error}");
                        false
                    }
                };
                let message = app.0.smoke_message.get();
                println!("bridge message received: {message}");
                let passed = ok && message;
                println!("smoke test {}", if passed { "passed" } else { "failed" });
                app.0.exit.set(if passed {
                    glib::ExitCode::SUCCESS
                } else {
                    glib::ExitCode::FAILURE
                });
                app.0.application.quit();
            });
        });
        // Fails rather than hangs when the page never loads.
        let weak = self.downgrade();
        glib::timeout_add_local_once(Duration::from_secs(60), move || {
            if let Some(app) = weak.upgrade() {
                println!("smoke test failed: the page did not load in 60 s");
                app.0.exit.set(glib::ExitCode::FAILURE);
                app.0.application.quit();
            }
        });
        self.track(window);
    }
}

impl WeakApp {
    pub fn upgrade(&self) -> Option<App> {
        self.0.upgrade().map(App)
    }
}

/// `~/.config/candela`.
fn config_dir() -> PathBuf {
    glib::user_config_dir().join("candela")
}

/// Asks where to save a download (screenshots, exports) in the window of its
/// page; cancelling the dialog cancels the download.
fn save_download(download: &Download) {
    download.connect_decide_destination(|download, suggested| {
        let parent = download
            .web_view()
            .and_then(|view| view.root())
            .and_then(|root| root.downcast::<gtk::Window>().ok());
        let dialog = gtk::FileDialog::new();
        dialog.set_initial_name(Some(suggested));
        let download = download.clone();
        glib::spawn_future_local(async move {
            match dialog.save_future(parent.as_ref()).await {
                Ok(file) => match file.path() {
                    Some(path) => {
                        // The dialog already asked whether to replace it.
                        download.set_allow_overwrite(true);
                        download.set_destination(&path.to_string_lossy());
                    }
                    None => download.cancel(),
                },
                Err(_) => download.cancel(),
            }
        });
        true
    });
    download.connect_failed(|download, error| {
        if error.matches(DownloadError::CancelledByUser) {
            return;
        }
        let parent = download.web_view().map(|view| view.upcast::<gtk::Widget>());
        let alert = adw::AlertDialog::new(Some("Download failed"), Some(error.message()));
        alert.add_response("close", "Close");
        alert.present(parent.as_ref());
    });
}
