//! The watchlist and the chart layout (`docs/api-workspace.md`). Both are the
//! documents with the id `default`: no app can switch to others yet.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use candela_model::Symbol;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

use super::engine::{Engine, Kind, Merged, Remote, Summary, SyncStatus};
use super::json::json_equal;
use super::merge3::{merge3, rewrite};
use super::view::{DocumentEvent, View};
use crate::Result;
use crate::http::{Request, Response};
use crate::stream::Topic;

const WATCHLIST: &str = "watchlist/default";
const LAYOUT: &str = "layout/default";
/// The layout format this version reads and writes.
const LAYOUT_FORMAT: f64 = 1.0;
/// Characters the server allows in a section title and a symbol.
const MAX_LENGTH: usize = 100;

/// Watchlists (a JSON array) and layouts (an object). The key is
/// `<kind>/<id>`, as in the server's notices.
#[derive(Clone)]
pub(super) struct WorkspaceKind;

fn request(method: Method, key: &str) -> Request {
    let (kind, id) = key.split_once('/').unwrap_or((key, "default"));
    let folder = if kind == "layout" {
        "layouts"
    } else {
        "watchlists"
    };
    Request::new(method, &[folder, id])
}

impl Kind for WorkspaceKind {
    const FOLDER: &'static str = "workspace";
    const ALL: bool = false;
    type Info = ();

    fn topic() -> Topic {
        Topic::Workspace
    }

    /// The user never changed it: the default is shown, not stored.
    fn empty() -> Option<Value> {
        None
    }

    fn list() -> Option<Request> {
        None
    }

    fn read_list(_res: &Response) -> Result<Vec<Summary>> {
        Ok(Vec::new())
    }

    fn get(key: &str) -> Request {
        request(Method::GET, key)
    }

    fn put(key: &str, content: &Value) -> Result<Request> {
        let field = if content.is_array() {
            "items"
        } else {
            "layout"
        };
        request(Method::PUT, key).json(&json!({ field: content }))
    }

    fn delete(key: &str) -> Request {
        request(Method::DELETE, key)
    }

    fn read(res: &Response) -> Result<Remote<()>> {
        #[derive(Deserialize)]
        struct Document {
            version: i64,
            deleted: bool,
            items: Option<Value>,
            layout: Option<Value>,
        }
        let document: Document = res.json()?;
        Ok(Remote {
            version: document.version,
            content: document
                .items
                .or(document.layout)
                .filter(|_| !document.deleted),
            info: (),
        })
    }

    fn merge(
        base: Option<&Value>,
        local: Option<&Value>,
        remote: Option<&Value>,
        _undone: &BTreeSet<String>,
    ) -> Merged {
        // Whoever changes a document that is not stored yet changes the default.
        let default = match local.or(remote) {
            Some(Value::Array(_)) => default_watchlist(),
            _ => default_layout(),
        };
        let local = match (local, remote) {
            (Some(_), Some(_)) => merge3(base.or(Some(&default)), local, remote),
            _ => local.or(remote).cloned(),
        };
        Merged { local, copy: None }
    }

    fn readable(content: &Value) -> bool {
        content.is_array() || content["version"].as_f64() == Some(LAYOUT_FORMAT)
    }
}

fn default_watchlist() -> Value {
    json!([
        {"type": "section", "title": "Crypto"},
        {"type": "symbol", "symbol": "BINANCE:BTCUSDT"},
        {"type": "symbol", "symbol": "BINANCE:ETHUSDT"},
        {"type": "symbol", "symbol": "BINANCE:SOLUSDT"},
        {"type": "symbol", "symbol": "BINANCE:XRPUSDT"},
        {"type": "section", "title": "US stocks"},
        {"type": "symbol", "symbol": "ALPACA:AAPL"},
        {"type": "symbol", "symbol": "ALPACA:NVDA"},
        {"type": "symbol", "symbol": "ALPACA:MSFT"},
        {"type": "symbol", "symbol": "ALPACA:TSLA"},
        {"type": "symbol", "symbol": "ALPACA:SPY"},
    ])
}

fn default_layout() -> Value {
    json!({
        "version": 1,
        "grid": {"kind": "single", "charts": ["default"]},
        "sync": {"symbol": false, "interval": false, "crosshair": true, "time": false},
        "charts": [{
            "id": "default",
            "symbol": "BINANCE:BTCUSDT",
            "timeframe": "1D",
            "indicators": [{"uid": "$volume", "ref": {"kind": "volume"}, "visible": true}],
        }],
    })
}

/// One line of a watchlist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchlistEntry {
    /// A heading; the symbols up to the next one belong to it.
    Section {
        /// May be empty, and need not be unique.
        title: String,
    },
    /// A symbol. Each is listed once.
    Symbol {
        /// The symbol.
        symbol: Symbol,
    },
}

