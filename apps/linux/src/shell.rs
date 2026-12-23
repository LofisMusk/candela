//! The main window: the chart with its toolbars and the panel at the right.
//!
//! Everything a button, a menu or a key does is an action of the window (`win.…`), and the
//! state of the action is what buttons show. The chart stays the owner of what it changes
//! itself (tool, hidden drawings, price scale): [`Shell::follow_chart`] copies it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use candela_chart::drawings::{Drawing, MagnetMode};
use candela_chart::{Chart, Key, Modifiers, PriceScaleMode, SymInfo, ToolKind};
use candela_model::{Instrument, InstrumentKind, Symbol, Timeframe};
use gtk::glib::variant::{ToVariant, Variant};
use gtk::{gdk, gio, glib};

use crate::chart_view::{ChartView, SharedChart};
use crate::drawing_bar::DrawingBar;
use crate::header::Header;
use crate::panel::Panel;
use crate::settings::{self, Settings};
use crate::watchlist::{Quote, Watchlist};
use crate::{dialogs, format, input, sample, search, shortcuts, style, tools, widgets};

/// Bars per symbol and timeframe.
const BARS: usize = 5_000;
/// Below this width the timeframes are in a menu and the panel is above the chart.
const NARROW: f64 = 860.0;
/// More frames than a change of the layout takes.
const LAYOUT_FRAMES: u32 = 30;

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
    instruments: Vec<Instrument>,
    symbols: RefCell<Vec<Symbol>>,
    symbol: RefCell<Symbol>,
    timeframe: Cell<Timeframe>,
    /// Drawings of the symbols that are not on the chart.
    drawings: RefCell<HashMap<Symbol, Vec<Drawing>>>,
    narrow: Cell<bool>,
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

