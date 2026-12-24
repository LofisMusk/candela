//! The main window: the chart with its toolbars and the panel at the right.
//!
//! Everything a button, a menu or a key does is an action of the window (`win.…`), and the
//! state of the action is what buttons show. The chart stays the owner of what it changes
//! itself (tool, hidden drawings, price scale): [`Shell::follow_chart`] copies it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use adw::prelude::*;
use candela_chart::drawings::{Drawing, DrawingChanges, MagnetMode};
use candela_chart::{Chart, Key, Modifiers, PriceScaleMode, SymInfo, ToolKind};
use candela_client::{
    Client, ConnectionState, DocumentEvent, Realtime, SessionEvent, SessionEvents, SymbolInfo,
    SyncStatus, User, WatchlistEntry,
};
use candela_model::{Instrument, InstrumentKind, Symbol, Timeframe};
use gtk::glib::variant::{ToVariant, Variant};
use gtk::{gdk, gio, glib};

use crate::account::Account;
use crate::chart_view::{ChartView, SharedChart};
use crate::documents::{ChartContent, Documents, Volume};
use crate::drawing_bar::DrawingBar;
use crate::header::Header;
use crate::live::{ChartFeed, Market, Quotes, Status};
use crate::panel::Panel;
use crate::settings::{self, Settings};
use crate::task::Task;
use crate::watchlist::{Quote, Watchlist};
use crate::{dialogs, format, input, keyring, sample, search, shortcuts, style, tools, widgets};

/// Generated bars per symbol and timeframe.
const BARS: usize = 5_000;
/// The longest wait for the client when the window closes.
const QUIT: Duration = Duration::from_secs(3);
/// The longest wait for the server to take the last changes, when the window closes and before
/// signing out. What it did not take stays on this computer.
const LAST_CHANGES: Duration = Duration::from_secs(2);
const SIGN_OUT: Duration = Duration::from_secs(5);
/// Changes made elsewhere show once the user left the app alone for this long, as in the web app.
const CHART_QUIET: Duration = Duration::from_secs(3);
const WATCHLIST_QUIET: Duration = Duration::from_millis(500);
/// How long the drawings of a symbol may take to arrive after it was opened. They do not wait
/// for a quiet user: nothing changes under their hands, it was not there yet.
const ARRIVING: Duration = Duration::from_secs(5);
/// How often it is checked whether the user has stopped.
const POLL: Duration = Duration::from_millis(300);
/// Below this width the timeframes are in a menu and the panel is above the chart.
const NARROW: f64 = 860.0;
/// More frames than a change of the layout takes.
const LAYOUT_FRAMES: u32 = 30;

/// Where bars, prices and symbols come from.
enum Data {
    /// Nobody is signed in.
    None,
    /// Generated ones (`--demo`).
    Sample(Vec<Instrument>),
    Server(Box<Server>),
}

struct Server {
    market: Market,
    chart: ChartFeed,
    quotes: Quotes,
    documents: Rc<Documents>,
    /// Follow the session, the connection and the documents.
    _tasks: [Task; 4],
}

pub struct Shell {
    pub window: adw::ApplicationWindow,
    pub chart: SharedChart,
    pub view: ChartView,
    header: Header,
    drawing_bar: DrawingBar,
    panel: Panel,
    watchlist: Watchlist,
    /// The interval being typed, over the chart.
    typing: gtk::Label,
    typed: RefCell<String>,
    settings: RefCell<Settings>,
    file: PathBuf,
    /// The sign-in page or the chart.
    pages: gtk::Stack,
    toasts: adw::ToastOverlay,
    pub account: Rc<Account>,
    /// Left below the chart: whether the prices are live.
    state: gtk::Label,
    status: RefCell<Status>,
    offline: Cell<bool>,
    data: RefCell<Data>,
    entries: RefCell<Vec<WatchlistEntry>>,
    /// What is on the chart.
    content: RefCell<ChartContent>,
    user: UserActivity,
    /// Without an account: the drawings of the symbols that are not on the chart.
    drawings: RefCell<HashMap<Symbol, Vec<Drawing>>>,
    /// Follows the drawings on the chart.
    drawings_task: RefCell<Option<Task>>,
    this: Weak<Self>,
    narrow: Cell<bool>,
}

/// Whether the user is in the middle of something.
#[derive(Default)]
struct UserActivity {
    /// Of the mouse, the keyboard or a finger.
    last: Cell<Option<Instant>>,
    pressed: Cell<bool>,
}

fn on_off(on: bool) -> Variant {
    on.to_variant()
}

/// What scripts see as `syminfo.*`.
fn sym_info(i: &Instrument) -> SymInfo {
    let kind = match i.kind {
        InstrumentKind::Stock => "stock",
        InstrumentKind::Fund => "fund",
        InstrumentKind::Index => "index",
        InstrumentKind::Futures => "futures",
        InstrumentKind::Forex => "forex",
        InstrumentKind::Crypto | InstrumentKind::Perpetual => "crypto",
        InstrumentKind::Other => "other",
    };
    SymInfo {
        ticker: i.symbol.ticker().to_owned(),
        prefix: i.exchange.clone(),
        description: i.name.clone(),
        currency: i.currency.clone(),
        basecurrency: i.base_currency.clone().unwrap_or_default(),
        kind: kind.to_owned(),
        mintick: i.tick_size,
        pointvalue: 1.0,
        timezone: i.timezone.name().to_owned(),
        session: i.session.to_string(),
    }
}

fn magnet(id: &str) -> MagnetMode {
    match id {
        "weak" => MagnetMode::Weak,
        "strong" => MagnetMode::Strong,
        _ => MagnetMode::Off,
    }
}

/// `state` at the left, `%`, `log` and `auto` at the right.
fn chart_bar(state: &gtk::Label) -> gtk::Box {
    let bar = gtk::Box::builder()
        .css_classes(["chart-bar"])
        .halign(gtk::Align::Fill)
        .build();
    bar.append(state);
    for (action, label, tip) in [
        ("win.scale-percent", "%", "Percent scale (Alt+P)"),
        ("win.scale-log", "log", "Logarithmic scale (Alt+L)"),
        (
            "win.scale-auto",
            "auto",
            "Fit the prices to the visible bars",
        ),
    ] {
        let button = gtk::ToggleButton::builder()
            .action_name(action)
            .label(label)
            .css_classes(["tool"])
            .valign(gtk::Align::Center)
            .focus_on_click(false)
            .build();
        widgets::describe(&button, tip);
        bar.append(&button);
    }
    bar
}

