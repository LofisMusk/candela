//! The bar at the top: symbol, timeframes, chart type and the main menu.

use adw::prelude::*;
use candela_model::Timeframe;

use crate::format::timeframe_label;
use crate::generated::{CHART_TYPES, TIMEFRAMES};
use crate::icon::{Icon, TOOLBAR};
use crate::tools::ChartTypeInfo;
use crate::widgets::{Menu, describe, line, toggle};

pub struct Header {
    pub bar: adw::HeaderBar,
    symbol: gtk::Label,
    /// The timeframes side by side; hidden in narrow windows.
    pub intervals: gtk::Box,
    /// The timeframe in use, for narrow windows and ones that have no button.
    pub interval_menu: gtk::MenuButton,
    chart_type: Icon,
    chart_type_menu: gtk::MenuButton,
    /// Who is signed in, in the main menu.
    user: gtk::Label,
}

impl Header {
    pub fn new() -> Self {
        let bar = adw::HeaderBar::builder().show_title(false).build();

        let symbol = gtk::Label::new(None);
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        content.append(&Icon::new("search", TOOLBAR));
        content.append(&symbol);
        let search = gtk::Button::builder()
            .action_name("win.search")
            .css_classes(["tool", "symbol-button"])
            .focus_on_click(false)
            .child(&content)
            .build();
        describe(&search, "Symbol search (start typing on the chart)");
        bar.pack_start(&search);
        bar.pack_start(&line());

        let intervals = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        let menu = Menu::new(gtk::PositionType::Bottom);
        for tf in TIMEFRAMES {
            let label = tf
                .parse()
                .map_or_else(|_| (*tf).to_owned(), timeframe_label);
            let button = toggle("win.timeframe", tf);
            button.set_label(&label);
            intervals.append(&button);
            menu.item("", &label, "", "win.timeframe", Some(tf));
        }
        let interval_menu = gtk::MenuButton::builder()
            .popover(&menu.popover)
            .css_classes(["tool-menu"])
            .visible(false)
            .build();
        describe(&interval_menu, "Interval (type a number on the chart)");
        bar.pack_start(&intervals);
        bar.pack_start(&interval_menu);
        bar.pack_start(&line());

        let menu = Menu::new(gtk::PositionType::Bottom);
        for (i, group) in CHART_TYPES.iter().enumerate() {
            if i > 0 {
                menu.separator();
            }
            for t in *group {
                menu.item(t.icon, t.label, "", "win.chart-type", Some(t.id));
            }
        }
        let chart_type = Icon::new("candles", TOOLBAR);
        let chart_type_menu = gtk::MenuButton::builder()
            .popover(&menu.popover)
            .css_classes(["tool-menu"])
            .child(&chart_type)
            .build();
        bar.pack_start(&chart_type_menu);

        let menu = Menu::new(gtk::PositionType::Bottom);
        menu.heading("Theme");
        for (id, label) in [
            ("system", "Like the system"),
            ("light", "Light"),
            ("dark", "Dark"),
        ] {
            menu.item("", label, "", "win.theme", Some(id));
        }
        menu.separator();
        menu.item("", "Fullscreen", "Shift+F", "win.fullscreen", None);
        menu.item("", "Keyboard shortcuts", "Mod+?", "win.shortcuts", None);
        menu.item("", "About Candela", "", "win.about", None);
        menu.separator();
        let user = menu.heading("");
        menu.item("", "Sign out", "", "win.sign-out", None);
        let main_menu = gtk::MenuButton::builder()
            .popover(&menu.popover)
            .css_classes(["tool-menu"])
            .child(&Icon::new("more", TOOLBAR))
            .build();
        describe(&main_menu, "Main menu");
        bar.pack_end(&main_menu);

        Self {
            bar,
            symbol,
            intervals,
            interval_menu,
            chart_type,
            chart_type_menu,
            user,
        }
    }

    pub fn show_user(&self, text: &str) {
        self.user.set_label(text);
    }

    pub fn show_symbol(&self, ticker: &str) {
        self.symbol.set_label(ticker);
    }

    /// Shows the timeframe in the menu button, which is needed when `narrow` or when the
    /// timeframe has no button of its own.
    pub fn show_timeframe(&self, tf: Timeframe, narrow: bool) {
        let has_button = TIMEFRAMES.contains(&tf.to_string().as_str());
        self.interval_menu.set_label(&timeframe_label(tf));
        self.interval_menu.set_visible(narrow || !has_button);
        self.intervals.set_visible(!narrow);
    }

    pub fn show_chart_type(&self, info: &ChartTypeInfo) {
        self.chart_type.show_icon(info.icon);
        describe(
            &self.chart_type_menu,
            &format!("Chart type: {}", info.label),
        );
    }
}
