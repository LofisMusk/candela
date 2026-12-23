//! The watchlist in the panel at the right.

use std::cell::RefCell;
use std::collections::HashMap;

use candela_client::WatchlistEntry;
use candela_model::{Bar, Symbol, TimestampMs};
use gtk::pango;
use gtk::prelude::*;

use crate::format;
use crate::icon::TOOLBAR;
use crate::widgets::{button, clear_rows};

/// What a row shows besides the symbol.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quote {
    pub last: f64,
    /// Close of the day before.
    pub previous: f64,
    pub decimals: usize,
    /// Opening time of the day.
    day: TimestampMs,
}

impl Quote {
    /// From the last daily bars, oldest first.
    pub fn from_daily(bars: &[Bar], tick_size: f64) -> Option<Self> {
        let last = bars.last()?;
        let before = bars
            .len()
            .checked_sub(2)
            .map_or(last.open, |i| bars[i].close);
        Some(Self {
            last: last.close,
            previous: before,
            decimals: format::decimals_for_tick(tick_size),
            day: last.time,
        })
    }

    /// A new state of a daily bar; the first one of the next day moves the days on.
    pub fn update(&mut self, bar: &Bar) {
        if bar.time < self.day {
            return;
        }
        if bar.time > self.day {
            self.previous = self.last;
            self.day = bar.time;
        }
        self.last = bar.close;
    }

    fn change(self) -> f64 {
        self.last - self.previous
    }
}

struct Row {
    row: gtk::ListBoxRow,
    last: gtk::Label,
    change: gtk::Label,
    percent: gtk::Label,
}

pub struct Watchlist {
    pub root: gtk::Box,
    list: gtk::ListBox,
    rows: RefCell<HashMap<Symbol, Row>>,
    columns: [gtk::SizeGroup; 3],
}

fn number() -> gtk::Label {
    gtk::Label::builder()
        .xalign(1.0)
        .css_classes(["numeric"])
        .build()
}

impl Watchlist {
    /// `open` gets the symbol of an activated row, `remove` the one to take off the list.
    pub fn new(open: impl Fn(Symbol) + 'static, remove: impl Fn(Symbol) + 'static) -> Self {
        let head = gtk::Box::builder().css_classes(["panel-head"]).build();
        let title = gtk::Label::builder()
            .label("Watchlist")
            .xalign(0.0)
            .hexpand(true)
            .build();
        head.append(&title);
        head.append(&button("win.search-add", "plus", TOOLBAR, "Add symbol"));
        head.append(&button("win.close-panel", "close", TOOLBAR, "Close"));

        let columns = [(); 3].map(|()| gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal));
        let heads = gtk::Box::builder()
            .spacing(10)
            .css_classes(["column-heads"])
            .build();
        let symbol = gtk::Label::builder()
            .label("Symbol")
            .xalign(0.0)
            .hexpand(true)
            .build();
        heads.append(&symbol);
        for (group, text) in columns.iter().zip(["Last", "Chg", "Chg%"]) {
            let label = gtk::Label::builder().label(text).xalign(1.0).build();
            group.add_widget(&label);
            heads.append(&label);
        }