impl Shell {
    /// The window; the caller presents it. `demo`: with generated bars and without a server.
    pub fn new(app: &adw::Application, demo: bool) -> Rc<Self> {
        let file = settings::file();
        let settings = Settings::load(&file);
        let data = if demo {
            Data::Sample(sample::instruments())
        } else {
            Data::None
        };
        let mut entries = Vec::new();
        let mut first = ChartContent::default();
        if let Data::Sample(all) = &data {
            entries.extend(all.iter().map(|i| WatchlistEntry::Symbol {
                symbol: i.symbol.clone(),
            }));
            first.symbol = all[0].symbol.clone();
        }

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Candela")
            .default_width(settings.width)
            .default_height(settings.height)
            .maximized(settings.maximized)
            .width_request(360)
            .height_request(294)
            .build();
        let mut chart = Chart::new(800.0, 600.0, 1.0);
        // The ids of new drawings must not be those of another device.
        let random = glib::uuid_string_random();
        chart.set_drawing_id_prefix(format!("{}-", random.get(..8).unwrap_or(&random)));
        let chart = Rc::new(RefCell::new(chart));
        let view = ChartView::new(chart.clone());
        let typing = gtk::Label::builder()
            .css_classes(["interval-input"])
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Start)
            .visible(false)
            .can_target(false)
            .build();
        let stack = gtk::Overlay::builder().child(&view).build();
        stack.add_overlay(&typing);
        let header = Header::new();
        let drawing_bar = DrawingBar::new();
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.append(&stack);
        let state = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["secondary"])
            .build();
        column.append(&chart_bar(&state));
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        content.append(&drawing_bar.root);
        content.append(&column);

        let shell = Rc::new_cyclic(|this: &Weak<Self>| {
            let (open, remove, resize) = (this.clone(), this.clone(), this.clone());
            let watchlist = Watchlist::new(
                move |symbol| {
                    if let Some(shell) = open.upgrade() {
                        shell.show(symbol);
                    }
                },
                move |symbol| {
                    if let Some(shell) = remove.upgrade() {
                        shell.edit_watchlist(|all| all.retain(|e| symbol_of(e) != Some(&symbol)));
                    }
                },
            );
            let panel = Panel::new(
                &content,
                &watchlist.root,
                settings.panel_width,
                move |width| {
                    if let Some(shell) = resize.upgrade() {
                        shell.remember(|s| s.panel_width = width);
                    }
                },
            );
            let ready = this.clone();
            let account = Account::new(move |client, user, events, documents| {
                if let Some(shell) = ready.upgrade() {
                    shell.enter(client, &user, events, documents);
                }
            });
            Self {
                window,
                pages: gtk::Stack::new(),
                toasts: adw::ToastOverlay::new(),
                account,
                state,
                status: RefCell::new(Status::Loading),
                offline: Cell::default(),
                data: RefCell::new(data),
                chart,
                view,
                header,
                drawing_bar,
                panel,
                watchlist,
                typing,
                typed: RefCell::default(),
                settings: RefCell::new(settings),
                file,
                entries: RefCell::new(entries),
                content: RefCell::new(first),
                user: UserActivity::default(),
                drawings: RefCell::default(),
                drawings_task: RefCell::default(),
                this: this.clone(),
                narrow: Cell::new(false),
            }
        });
        shell.panel.split.set_hexpand(true);
        let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        body.append(&shell.panel.split);
        body.append(&shell.panel.rail);
        let frame = adw::ToolbarView::builder().content(&body).build();
        frame.add_top_bar(&shell.header.bar);
        shell.toasts.set_child(Some(&frame));
        shell.pages.add_named(&shell.account.root, Some("account"));
        shell.pages.add_named(&shell.toasts, Some("chart"));
        shell.window.set_content(Some(&shell.pages));

        shell.add_actions(app);
        shell.add_keys();
        shell.add_breakpoint();
        shell.follow_theme();
        let this = Rc::downgrade(&shell);
        shell.view.connect_changed(move || {
            if let Some(shell) = this.upgrade() {
                shell.follow_chart();
            }
        });
        shell.close_cleanly();
        shell.wake_on_return();
        shell.follow_user();
        if demo {
            shell.header.show_user("Generated data, no server");
            shell.show_chart();
        } else {
            let server = shell.settings.borrow().server.clone();
            shell.account.start(&server);
        }
        shell
    }

    /// The window keeps the shell alive. When it closes, the client gets a moment to finish.
    fn close_cleanly(self: &Rc<Self>) {
        let kept = RefCell::new(Some(self.clone()));
        self.window.connect_close_request(move |window| {
            let Some(shell) = kept.take() else {
                // Closing already.
                return glib::Propagation::Stop;
            };
            shell.remember(|s| {
                s.maximized = window.is_maximized();
                if !s.maximized && !window.is_fullscreen() {
                    (s.width, s.height) = window.default_size();
                }
            });
            // Also while it still connects: the server may have replaced the token already.
            let Some(client) = shell.account.client_in_use() else {
                return glib::Propagation::Proceed;
            };
            if shell.account.is_waiting() {
                // The next start looks for the session there.
                shell.remember(|s| s.server = client.server().as_str().to_owned());
            }
            window.set_visible(false);
            let window = window.clone();
            let documents = shell.documents().filter(|_| !shell.offline.get());
            glib::spawn_future_local(async move {
                // So that other devices have them now, not after the next start here.
                if let Some(documents) = documents {
                    let _ = glib::future_with_timeout(LAST_CHANGES, documents.flush()).await;
                }
                let finish = async {
                    client.shut_down().await;
                    // A token that is just being stored must not be lost.
                    let _ = gio::spawn_blocking(keyring::settle).await;
                };
                let _ = glib::future_with_timeout(QUIT, finish).await;
                window.destroy();
            });
            glib::Propagation::Stop
        });
    }

    /// The connection may have died while the computer slept or the network changed.
    fn wake_on_return(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        let wake = move || {
            if let Some(client) = this.upgrade().and_then(|s| s.client()) {
                client.stream().wake();
            }
        };
        let on_focus = wake.clone();
        self.window.connect_is_active_notify(move |window| {
            if window.is_active() {
                on_focus();
            }
        });
        gio::NetworkMonitor::default().connect_network_changed(move |_, available| {
            if available {
                wake();
            }
        });
    }

    fn client(&self) -> Option<Client> {
        match &*self.data.borrow() {
            Data::Server(server) => Some(server.market.client.clone()),
            _ => None,
        }
    }

    fn documents(&self) -> Option<Rc<Documents>> {
        match &*self.data.borrow() {
            Data::Server(server) => Some(server.documents.clone()),
            _ => None,
        }
    }

    /// Someone signed in.
    fn enter(
        self: &Rc<Self>,
        client: Client,
        user: &User,
        events: SessionEvents,
        documents: Documents,
    ) {
        self.remember(|s| s.server = client.server().as_str().to_owned());
        self.header
            .show_user(&format!("{} on {}", user.username, client.server().label()));
        let market = Market::new(client.clone());

        let this = Rc::downgrade(self);
        let session = Task::spawn(async move {
            while let (Some(event), Some(shell)) = (events.next().await, this.upgrade()) {
                match event {
                    SessionEvent::SignedOut { expired } => {
                        let sent = match shell.documents() {
                            Some(documents) => {
                                let flush = documents.flush();
                                glib::future_with_timeout(LAST_CHANGES, flush).await == Ok(true)
                            }
                            None => true,
                        };
                        // Not from inside of the task this ends.
                        glib::idle_add_local_once(move || shell.leave(expired, !sent));
                        return;
                    }
                    SessionEvent::NotSaved { message } => {
                        eprintln!("session not saved: {message}");
                        let toast = adw::Toast::builder()
                            .title(format!(
                                "You will have to sign in again next time. {message}"
                            ))
                            .use_markup(false)
                            .timeout(10);
                        shell.toasts.add_toast(toast.build());
                    }
                    _ => {}
                }
            }
        });
        let states = client.stream().state_events();
        let this = Rc::downgrade(self);
        let connection = Task::spawn(async move {
            while let (Some(state), Some(shell)) = (states.next().await, this.upgrade()) {
                match state {
                    ConnectionState::Offline => shell.offline.set(true),
                    ConnectionState::Live => shell.offline.set(false),
                    _ => {}
                }
                shell.show_status();
            }
        });

        let (describing, reporting, quoting) = (
            Rc::downgrade(self),
            Rc::downgrade(self),
            Rc::downgrade(self),
        );
        let chart = ChartFeed::new(
            market.clone(),
            self.chart.clone(),
            self.view.clone(),
            move |info| {
                if let Some(shell) = describing.upgrade() {
                    shell.describe(info);
                }
            },
            move |status| {
                if let Some(shell) = reporting.upgrade() {
                    shell.status.replace(status);
                    shell.show_status();
                }
            },
        );
        let quotes = Quotes::new(market.clone(), move |symbol, quote| {
            if let Some(shell) = quoting.upgrade() {
                shell.watchlist.set_quote(symbol, quote);
            }
        });
        let documents = Rc::new(documents);
        let (changed, shown) = (documents.clone(), documents.clone());
        let layout = Task::spawn(follow_document(
            Rc::downgrade(self),
            || CHART_QUIET,
            async move || changed.layout.next().await,
            move |shell| shell.show_content(shown.chart(), false),
        ));
        let (changed, shown) = (documents.clone(), documents.clone());
        let list = Task::spawn(follow_document(
            Rc::downgrade(self),
            || WATCHLIST_QUIET,
            async move || changed.watchlist.next().await,
            move |shell| {
                shell.entries.replace(shown.watchlist.entries());
                shell.show_watchlist();
            },
        ));
        self.offline.set(false);
        self.entries.replace(documents.watchlist.entries());
        self.content.replace(documents.chart());
        self.data.replace(Data::Server(Box::new(Server {
            market,
            chart,
            quotes,
            documents,
            _tasks: [session, connection, layout, list],
        })));
        self.show_chart();
    }

    /// The session is over: nothing of the user stays on the screen.
    /// `unsent`: the server does not have all changes.
    fn leave(&self, expired: bool, unsent: bool) {
        self.drawings_task.take();
        self.data.replace(Data::None);
        if let Some(dialog) = self.window.visible_dialog() {
            dialog.force_close();
        }
        let mut chart = self.chart.borrow_mut();
        chart.set_drawings(Vec::new());
        chart.set_bars(Vec::new());
        drop(chart);
        self.entries.take();
        self.content.take();
        self.watchlist.set_entries(&[]);
        self.enable("sign-out", false);
        self.show_title();
        self.pages.set_visible_child_name("account");
        self.account.show_form(match (expired, unsent) {
            (false, _) => "",
            (true, false) => "Your session has ended. Sign in again.",
            (true, true) => {
                "Your session has ended. Your last changes are on this computer only; they are \
                 sent when you sign in again."
            }
        });
    }

    fn show_chart(&self) {
        self.pages.set_visible_child_name("chart");
        self.enable("sign-out", self.client().is_some());
        self.show_watchlist();
        let content = self.content.borrow().clone();
        self.show_content(content, true);
        self.view.grab_focus();
    }

    /// Tells scripts and the price scale about the symbol, before its bars.
    fn describe(&self, info: &SymbolInfo) {
        if info.symbol != self.symbol() {
            return;
        }
        self.set_instrument(&info.instrument);
        self.show_title();
    }

    fn set_instrument(&self, instrument: &Instrument) {
        let mut chart = self.chart.borrow_mut();
        let decimals = format::decimals_for_tick(instrument.tick_size);
        chart.set_price_precision(Some(decimals as u32));
        chart.set_script_context(sym_info(instrument), self.timeframe().to_string());
    }

    fn show_status(&self) {
        let text = match &*self.status.borrow() {
            Status::Failed(message) => message.clone(),
            _ if self.offline.get() => "Offline, connecting again…".to_owned(),
            Status::Loading => "Loading…".to_owned(),
            Status::Reconnecting => "The server lost the market data, connecting again…".to_owned(),
            Status::Live(Realtime::Live) => "Live".to_owned(),
            Status::Live(Realtime::Delayed { minutes }) => format!("Delayed {minutes} min"),
        };
        let Some(problem) = self.documents().and_then(|d| d.problem()) else {
            self.state.set_label(&text);
            self.state.set_tooltip_text(Some(&text));
            return;
        };
        // First, since the line can be too short for both.
        self.state.set_label(&format!("{} · {text}", problem.text));
        let all = [problem.text, problem.reason, text];
        let all: Vec<_> = all.into_iter().filter(|t| !t.is_empty()).collect();
        self.state.set_tooltip_text(Some(&all.join("\n")));
    }

    /// Changes the settings and writes them.
    fn remember(&self, change: impl FnOnce(&mut Settings)) {
        let mut settings = self.settings.borrow_mut();
        let before = settings.clone();
        change(&mut settings);
        if *settings != before {
            settings.save(&self.file);
        }
    }

    fn instrument(&self, symbol: &Symbol) -> Option<Instrument> {
        match &*self.data.borrow() {
            Data::None => None,
            Data::Sample(all) => all.iter().find(|i| i.symbol == *symbol).cloned(),
            Data::Server(server) => server.market.known(symbol).map(|i| i.instrument),
        }
    }

    fn symbol(&self) -> Symbol {
        self.content.borrow().symbol.clone()
    }

    fn timeframe(&self) -> Timeframe {
        self.content.borrow().timeframe
    }

    /// Shows another symbol.
    fn show(&self, symbol: Symbol) {
        self.edit_content(|c| c.symbol = symbol);
    }

    /// The user changed something about the chart.
    fn edit_content(&self, change: impl FnOnce(&mut ChartContent)) {
        let before = self.content.borrow().clone();
        let mut after = before.clone();
        change(&mut after);
        if after == before {
            return;
        }
        if let Some(documents) = self.documents() {
            documents.save_chart(&before, &after);
        }
        self.show_content(after, false);
    }

    /// Puts `new` on the chart: what differs from now, or `all` of it.
    fn show_content(&self, new: ChartContent, all: bool) {
        let old = self.content.replace(new.clone());
        if all || new.symbol != old.symbol {
            self.switch_drawings(&old.symbol, &new.symbol);
        }
        let mut chart = self.chart.borrow_mut();
        if all || new.chart_type() != old.chart_type() {
            chart.set_chart_type(new.chart_type());
        }
        if all || new.appearance != old.appearance {
            chart.set_appearance(new.appearance);
        }
        if all || new.volume != old.volume {
            chart.set_volume_listed(new.volume != Volume::Removed);
            chart.set_volume_visible(new.volume == Volume::Shown);
        }
        // Only a change: the chart can be ahead by what the user did since the last frame.
        if all || new.scale != old.scale {
            chart.set_price_scale_mode(new.scale);
        }
        if all || new.inverted != old.inverted {
            chart.set_inverted(new.inverted);
        }
        drop(chart);
        self.set_state("timeframe", new.timeframe.to_string().to_variant());
        self.set_state("chart-type", new.type_id.to_variant());
        self.header.show_chart_type(tools::chart_type(new.type_id));
        if all || new.symbol != old.symbol || new.timeframe != old.timeframe {
            self.load();
        } else {
            self.show_title();
            self.view.update();
        }
    }

    /// Puts the drawings of another symbol on the chart.
    fn switch_drawings(&self, old: &Symbol, new: &Symbol) {
        let Some(documents) = self.documents() else {
            let mut chart = self.chart.borrow_mut();
            let mut kept = self.drawings.borrow_mut();
            kept.insert(old.clone(), chart.drawings().to_vec());
            chart.set_drawings(kept.remove(new).unwrap_or_default());
            return;
        };
        // What was drawn a moment ago still belongs to the last symbol.
        let changes = self.chart.borrow_mut().take_drawing_changes();
        self.save_changed_drawings(&changes);
        let shell = self.this.clone();
        let document = documents.open_drawings(new.clone(), |left| {
            Task::spawn(async move {
                while left.status() != SyncStatus::Saved && left.next().await.is_some() {
                    let Some(shell) = shell.upgrade() else { return };
                    shell.show_status();
                }
            })
        });
        let drawings = documents.read_drawings();
        self.chart.borrow_mut().set_drawings(drawings);
        let opened = Instant::now();
        self.drawings_task.replace(Some(Task::spawn(follow_document(
            self.this.clone(),
            move || {
                if opened.elapsed() < ARRIVING {
                    Duration::ZERO
                } else {
                    CHART_QUIET
                }
            },
            async move || document.next().await,
            Self::show_drawings,
        ))));
        self.show_status();
    }

    /// Shows the drawings as they are now, after a change made elsewhere.
    fn show_drawings(&self) {
        let Some(documents) = self.documents() else {
            return;
        };
        let new = documents.read_drawings();
        let mut chart = self.chart.borrow_mut();
        // Often only the server's way to write what the user drew here.
        if new == chart.drawings() {
            return;
        }
        let selected = chart.selected_drawing().map(str::to_owned);
        chart.set_drawings(new);
        chart.select_drawing(selected.as_deref());
        drop(chart);
        self.view.update();
    }

    fn save_drawings(&self) {
        if let Some(documents) = self.documents() {
            documents.save_drawings(self.chart.borrow().drawings());
        }
    }

    fn save_changed_drawings(&self, changes: &DrawingChanges) {
        let lists = [&changes.created, &changes.updated, &changes.removed];
        if lists.iter().any(|ids| !ids.is_empty()) {
            self.save_drawings();
        }
    }

    /// Shows the next symbol of the watchlist, or the one before.
    fn step_symbol(&self, back: bool) {
        let next = {
            let (symbols, symbol) = (self.symbols(), self.symbol());
            let n = symbols.len();
            let at = symbols.iter().position(|s| *s == symbol);
            let i = match (at, back) {
                (_, _) if n == 0 => return,
                (Some(i), false) => (i + 1) % n,
                (Some(i), true) => (i + n - 1) % n,
                (None, _) => 0,
            };
            symbols[i].clone()
        };
        self.show(next);
    }

    /// Puts the bars of the current symbol and timeframe on the chart.
    fn load(&self) {
        let (symbol, tf) = (self.symbol(), self.timeframe());
        if let Some(instrument) = self.instrument(&symbol) {
            self.set_instrument(&instrument);
        }
        match &*self.data.borrow() {
            Data::None => {}
            Data::Sample(_) => {
                let bars = sample::bars(&symbol, tf, BARS);
                self.chart.borrow_mut().set_bars(bars);
            }
            Data::Server(server) => server.chart.open(symbol.clone(), tf),
        }
        self.show_title();
        self.header.show_symbol(symbol.ticker());
        self.header.show_timeframe(tf, self.narrow.get());
        self.watchlist.select(&symbol);
        self.view.update();
    }

    fn show_title(&self) {
        let content = self.content.borrow();
        let symbol = &content.symbol;
        let info = tools::chart_type(content.type_id);
        let exchange = self.instrument(symbol).map(|i| i.exchange);
        // Like the web app: candles go without saying.
        let chart_type = (info.id != "candles").then_some(info.label);
        let title = format::title(
            symbol,
            content.timeframe,
            chart_type,
            &exchange.unwrap_or_default(),
        );
        // Before someone signed in there is nothing to name.
        let signed_out = matches!(*self.data.borrow(), Data::None);
        self.window.set_title(Some(&if signed_out {
            "Candela".to_owned()
        } else {
            format!("{title} · Candela")
        }));
        self.chart.borrow_mut().set_title(title);
    }

    /// The symbols of the watchlist, in order.
    fn symbols(&self) -> Vec<Symbol> {
        let entries = self.entries.borrow();
        entries.iter().filter_map(symbol_of).cloned().collect()
    }

    fn show_watchlist(&self) {
        let symbols = self.symbols();
        self.watchlist.set_entries(&self.entries.borrow());
        self.watchlist.select(&self.symbol());
        match &*self.data.borrow() {
            Data::None => {}
            Data::Sample(all) => {
                for i in all {
                    let days = sample::bars(&i.symbol, Timeframe::Days(1), 2);
                    if let Some(quote) = Quote::from_daily(&days, i.tick_size) {
                        self.watchlist.set_quote(&i.symbol, quote);
                    }
                }
            }
            Data::Server(server) => server.quotes.watch(&symbols),
        }
    }

    /// Adds a symbol to the watchlist or takes one off.
    fn edit_watchlist(&self, change: impl FnOnce(&mut Vec<WatchlistEntry>)) {
        change(&mut self.entries.borrow_mut());
        if let Some(documents) = self.documents() {
            documents.watchlist.edit(self.entries.borrow().clone());
        }
        self.show_watchlist();
    }

    /// Opens the panel, or closes it with an empty name. In a narrow window it covers the
    /// chart, so it does not come back at the next start.
    fn set_panel(&self, name: &str) {
        self.set_state("panel", name.to_variant());
        self.panel.split.set_show_sidebar(!name.is_empty());
        if !self.narrow.get() {
            self.remember(|s| s.panel = name.to_owned());
        }
    }

    fn set_magnet(&self, id: &str) {
        self.chart.borrow_mut().set_magnet(magnet(id));
        self.set_state("magnet", id.to_variant());
        self.set_state("magnet-on", on_off(id != "off"));
        self.remember(|s| s.magnet = id.to_owned());
    }

    /// Opens the symbol search; the result goes on the chart or into the watchlist.
    fn search(self: &Rc<Self>, query: &str, add: bool) {
        let this = Rc::downgrade(self);
        let find: search::Find = match &*self.data.borrow() {
            Data::None => return,
            Data::Sample(all) => {
                let all = all.clone();
                Box::new(move |query| {
                    Box::pin(std::future::ready(Ok(search::matching(
                        all.clone(),
                        &query,
                    ))))
                })
            }
            Data::Server(server) => {
                let client = server.market.client.clone();
                Box::new(move |query| Box::pin(ask(client.clone(), query)))
            }
        };
        let title = if add { "Add symbol" } else { "Symbol search" };
        search::open(&self.window, title, query, find, move |symbol| {
            let Some(shell) = this.upgrade() else { return };
            if !add {
                shell.show(symbol);
                return;
            }
            shell.edit_watchlist(|all| {
                if !all.iter().any(|e| symbol_of(e) == Some(&symbol)) {
                    all.push(WatchlistEntry::Symbol { symbol });
                }
            });
        });
    }

    /// Takes over what the chart changed itself: tools, hidden drawings, the price scale.
    fn follow_chart(self: &Rc<Self>) {
        let mut chart = self.chart.borrow_mut();
        let changes = chart.take_drawing_changes();
        let scale = chart.take_price_scale_change();
        if let Some(before) = chart.take_history_request() {
            match &*self.data.borrow() {
                Data::Server(server) => server.chart.load_before(before),
                // Generated bars have a beginning.
                _ => {
                    chart.prepend_bars(Vec::new());
                }
            }
        }
        let (tool, hidden) = (chart.drawing_tool(), chart.drawings_hidden());
        let zoomed = chart.can_zoom_back();
        let note = changes.created.iter().find_map(|id| {
            let text = &chart.drawing(id)?.style.text;
            (!text.is_empty()).then(|| (id.clone(), text.clone()))
        });
        drop(chart);

        self.save_changed_drawings(&changes);
        self.drawing_bar.zoom_out.set_visible(zoomed);
        if changes.tool {
            self.show_tool(tool);
        }
        if changes.hidden {
            self.set_state("hide", on_off(hidden));
        }
        if let Some(scale) = scale {
            let is = |mode| on_off(scale.mode == mode);
            self.set_state("scale-percent", is(PriceScaleMode::Percentage));
            self.set_state("scale-log", is(PriceScaleMode::Logarithmic));
            self.set_state("scale-auto", on_off(scale.auto_scale));
            self.edit_content(|c| (c.scale, c.inverted) = (scale.mode, scale.inverted));
        }
        if let Some((id, text)) = note {
            let this = Rc::downgrade(self);
            dialogs::edit_text(&self.window, &text, move |text| {
                if let Some(shell) = this.upgrade() {
                    shell.set_text(&id, text);
                }
            });
        }
    }

    fn set_text(&self, id: &str, text: String) {
        let mut chart = self.chart.borrow_mut();
        if let Some(mut drawing) = chart.drawing(id).cloned() {
            drawing.style.text = text;
            if let Err(e) = chart.update_drawing(id, drawing) {
                eprintln!("drawing: {e}");
            }
        }
        drop(chart);
        self.save_drawings();
        self.view.update();
    }

    fn show_tool(&self, tool: Option<ToolKind>) {
        let id = tool.map_or("cursor", ToolKind::as_str);
        self.set_state("tool", id.to_variant());
        self.drawing_bar.remember(tool);
    }

    fn set_state(&self, action: &str, state: Variant) {
        if let Some(action) = self.window.lookup_action(action)
            && let Ok(action) = action.downcast::<gio::SimpleAction>()
        {
            action.set_state(&state);
        }
    }

    fn enable(&self, action: &str, enabled: bool) {
        if let Some(action) = self.window.lookup_action(action)
            && let Ok(action) = action.downcast::<gio::SimpleAction>()
        {
            action.set_enabled(enabled);
        }
    }

    /// An action without a state.
    fn on(self: &Rc<Self>, name: &str, f: impl Fn(&Rc<Self>) + 'static) {
        let action = gio::SimpleAction::new(name, None);
        let this = Rc::downgrade(self);
        action.connect_activate(move |_, _| {
            if let Some(shell) = this.upgrade() {
                f(&shell);
            }
        });
        self.window.add_action(&action);
    }

    /// An action that is on or off. `f` gets what it should become.
    fn on_switch(self: &Rc<Self>, name: &str, state: bool, f: impl Fn(&Rc<Self>, bool) + 'static) {
        let action = gio::SimpleAction::new_stateful(name, None, &on_off(state));
        let this = Rc::downgrade(self);
        action.connect_activate(move |action, _| {
            let on = action
                .state()
                .and_then(|s| s.get::<bool>())
                .unwrap_or(false);
            if let Some(shell) = this.upgrade() {
                f(&shell, !on);
            }
        });
        self.window.add_action(&action);
    }

    /// An action with one of several names as its state.
    fn on_choice(self: &Rc<Self>, name: &str, state: &str, f: impl Fn(&Rc<Self>, &str) + 'static) {
        let action = gio::SimpleAction::new_stateful(
            name,
            Some(glib::VariantTy::STRING),
            &state.to_variant(),
        );
        let this = Rc::downgrade(self);
        action.connect_activate(move |_, choice| {
            if let (Some(shell), Some(choice)) = (this.upgrade(), choice.and_then(Variant::str)) {
                f(&shell, choice);
            }
        });
        self.window.add_action(&action);
    }

    fn add_actions(self: &Rc<Self>, app: &adw::Application) {
        let s = self.settings.borrow().clone();

        self.on("focus-chart", |shell| {
            // Later: GTK is about to put the focus back on the button.
            let view = shell.view.downgrade();
            glib::idle_add_local_once(move || {
                if let Some(view) = view.upgrade() {
                    view.grab_focus();
                }
            });
        });
        self.on("search", |shell| shell.search("", false));
        self.on("search-add", |shell| shell.search("", true));
        self.on_choice("timeframe", &self.timeframe().to_string(), |shell, tf| {
            if let Ok(tf) = tf.parse() {
                shell.edit_content(|c| c.timeframe = tf);
            }
        });
        let chart_type = self.content.borrow().type_id;
        self.on_choice("chart-type", chart_type, |shell, id| {
            shell.edit_content(|c| c.type_id = tools::chart_type(id).id);
        });
        self.on_choice("theme", &s.theme, |shell, theme| {
            shell.set_state("theme", theme.to_variant());
            shell.remember(|s| s.theme = theme.to_owned());
            apply_theme(theme);
        });

        self.on_choice("tool", "cursor", |shell, id| {
            // A click on the tool in use puts it down.
            let tool =
                ToolKind::parse(id).filter(|t| shell.chart.borrow().drawing_tool() != Some(*t));
            shell.chart.borrow_mut().set_drawing_tool(tool);
            shell.show_tool(tool);
            shell.view.update();
            shell.view.grab_focus();
        });
        self.on("zoom-out", |shell| {
            shell.chart.borrow_mut().zoom_back();
            shell.view.update();
        });
        self.on_choice("magnet", &s.magnet, |shell, id| shell.set_magnet(id));
        let last_magnet = RefCell::new("weak".to_owned());
        self.on_switch("magnet-on", s.magnet != "off", move |shell, on| {
            if on {
                shell.set_magnet(&last_magnet.borrow());
            } else {
                last_magnet.replace(shell.settings.borrow().magnet.clone());
                shell.set_magnet("off");
            }
        });
        self.on_switch("stay", s.stay_in_drawing_mode, |shell, on| {
            shell.chart.borrow_mut().set_stay_in_drawing_mode(on);
            shell.set_state("stay", on_off(on));
            shell.remember(|s| s.stay_in_drawing_mode = on);
        });
        self.on_switch("lock", false, |shell, on| {
            shell.chart.borrow_mut().set_drawings_locked(on);
            shell.set_state("lock", on_off(on));
            shell.view.update();
        });
        self.on_switch("hide", false, |shell, on| {
            shell.chart.borrow_mut().set_drawings_hidden(on);
            shell.set_state("hide", on_off(on));
            shell.view.update();
        });
        self.on("remove-drawings", |shell| {
            let unknown = shell.documents().map_or(0, |d| d.unknown_drawings());
            let count = shell.chart.borrow().drawings().len() + unknown;
            if count == 0 {
                return;
            }
            let this = Rc::downgrade(shell);
            dialogs::confirm_removal(&shell.window, count, unknown, move || {
                if let Some(shell) = this.upgrade() {
                    shell.chart.borrow_mut().set_drawings(Vec::new());
                    if let Some(documents) = shell.documents() {
                        documents.remove_drawings();
                    }
                    shell.view.update();
                }
            });
        });

        // The state of these three comes back from the chart.
        for (name, mode) in [
            ("scale-percent", PriceScaleMode::Percentage),
            ("scale-log", PriceScaleMode::Logarithmic),
        ] {
            self.on_switch(name, false, move |shell, on| {
                let mode = if on { mode } else { PriceScaleMode::Normal };
                shell.chart.borrow_mut().set_price_scale_mode(mode);
                shell.view.update();
            });
        }
        self.on_switch("scale-auto", true, |shell, on| {
            shell.chart.borrow_mut().set_auto_scale(on);
            shell.view.update();
        });

        self.on_choice("panel", &s.panel, |shell, name| {
            let open = shell.window.action_state("panel");
            let closes = open.as_ref().and_then(Variant::str) == Some(name);
            shell.set_panel(if closes { "" } else { name });
        });
        self.on("close-panel", |shell| shell.set_panel(""));
        self.on("fullscreen", |shell| {
            shell.window.set_fullscreened(!shell.window.is_fullscreen());
        });
        self.on("shortcuts", |shell| shortcuts::show(&shell.window));
        self.on("about", |shell| dialogs::about(&shell.window));
        self.on("sign-out", |shell| {
            glib::spawn_future_local(sign_out(shell.clone()));
        });
        self.on("close", |shell| shell.window.close());
        for (action, keys) in shortcuts::ACCELS {
            app.set_accels_for_action(action, keys);
        }

        // The settings of the last time.
        self.set_magnet(&s.magnet);
        self.chart
            .borrow_mut()
            .set_stay_in_drawing_mode(s.stay_in_drawing_mode);
        self.set_panel(&s.panel);
        let this = Rc::downgrade(self);
        self.panel.connect_dismissed(move || {
            if let Some(shell) = this.upgrade() {
                shell.set_state("panel", "".to_variant());
            }
        });
    }

    /// Notes when the user does something, whatever widget gets it.
    fn follow_user(self: &Rc<Self>) {
        let events = gtk::EventControllerLegacy::new();
        events.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = Rc::downgrade(self);
        events.connect_event(move |_, event| {
            if let Some(shell) = this.upgrade() {
                shell.user.saw(event);
            }
            glib::Propagation::Proceed
        });
        self.window.add_controller(events);
        let this = Rc::downgrade(self);
        self.window.connect_is_active_notify(move |_| {
            if let Some(shell) = this.upgrade() {
                shell.user.pressed.set(false);
            }
        });
    }

    /// Whether the user would notice the app changing under their hands.
    fn is_busy(&self, quiet: Duration) -> bool {
        let focus = gtk::prelude::GtkWindowExt::focus(&self.window);
        let in_menu = focus.is_some_and(|f| f.ancestor(gtk::Popover::static_type()).is_some());
        in_menu
            || self.window.visible_dialog().is_some()
            || !self.typed.borrow().is_empty()
            || self.chart.borrow().drawing_progress().is_some()
            || self.user.is_busy(quiet)
    }

    fn add_breakpoint(self: &Rc<Self>) {
        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
            adw::BreakpointConditionLengthType::MaxWidth,
            NARROW,
            adw::LengthUnit::Sp,
        ));
        for on in [true, false] {
            let this = Rc::downgrade(self);
            let change = move |_: &adw::Breakpoint| {
                let Some(shell) = this.upgrade() else { return };
                shell.keep_focus();
                shell.narrow.set(on);
                shell.panel.split.set_collapsed(on);
                shell.header.show_timeframe(shell.timeframe(), on);
                let panel = shell.settings.borrow().panel.clone();
                shell.set_panel(if on { "" } else { &panel });
            };
            if on {
                narrow.connect_apply(change);
            } else {
                narrow.connect_unapply(change);
            }
        }
        self.window.add_breakpoint(narrow);
    }

    /// Gives the focus back after a change of the layout: moving or hiding the widget that has
    /// it makes GTK pick another one, a button in the header. A widget that is gone leaves it
    /// to the chart, but not while a dialog is open.
    fn keep_focus(self: &Rc<Self>) {
        let focus = |window: &adw::ApplicationWindow| gtk::prelude::GtkWindowExt::focus(window);
        let Some(before) = focus(&self.window) else {
            return;
        };
        let this = Rc::downgrade(self);
        let frames = Cell::new(0);
        self.window.add_tick_callback(move |window, _| {
            let Some(shell) = this.upgrade() else {
                return glib::ControlFlow::Break;
            };
            // libadwaita takes everything off the screen and puts it back with the next layout.
            // Until then the focus would be lost again.
            frames.set(frames.get() + 1);
            let back = shell.view.is_mapped() || before.is_mapped();
            if !back && frames.get() < LAYOUT_FRAMES {
                return glib::ControlFlow::Continue;
            }
            if focus(window).as_ref() == Some(&before) {
                return glib::ControlFlow::Break;
            }
            if before.is_mapped() {
                // Without selecting the text, which the next key would replace.
                match before.downcast_ref::<gtk::Text>() {
                    Some(text) => text.grab_focus_without_selecting(),
                    None => before.grab_focus(),
                };
            } else if window.visible_dialog().is_none() {
                shell.view.grab_focus();
            }
            glib::ControlFlow::Break
        });
    }

    fn follow_theme(self: &Rc<Self>) {
        let style = adw::StyleManager::default();
        apply_theme(&self.settings.borrow().theme);
        self.chart.borrow_mut().set_theme(style::kind(&style));
        let this = Rc::downgrade(self);
        style.connect_dark_notify(move |style| {
            if let Some(shell) = this.upgrade() {
                shell.chart.borrow_mut().set_theme(style::kind(style));
                shell.view.update();
            }
        });
    }

    fn add_keys(self: &Rc<Self>) {
        // After the widgets had the key: whatever a button or an entry does not want is for
        // the chart, wherever the focus is.
        let keys = gtk::EventControllerKey::new();
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |keys, keyval, keycode, state| {
            let Some(shell) = this.upgrade() else {
                return glib::Propagation::Proceed;
            };
            match shell.window.visible_dialog() {
                Some(dialog) => shell.key_for_dialog(keys, &dialog),
                None => shell.on_key(keyval, keycode, state),
            }
        });
        self.window.add_controller(keys);
    }

    /// The first letter opens the search. The next ones can come before its entry has the
    /// focus, and would be lost.
    fn key_for_dialog(
        &self,
        keys: &gtk::EventControllerKey,
        dialog: &adw::Dialog,
    ) -> glib::Propagation {
        let focus = gtk::prelude::GtkWindowExt::focus(&self.window);
        let entry = AdwDialogExt::focus(dialog).and_downcast::<gtk::SearchEntry>();
        let text = entry.and_then(|e| e.delegate());
        match text {
            Some(text) if !focus.is_some_and(|f| f.is_ancestor(dialog)) => {
                glib::Propagation::from(keys.forward(text.upcast_ref::<gtk::Widget>()))
            }
            _ => glib::Propagation::Proceed,
        }
    }

    fn on_key(
        self: &Rc<Self>,
        keyval: gdk::Key,
        keycode: u32,
        state: gdk::ModifierType,
    ) -> glib::Propagation {
        let focus = gtk::prelude::GtkWindowExt::focus(&self.window);
        let in_popover = focus.is_some_and(|f| f.ancestor(gtk::Popover::static_type()).is_some());
        let signed_out = matches!(*self.data.borrow(), Data::None);
        if in_popover || signed_out {
            return glib::Propagation::Proceed;
        }
        if self.type_interval(keyval, state) {
            return glib::Propagation::Stop;
        }
        if keyval == gdk::Key::space {
            self.step_symbol(state.contains(gdk::ModifierType::SHIFT_MASK));
            return glib::Propagation::Stop;
        }
        let Some((key, mods)) =
            input::key(&WidgetExt::display(&self.window), keyval, keycode, state)
        else {
            return glib::Propagation::Proceed;
        };
        let shift_only = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        if key == Key::Character('f') && mods == shift_only {
            self.window.set_fullscreened(!self.window.is_fullscreen());
            return glib::Propagation::Stop;
        }
        if self.chart.borrow_mut().key(key, mods) {
            self.view.update();
            return glib::Propagation::Stop;
        }
        let letter = keyval.to_unicode().filter(|c| c.is_alphabetic());
        match letter {
            Some(letter) if !(mods.ctrl || mods.alt || mods.meta) => {
                self.search(&letter.to_uppercase().to_string(), false);
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    }

    /// Digits start an interval, Enter sets it. Returns whether the key was part of one.
    fn type_interval(&self, keyval: gdk::Key, state: gdk::ModifierType) -> bool {
        let other = gdk::ModifierType::CONTROL_MASK
            | gdk::ModifierType::ALT_MASK
            | gdk::ModifierType::SUPER_MASK;
        let mut typed = self.typed.borrow_mut();
        if state.intersects(other) {
            return false;
        }
        match keyval {
            gdk::Key::Escape if !typed.is_empty() => typed.clear(),
            gdk::Key::BackSpace if !typed.is_empty() => {
                typed.pop();
            }
            gdk::Key::Return | gdk::Key::KP_Enter if !typed.is_empty() => {
                let tf = format::parse_timeframe(&typed);
                typed.clear();
                self.typing.set_visible(false);
                drop(typed);
                if let Some(tf) = tf {
                    self.edit_content(|c| c.timeframe = tf);
                }
                return true;
            }
            _ => match keyval.to_unicode() {
                Some(c) if c.is_ascii_digit() || (c.is_ascii_alphabetic() && !typed.is_empty()) => {
                    if typed.len() < 6 {
                        typed.push(c);
                    }
                }
                _ => return false,
            },
        }
        let meaning = match format::parse_timeframe(&typed) {
            Some(tf) => format::timeframe_label(tf),
            None => "not an interval".to_owned(),
        };
        self.typing.set_label(&format!("{typed}   {meaning}"));
        self.typing.set_visible(!typed.is_empty());
        true
    }
}

impl UserActivity {
    fn saw(&self, event: &gdk::Event) {
        use gdk::EventType::{
            ButtonPress, ButtonRelease, KeyPress, MotionNotify, Scroll, TouchBegin, TouchCancel,
            TouchEnd, TouchUpdate,
        };
        match event.event_type() {
            ButtonPress | TouchBegin => self.pressed.set(true),
            ButtonRelease | TouchEnd | TouchCancel => self.pressed.set(false),
            // The window manager keeps the release when the window is moved.
            MotionNotify => self.pressed.set(event.modifier_state().intersects(
                gdk::ModifierType::BUTTON1_MASK
                    | gdk::ModifierType::BUTTON2_MASK
                    | gdk::ModifierType::BUTTON3_MASK,
            )),
            KeyPress | Scroll | TouchUpdate => {}
            _ => return,
        }
        self.last.set(Some(Instant::now()));
    }

    fn is_busy(&self, quiet: Duration) -> bool {
        self.pressed.get() || self.last.get().is_some_and(|last| last.elapsed() < quiet)
    }
}

fn symbol_of(entry: &WatchlistEntry) -> Option<&Symbol> {
    match entry {
        WatchlistEntry::Symbol { symbol } => Some(symbol),
        WatchlistEntry::Section { .. } => None,
    }
}

/// Calls `show` after changes made elsewhere, once the user has been `quiet` for long enough.
/// What the user does before that is merged with them.
async fn follow_document(
    shell: Weak<Shell>,
    quiet: impl Fn() -> Duration,
    next: impl AsyncFn() -> Option<DocumentEvent>,
    show: impl Fn(&Shell),
) {
    let mut waiting = false;
    loop {
        let event = if waiting {
            glib::future_with_timeout(POLL, next()).await.ok()
        } else {
            Some(next().await)
        };
        let Some(shell) = shell.upgrade() else { return };
        match event {
            // The session is over.
            Some(None) => return,
            Some(Some(DocumentEvent::Changed)) => waiting = true,
            Some(Some(DocumentEvent::Status)) => shell.show_status(),
            None => {}
        }
        if waiting && !shell.is_busy(quiet()) {
            waiting = false;
            show(&shell);
        }
    }
}

/// Sends the last changes first, and asks when the server does not take them.
async fn sign_out(shell: Rc<Shell>) {
    let (Some(client), Some(documents)) = (shell.client(), shell.documents()) else {
        return;
    };
    shell.enable("sign-out", false);
    let sent = glib::future_with_timeout(SIGN_OUT, documents.flush()).await;
    if sent != Ok(true) && !dialogs::confirm_sign_out(&shell.window).await {
        shell.enable("sign-out", shell.client().is_some());
        return;
    }
    // The end of the session comes back as an event.
    if let Err(e) = client.sign_out().await {
        eprintln!("sign out: {e}");
    }
}

async fn ask(client: Client, query: String) -> search::Found {
    if query.trim().is_empty() {
        return Err("Type a symbol or a name.".to_owned());
    }
    let found = client.search_symbols(query, None).await;
    found.map_err(|e| e.user_message())
}

fn apply_theme(theme: &str) {
    adw::StyleManager::default().set_color_scheme(match theme {
        "light" => adw::ColorScheme::ForceLight,
        "dark" => adw::ColorScheme::ForceDark,
        _ => adw::ColorScheme::Default,
    });
}