/// `%`, `log` and `auto` under the chart.
fn chart_bar() -> gtk::Box {
    let bar = gtk::Box::builder()
        .css_classes(["chart-bar"])
        .halign(gtk::Align::Fill)
        .build();
    let space = gtk::Box::builder().hexpand(true).build();
    bar.append(&space);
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
    /// The window with generated bars. The caller presents it.
    pub fn new(app: &adw::Application) -> Rc<Self> {
        let file = settings::file();
        let settings = Settings::load(&file);
        let instruments = sample::instruments();
        let symbols: Vec<Symbol> = instruments.iter().map(|i| i.symbol.clone()).collect();

        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Candela")
            .default_width(settings.width)
            .default_height(settings.height)
            .maximized(settings.maximized)
            .width_request(360)
            .height_request(294)
            .build();
        let chart = Rc::new(RefCell::new(Chart::new(800.0, 600.0, 1.0)));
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
        column.append(&chart_bar());
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        content.append(&drawing_bar.root);
        content.append(&column);

        let timeframe = settings.timeframe.parse().unwrap_or(Timeframe::Minutes(60));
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
                        shell.symbols.borrow_mut().retain(|s| *s != symbol);
                        shell.show_watchlist();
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
            Self {
                window,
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
                symbol: RefCell::new(symbols[0].clone()),
                symbols: RefCell::new(symbols),
                instruments,
                timeframe: Cell::new(timeframe),
                drawings: RefCell::default(),
                narrow: Cell::new(false),
            }
        });
        shell.panel.split.set_hexpand(true);
        let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        body.append(&shell.panel.split);
        body.append(&shell.panel.rail);
        let frame = adw::ToolbarView::builder().content(&body).build();
        frame.add_top_bar(&shell.header.bar);
        shell.window.set_content(Some(&frame));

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
        // The window keeps the shell alive, and lets go of it when it closes.
        let kept = RefCell::new(Some(shell.clone()));
        shell.window.connect_close_request(move |window| {
            if let Some(shell) = kept.take() {
                shell.remember(|s| {
                    s.maximized = window.is_maximized();
                    if !s.maximized && !window.is_fullscreen() {
                        (s.width, s.height) = window.default_size();
                    }
                });
            }
            glib::Propagation::Proceed
        });

        shell.show_watchlist();
        shell.load();
        shell.view.grab_focus();
        shell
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

    fn instrument(&self, symbol: &Symbol) -> Option<&Instrument> {
        self.instruments.iter().find(|i| i.symbol == *symbol)
    }

    /// Shows another symbol.
    fn show(&self, symbol: Symbol) {
        if *self.symbol.borrow() == symbol {
            return;
        }
        let old = self.symbol.replace(symbol.clone());
        let mut chart = self.chart.borrow_mut();
        let mut kept = self.drawings.borrow_mut();
        kept.insert(old, chart.drawings().to_vec());
        chart.set_drawings(kept.remove(&symbol).unwrap_or_default());
        drop((chart, kept));
        self.load();
    }

    /// Shows the next symbol of the watchlist, or the one before.
    fn step_symbol(&self, back: bool) {
        let next = {
            let (symbols, symbol) = (self.symbols.borrow(), self.symbol.borrow());
            let n = symbols.len();
            let at = symbols.iter().position(|s| *s == *symbol);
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
        let symbol = self.symbol.borrow().clone();
        let tf = self.timeframe.get();
        if let Some(instrument) = self.instrument(&symbol) {
            let mut chart = self.chart.borrow_mut();
            let decimals = format::decimals_for_tick(instrument.tick_size);
            chart.set_price_precision(Some(decimals as u32));
            chart.set_script_context(sym_info(instrument), tf.to_string());
            chart.set_bars(sample::bars(&symbol, tf, BARS));
        }
        self.show_title();
        self.header.show_symbol(symbol.ticker());
        self.header.show_timeframe(tf, self.narrow.get());
        self.watchlist.select(&symbol);
        self.view.update();
    }

    fn show_title(&self) {
        let symbol = self.symbol.borrow();
        let (info, _) = tools::chart_type(&self.settings.borrow().chart_type);
        let exchange = self.instrument(&symbol).map_or("", |i| i.exchange.as_str());
        // Like the web app: candles go without saying.
        let chart_type = (info.id != "candles").then_some(info.label);
        let title = format::title(&symbol, self.timeframe.get(), chart_type, exchange);
        self.window.set_title(Some(&format!("{title} · Candela")));
        self.chart.borrow_mut().set_title(title);
    }

    fn show_watchlist(&self) {
        let symbols = self.symbols.borrow();
        self.watchlist.set_symbols(&symbols);
        for symbol in symbols.iter() {
            let tick = self.instrument(symbol).map_or(0.01, |i| i.tick_size);
            let days = sample::bars(symbol, Timeframe::Days(1), 2);
            if let Some(quote) = Quote::from_daily(&days, tick) {
                self.watchlist.set_quote(symbol, quote);
            }
        }
        self.watchlist.select(&self.symbol.borrow());
    }

    fn set_timeframe(&self, tf: Timeframe) {
        if self.timeframe.replace(tf) != tf {
            self.load();
        }
        self.set_state("timeframe", tf.to_string().to_variant());
        self.remember(|s| s.timeframe = tf.to_string());
    }

    fn set_chart_type(&self, id: &str) {
        let (info, chart_type) = tools::chart_type(id);
        self.chart.borrow_mut().set_chart_type(chart_type);
        self.set_state("chart-type", info.id.to_variant());
        self.header.show_chart_type(info);
        self.remember(|s| s.chart_type = info.id.to_owned());
        self.show_title();
        self.view.update();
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
        let all = self.instruments.clone();
        let title = if add { "Add symbol" } else { "Symbol search" };
        search::open(
            &self.window,
            title,
            query,
            Rc::new(move |query| search::matching(all.clone(), query)),
            move |symbol| {
                let Some(shell) = this.upgrade() else { return };
                if !add {
                    shell.show(symbol);
                    return;
                }
                if !shell.symbols.borrow().contains(&symbol) {
                    shell.symbols.borrow_mut().push(symbol);
                    shell.show_watchlist();
                }
            },
        );
    }

    /// Takes over what the chart changed itself: tools, hidden drawings, the price scale.
    fn follow_chart(self: &Rc<Self>) {
        let mut chart = self.chart.borrow_mut();
        let changes = chart.take_drawing_changes();
        let scale = chart.take_price_scale_change();
        if chart.take_history_request().is_some() {
            // Generated bars have a beginning.
            chart.prepend_bars(Vec::new());
        }
        let (tool, hidden) = (chart.drawing_tool(), chart.drawings_hidden());
        let zoomed = chart.can_zoom_back();
        let note = changes.created.iter().find_map(|id| {
            let text = &chart.drawing(id)?.style.text;
            (!text.is_empty()).then(|| (id.clone(), text.clone()))
        });
        drop(chart);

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
        self.on_choice(
            "timeframe",
            &self.timeframe.get().to_string(),
            |shell, tf| {
                if let Ok(tf) = tf.parse() {
                    shell.set_timeframe(tf);
                }
            },
        );
        self.on_choice("chart-type", &s.chart_type, |shell, id| {
            shell.set_chart_type(id)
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
            let count = shell.chart.borrow().drawings().len();
            if count == 0 {
                return;
            }
            let this = Rc::downgrade(shell);
            dialogs::confirm_removal(&shell.window, count, move || {
                if let Some(shell) = this.upgrade() {
                    shell.chart.borrow_mut().set_drawings(Vec::new());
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
        self.on("close", |shell| shell.window.close());
        for (action, keys) in shortcuts::ACCELS {
            app.set_accels_for_action(action, keys);
        }

        // The settings of the last time.
        self.set_chart_type(&s.chart_type);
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
                shell.header.show_timeframe(shell.timeframe.get(), on);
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
        keys.connect_key_pressed(move |_, keyval, keycode, state| match this.upgrade() {
            Some(shell) => shell.on_key(keyval, keycode, state),
            None => glib::Propagation::Proceed,
        });
        self.window.add_controller(keys);
    }

    fn on_key(
        self: &Rc<Self>,
        keyval: gdk::Key,
        keycode: u32,
        state: gdk::ModifierType,
    ) -> glib::Propagation {
        let focus = gtk::prelude::GtkWindowExt::focus(&self.window);
        let in_popover = focus.is_some_and(|f| f.ancestor(gtk::Popover::static_type()).is_some());
        if self.window.visible_dialog().is_some() || in_popover {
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
                    self.set_timeframe(tf);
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

fn apply_theme(theme: &str) {
    adw::StyleManager::default().set_color_scheme(match theme {
        "light" => adw::ColorScheme::ForceLight,
        "dark" => adw::ColorScheme::ForceDark,
        _ => adw::ColorScheme::Default,
    });
}