        let list = gtk::ListBox::builder()
            .css_classes(["watchlist"])
            .selection_mode(gtk::SelectionMode::Single)
            .build();
        let empty = gtk::Label::builder()
            .label("No symbols")
            .valign(gtk::Align::Start)
            .margin_top(12)
            .css_classes(["secondary"])
            .build();
        list.set_placeholder(Some(&empty));
        list.connect_row_activated(move |_, row| {
            if let Some(symbol) = symbol_of(row) {
                open(symbol);
            }
        });
        let keys = gtk::EventControllerKey::new();
        let focused = list.downgrade();
        keys.connect_key_pressed(move |_, key, _, _| {
            let row = focused.upgrade().and_then(|l| l.focus_child());
            let symbol = row
                .and_downcast::<gtk::ListBoxRow>()
                .and_then(|r| symbol_of(&r));
            match (key, symbol) {
                (gtk::gdk::Key::Delete, Some(symbol)) => {
                    remove(symbol);
                    gtk::glib::Propagation::Stop
                }
                _ => gtk::glib::Propagation::Proceed,
            }
        });
        list.add_controller(keys);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&list)
            .build();

        let root = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .css_classes(["panel"])
            .hexpand(true)
            .build();
        root.append(&head);
        root.append(&heads);
        root.append(&scroll);
        Self {
            root,
            list,
            rows: RefCell::default(),
            columns,
        }
    }

    /// Shows these entries. The quotes of symbols that stay are kept, and the keyboard focus:
    /// on its symbol, or on the one that takes its place.
    pub fn set_entries(&self, entries: &[WatchlistEntry]) {
        let focused = self.list.focus_child().and_downcast::<gtk::ListBoxRow>();
        let place = focused.as_ref().map(ListBoxRowExt::index);
        let mut old = self.rows.take();
        clear_rows(&self.list);
        let mut rows = HashMap::new();
        for entry in entries {
            match entry {
                WatchlistEntry::Section { title } => self.list.append(&section(title)),
                WatchlistEntry::Symbol { symbol } => {
                    let row = old.remove(symbol).unwrap_or_else(|| self.row(symbol));
                    self.list.append(&row.row);
                    rows.insert(symbol.clone(), row);
                }
            }
        }
        self.rows.replace(rows);
        let Some((row, place)) = focused.zip(place) else {
            return;
        };
        if row.parent().is_some() {
            row.grab_focus();
            return;
        }
        // The next symbol, else the last one before.
        let at = |i| {
            self.list
                .row_at_index(i)
                .filter(ListBoxRowExt::is_selectable)
        };
        let next = (place..entries.len() as i32).chain((0..place).rev());
        if let Some(row) = next.into_iter().find_map(at) {
            row.grab_focus();
        }
    }

    fn row(&self, symbol: &Symbol) -> Row {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let ticker = gtk::Label::builder()
            .label(symbol.ticker())
            .xalign(0.0)
            .hexpand(true)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        line.append(&ticker);
        let cells = [(); 3].map(|()| number());
        for (group, cell) in self.columns.iter().zip(&cells) {
            group.add_widget(cell);
            line.append(cell);
        }
        let row = gtk::ListBoxRow::builder()
            .child(&line)
            .name(symbol.to_string())
            .tooltip_text(symbol.to_string())
            .build();
        let [last, change, percent] = cells;
        Row {
            row,
            last,
            change,
            percent,
        }
    }

    /// Marks the symbol on the chart.
    pub fn select(&self, symbol: &Symbol) {
        let rows = self.rows.borrow();
        self.list.select_row(rows.get(symbol).map(|r| &r.row));
    }

    pub fn set_quote(&self, symbol: &Symbol, quote: Quote) {
        let rows = self.rows.borrow();
        let Some(row) = rows.get(symbol) else { return };
        let change = quote.change();
        row.last
            .set_label(&format::price(quote.last, quote.decimals));
        row.change
            .set_label(&format::change(change, quote.decimals));
        if quote.previous != 0.0 {
            row.percent
                .set_label(&format::percent(change / quote.previous * 100.0));
        }
        for label in [&row.change, &row.percent] {
            label.set_css_classes(match change {
                c if c > 0.0 => &["numeric", "price-up"],
                c if c < 0.0 => &["numeric", "price-down"],
                _ => &["numeric"],
            });
        }
    }
}

/// The heading of a section: neither the mouse nor the keyboard can pick it.
fn section(title: &str) -> gtk::ListBoxRow {
    let label = gtk::Label::builder()
        .label(title)
        .xalign(0.0)
        .ellipsize(pango::EllipsizeMode::End)
        .build();
    gtk::ListBoxRow::builder()
        .child(&label)
        .activatable(false)
        .selectable(false)
        .focusable(false)
        .css_classes(["section"])
        .build()
}

fn symbol_of(row: &gtk::ListBoxRow) -> Option<Symbol> {
    row.widget_name().parse().ok()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn the_change_counts_from_the_day_before() {
        let bar = |time, open, close| Bar {
            time,
            open,
            high: open,
            low: close,
            close,
            volume: 0.0,
        };
        let mut quote = Quote::from_daily(&[bar(1, 8.0, 10.0), bar(2, 11.0, 12.0)], 0.25).unwrap();
        assert_eq!((quote.change(), quote.decimals), (2.0, 2));
        quote.update(&bar(2, 11.0, 13.0));
        assert_eq!(quote.change(), 3.0);
        // The next day; a late update of the last one changes nothing.
        quote.update(&bar(3, 13.0, 12.5));
        quote.update(&bar(2, 11.0, 99.0));
        assert_eq!((quote.last, quote.change()), (12.5, -0.5));
        // The first day of a market: from its open.
        let first = Quote::from_daily(&[bar(1, 8.0, 10.0)], 1.0).unwrap();
        assert_eq!(first.change(), 2.0);
        assert_eq!(Quote::from_daily(&[], 1.0), None);
    }
}