/// The entries this version understands.
fn read_entries(items: &Value) -> Vec<WatchlistEntry> {
    let mut seen = HashSet::new();
    let items = items.as_array().map_or(&[][..], Vec::as_slice);
    items
        .iter()
        .filter_map(|item| match item["type"].as_str()? {
            "section" => Some(WatchlistEntry::Section {
                title: item["title"].as_str()?.to_owned(),
            }),
            "symbol" => {
                let text = item["symbol"].as_str()?;
                // One that is written in another way here would not be found again.
                let symbol: Symbol = text
                    .parse()
                    .ok()
                    .filter(|s: &Symbol| s.to_string() == text)?;
                seen.insert(text)
                    .then_some(WatchlistEntry::Symbol { symbol })
            }
            _ => None,
        })
        .collect()
}

/// `entries` as JSON, without what the server would refuse.
fn write_entries(entries: &[WatchlistEntry]) -> Value {
    let mut seen = HashSet::new();
    entries
        .iter()
        .filter_map(|entry| match entry {
            WatchlistEntry::Section { title } => {
                let title: String = title
                    .chars()
                    .map(|c| if c.is_control() { ' ' } else { c })
                    .take(MAX_LENGTH)
                    .collect();
                Some(json!({"type": "section", "title": title}))
            }
            WatchlistEntry::Symbol { symbol } => {
                let symbol = symbol.to_string();
                (symbol.chars().count() <= MAX_LENGTH && seen.insert(symbol.clone()))
                    .then(|| json!({"type": "symbol", "symbol": symbol}))
            }
        })
        .collect()
}

/// The user's watchlist and chart layout, kept in step with the server and other
/// devices. Get it from [`Client::workspace`](crate::Client::workspace); it lasts
/// until the user signs out.
#[derive(Clone)]
pub struct Workspace {
    pub(super) engine: Arc<Engine<WorkspaceKind>>,
}

impl Workspace {
    /// The watchlist.
    pub fn watchlist(&self) -> Watchlist {
        Watchlist {
            view: View::new(&self.engine, WATCHLIST.to_owned()),
        }
    }

    /// The chart layout.
    pub fn layout(&self) -> Layout {
        Layout {
            view: View::new(&self.engine, LAYOUT.to_owned()),
        }
    }

    /// Sends unsaved changes now, e.g. before a sign-out. `false`: some could not
    /// be sent; they stay on this device.
    pub async fn flush(&self) -> bool {
        self.engine.flush().await
    }
}

/// The watchlist in one window.
pub struct Watchlist {
    view: View<WorkspaceKind>,
}

impl Watchlist {
    /// The entries to show now, in order; the default list when the user never
    /// changed it. While [`Watchlist::status`] is `Loading`, that is not known yet.
    pub fn entries(&self) -> Vec<WatchlistEntry> {
        read_entries(&self.view.content().unwrap_or_else(default_watchlist))
    }

    /// The user changed the list: `entries` is all of it. Changes from elsewhere
    /// that are not shown yet are not lost, nor are entries and fields of a newer
    /// app. A symbol that is listed twice stays where it is first.
    pub fn edit(&self, entries: Vec<WatchlistEntry>) {
        self.view.edit(false, |shown| {
            let default = default_watchlist();
            let stored = shown.unwrap_or(&default);
            let read = write_entries(&read_entries(stored));
            let next = write_entries(&entries);
            let new = rewrite(Some(&read), Some(&next), Some(stored))?;
            // A default that nobody changed is not stored, so that it can improve.
            (!json_equal(&new, stored)).then_some(new)
        });
    }

    /// Whether the list is saved.
    pub fn status(&self) -> SyncStatus {
        self.view.status()
    }

    /// Waits for news. `None`: the user signed out or the client was shut down.
    pub async fn next(&self) -> Option<DocumentEvent> {
        self.view.next().await
    }
}

/// The chart layout in one window: the split and what is on every chart.
pub struct Layout {
    view: View<WorkspaceKind>,
}

impl Layout {
    /// The layout to show now, as documented in `docs/api-workspace.md` ("Layout");
    /// the default when the user never changed it. While [`Layout::status`] is
    /// `Loading`, that is not known yet. With [`SyncStatus::Newer`] it is the last
    /// one this version could read.
    pub fn layout(&self) -> Value {
        self.view.content().unwrap_or_else(default_layout)
    }

    /// The user changed the layout. `layout` is what [`Layout::layout`] returned
    /// with only the user's changes made in it: fields, charts and values the app
    /// does not know have to stay. Changes from elsewhere that are not shown yet
    /// are not lost.
    pub fn edit(&self, layout: Value) {
        self.view.edit(false, |shown| {
            let same = match shown {
                Some(shown) => json_equal(shown, &layout),
                None => json_equal(&default_layout(), &layout),
            };
            (!same).then_some(layout)
        });
    }

    /// Whether the layout is saved.
    pub fn status(&self) -> SyncStatus {
        self.view.status()
    }

    /// Waits for news. `None`: the user signed out or the client was shut down.
    ///
    /// Take a change over only while the user is not busy with the charts.
    pub async fn next(&self) -> Option<DocumentEvent> {
        self.view.next().await
    }
}
