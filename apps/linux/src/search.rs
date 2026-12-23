//! The symbol search.

use std::rc::Rc;

use adw::prelude::*;
use candela_model::{Instrument, Symbol};
use gtk::glib;
use gtk::{gdk, pango};

/// Finds instruments for a query.
pub type Find = Rc<dyn Fn(&str) -> Vec<Instrument>>;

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
    let nothing = gtk::Label::builder()
        .label("Nothing found")
        .css_classes(["secondary"])
        .margin_top(24)
        .build();
    list.set_placeholder(Some(&nothing));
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

    let fill = {
        let list = list.clone();
        move |query: &str| {
            // Not `remove_all`, which takes the placeholder too.
            while let Some(row) = list.row_at_index(0) {
                list.remove(&row);
            }
            for instrument in find(query) {
                list.append(&row(&instrument));
            }
            list.select_row(list.row_at_index(0).as_ref());
        }
    };
    entry.set_text(query);
    fill(query);
    entry.connect_search_changed(move |entry| fill(&entry.text()));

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
    entry.connect_activate(move |_| {
        if let Some(row) = results.selected_row() {
            row.activate();
        }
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
