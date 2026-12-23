//! The symbol search.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use adw::prelude::*;
use candela_model::{Instrument, Symbol};
use gtk::glib;
use gtk::{gdk, pango};

use crate::task::Task;

/// What a search finds, or what to tell the user.
pub type Found = Result<Vec<Instrument>, String>;

/// Finds instruments for a query.
pub type Find = Box<dyn Fn(String) -> Pin<Box<dyn Future<Output = Found>>>>;

/// The instruments whose ticker or name contains `query`; tickers that start with it first.
pub fn matching(all: Vec<Instrument>, query: &str) -> Vec<Instrument> {
    let query = query.trim().to_lowercase();
    let mut found: Vec<Instrument> = all
        .into_iter()
        .filter(|i| {
            i.symbol.ticker().to_lowercase().contains(&query)
                || i.name.to_lowercase().contains(&query)
        })
        .collect();
    found.sort_by_key(|i| !i.symbol.ticker().to_lowercase().starts_with(&query));
    found
}

fn row(instrument: &Instrument) -> gtk::ListBoxRow {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let ticker = gtk::Label::builder()
        .label(instrument.symbol.ticker())
        .xalign(0.0)
        .width_chars(14)
        .css_classes(["heading"])
        .build();
    let name = gtk::Label::builder()
        .label(&instrument.name)
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(pango::EllipsizeMode::End)
        .css_classes(["secondary"])
        .build();
    let venue = gtk::Label::builder().label(&instrument.exchange).build();
    line.append(&ticker);
    line.append(&name);
    line.append(&venue);
    gtk::ListBoxRow::builder()
        .child(&line)
        .name(instrument.symbol.to_string())
        .build()
}

struct Search {
    find: Find,
    list: gtk::ListBox,
    /// In place of the list while it is empty.
    message: gtk::Label,
    query: RefCell<Option<String>>,
    task: RefCell<Option<Task>>,
    /// Enter came before the results.
    pick_first: Cell<bool>,
}

impl Search {
    /// Empties the list, so that Enter cannot pick a result of the query before.
    fn clear(&self, message: &str) {
        self.task.take();
        self.query.take();
        self.pick_first.set(false);
        // Not `remove_all`, which takes the placeholder too.
        while let Some(row) = self.list.row_at_index(0) {
            self.list.remove(&row);
        }
        self.message.set_label(message);
    }

    fn run(self: &Rc<Self>, query: String) {
        if self.query.borrow().as_ref() == Some(&query) {
            return;
        }
        self.query.replace(Some(query.clone()));
        let results = (self.find)(query);
        let search = Rc::downgrade(self);
        let task = Task::spawn(async move {
            let found = results.await;
            if let Some(search) = search.upgrade() {
                search.show(found);
            }
        });
        self.task.replace(Some(task));
    }

    fn show(&self, found: Found) {
        match found {
            Ok(found) => {
                self.message.set_label("Nothing found");
                for instrument in &found {
                    self.list.append(&row(instrument));
                }
            }
            Err(message) => self.message.set_label(&message),
        }
        let first = self.list.row_at_index(0);
        self.list.select_row(first.as_ref());
        if self.pick_first.take()
            && let Some(first) = first
        {
            first.activate();
        }
    }
}

/// Opens the search with `query` typed in; `pick` gets the chosen symbol.
pub fn open(
    parent: &impl IsA<gtk::Widget>,
    title: &str,
    query: &str,
    find: Find,
    pick: impl Fn(Symbol) + 'static,
) {
    let entry = gtk::SearchEntry::builder()
        .placeholder_text("Symbol or name")
        .hexpand(true)
        .build();
    let list = gtk::ListBox::builder()
        .css_classes(["search-results"])
        .selection_mode(gtk::SelectionMode::Browse)
        .build();
    let message = gtk::Label::builder()
        .wrap(true)
        .css_classes(["secondary"])
        .margin_top(24)
        .build();
    list.set_placeholder(Some(&message));
    let scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&list)
        .build();
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .margin_start(8)
        .margin_end(8)
        .margin_bottom(8)
        .build();
    content.append(&entry);
    content.append(&scroll);
    let view = adw::ToolbarView::builder().content(&content).build();
    view.add_top_bar(&adw::HeaderBar::new());
    let dialog = adw::Dialog::builder()
        .title(title)
        .content_width(560)
        .content_height(480)
        .child(&view)
        .focus_widget(&entry)
        .build();

    let search = Rc::new(Search {
        find,
        list: list.clone(),
        message,
        query: RefCell::default(),
        task: RefCell::default(),
        pick_first: Cell::default(),
    });
    entry.set_text(query);
    search.run(query.to_owned());
    let typing = search.clone();
    entry.connect_changed(move |_| typing.clear("Searching…"));
    // A moment after the last key.
    let typed = search.clone();
    entry.connect_search_changed(move |entry| typed.run(entry.text().into()));

    // The entry keeps the focus; the arrows move through the list.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let results = list.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        let step = match key {
            gdk::Key::Down => 1,
            gdk::Key::Up => -1,
            _ => return glib::Propagation::Proceed,
        };
        let at = results.selected_row().map_or(-1, |r| r.index());
        if let Some(row) = results.row_at_index((at + step).max(0)) {
            results.select_row(Some(&row));
            // Scrolls to it.
            if let Some(area) = row.compute_bounds(&results)
                && let Some(adjustment) = results.adjustment()
            {
                let top = f64::from(area.y());
                adjustment.clamp_page(top, top + f64::from(area.height()));
            }
        }
        glib::Propagation::Stop
    });
    entry.add_controller(keys);
    let results = list.clone();
    entry.connect_activate(move |_| match results.selected_row() {
        Some(row) => {
            row.activate();
        }
        None => search.pick_first.set(true),
    });
    let closing = dialog.downgrade();
    entry.connect_stop_search(move |_| {
        if let Some(dialog) = closing.upgrade() {
            dialog.close();
        }
    });
    let closing = dialog.downgrade();
    list.connect_row_activated(move |_, row| {
        if let Ok(symbol) = row.widget_name().parse() {
            pick(symbol);
        }
        if let Some(dialog) = closing.upgrade() {
            dialog.close();
        }
    });
    dialog.present(Some(parent));
    entry.set_position(-1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tickers_come_before_names() {
        let found = |q| {
            matching(crate::sample::instruments(), q)
                .iter()
                .map(|i| i.symbol.ticker().to_owned())
                .collect::<Vec<_>>()
        };
        // "Aurora" has it in the middle, "Robotics" and "Boreal Shipping" too.
        assert_eq!(found("Bo"), ["BOREAL", "AURORA"]);
        assert_eq!(found(" token "), ["EMBER"]);
        assert_eq!(found("").len(), 6);
        assert!(found("nothing like it").is_empty());
    }
}
