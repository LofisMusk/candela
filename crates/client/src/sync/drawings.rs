//! Drawings of every symbol (`docs/api-drawings.md`). The rules of the merge are
//! those of the web app (`apps/web/src/drawings/merge.ts`).

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use candela_model::Symbol;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::engine::{Engine, Kind, Merged, Remote, Summary, SyncStatus};
use super::json::{json_equal, same};
use super::view::{DocumentEvent, View};
use crate::Result;
use crate::http::{Request, Response};
use crate::stream::Topic;

#[derive(Clone)]
pub(super) struct DrawingKind;

impl Kind for DrawingKind {
    const FOLDER: &'static str = "drawings";
    const ALL: bool = false;
    type Info = ();

    fn topic() -> Topic {
        Topic::Drawings
    }

    fn empty() -> Option<Value> {
        Some(Value::Array(Vec::new()))
    }

    fn list() -> Option<Request> {
        Some(Request::get(&["drawings"]))
    }

    fn read_list(res: &Response) -> Result<Vec<Summary>> {
        #[derive(Deserialize)]
        struct List {
            symbols: Vec<Item>,
        }
        #[derive(Deserialize)]
        struct Item {
            symbol: String,
            version: i64,
        }
        let list: List = res.json()?;
        Ok(list
            .symbols
            .into_iter()
            .map(|item| Summary {
                key: item.symbol,
                version: item.version,
                deleted: false,
            })
            .collect())
    }

    fn get(key: &str) -> Request {
        Request::get(&["drawings", key])
    }

    fn put(key: &str, content: &Value) -> Result<Request> {
        Request::new(Method::PUT, &["drawings", key]).json(&json!({ "drawings": content }))
    }

    fn delete(key: &str) -> Request {
        Request::new(Method::DELETE, &["drawings", key])
    }

    fn read(res: &Response) -> Result<Remote<()>> {
        #[derive(Deserialize)]
        struct Document {
            version: i64,
            drawings: Vec<Value>,
        }
        let document: Document = res.json()?;
        Ok(Remote {
            version: document.version,
            content: Some(document.drawings.into()),
            info: (),
        })
    }

    fn merge(
        base: Option<&Value>,
        local: Option<&Value>,
        remote: Option<&Value>,
        undone: &BTreeSet<String>,
    ) -> Merged {
        Merged {
            local: Some(merge(list(base), list(local), list(remote), undone).into()),
            copy: None,
        }
    }

    fn parts(before: Option<&Value>, after: Option<&Value>) -> Vec<String> {
        let (old, new) = (by_id(list(before)), by_id(list(after)));
        let mut ids: BTreeSet<&str> = old.keys().copied().collect();
        ids.extend(new.keys());
        ids.into_iter()
            .filter(|id| !same(old.get(id).copied(), new.get(id).copied()))
            .map(str::to_owned)
            .collect()
    }
}

fn list(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn id(drawing: &Value) -> &str {
    drawing["id"].as_str().unwrap_or_default()
}

fn by_id(drawings: &[Value]) -> HashMap<&str, &Value> {
    drawings.iter().map(|d| (id(d), d)).collect()
}

/// Three-way merge by drawing. When both sides changed one, `local` wins, except
/// for `undone` drawings: going back must never take away something newer, nor
/// bring back what was deleted elsewhere. In the order of `remote`, then what
/// only `local` has.
fn merge(
    base: &[Value],
    local: &[Value],
    remote: &[Value],
    undone: &BTreeSet<String>,
) -> Vec<Value> {
    let (in_base, in_local, in_remote) = (by_id(base), by_id(local), by_id(remote));
    let mut out = Vec::new();
    for theirs in remote {
        let was = in_base.get(id(theirs)).copied();
        let touched = !same(was, Some(theirs));
        match in_local.get(id(theirs)).copied() {
            Some(ours) if same(was, Some(ours)) => out.push(theirs.clone()),
            Some(ours) if touched && undone.contains(id(ours)) => {
                let kept = was.and_then(|was| rebase(was, ours, theirs));
                out.push(kept.unwrap_or_else(|| theirs.clone()));
            }
            Some(ours) => out.push(ours.clone()),
            // Created elsewhere, or deleted here and changed there.
            None if touched => out.push(theirs.clone()),
            None => {}
        }
    }
    for ours in local {
        if in_remote.contains_key(id(ours)) {
            continue;
        }
        let keep = match in_base.get(id(ours)) {
            // Created here.
            None => true,
            // Deleted elsewhere.
            Some(was) => !json_equal(was, ours) && !undone.contains(id(ours)),
        };
        if keep {
            out.push(ours.clone());
        }
    }
    out
}

/// The change `from` → `to` made to `current`, which somebody else changed too:
/// only the members that still have their value of `from`. `None`: nothing of the
/// change is left.
fn rebase(from: &Value, to: &Value, current: &Value) -> Option<Value> {
    let (from, to) = (from.as_object()?, to.as_object()?);
    let mut out = current.as_object()?.clone();
    let mut changed = false;
    let mut members: BTreeSet<&String> = from.keys().collect();
    members.extend(to.keys());
    for name in members {
        let (a, b, c) = (from.get(name), to.get(name), current.get(name));
        if same(a, b) {
            continue;
        }
        let objects = [a, b, c].map(|v| v.is_some_and(Value::is_object));
        if name == "style" && objects == [true; 3] {
            let (Some(a), Some(b), Some(c)) = (a, b, c) else {
                continue;
            };
            let Some(inner) = rebase(a, b, c) else {
                continue;
            };
            out.insert(name.clone(), inner);
        } else if same(a, c) {
            set(&mut out, name, b);
        } else {
            continue;
        }
        changed = true;
    }
    changed.then_some(Value::Object(out))
}

fn set(object: &mut Map<String, Value>, name: &str, value: Option<&Value>) {
    match value {
        Some(value) => object.insert(name.to_owned(), value.clone()),
        None => object.remove(name),
    };
}

/// The user's drawings, kept in step with the server and other devices. Get it
/// from [`Client::drawings`](crate::Client::drawings); it lasts until the user
/// signs out.
#[derive(Clone)]
pub struct Drawings {
    pub(super) engine: Arc<Engine<DrawingKind>>,
}

impl Drawings {
    /// Shows the drawings of a symbol: what this device has at once, then news
    /// from the server. Dropping the result stops following it; unsaved changes
    /// are sent all the same.
    pub fn open(&self, symbol: Symbol) -> SymbolDrawings {
        let view = View::new(&self.engine, symbol.to_string());
        SymbolDrawings { symbol, view }
    }

    /// Sends unsaved changes now, e.g. before a sign-out. `false`: some could not
    /// be sent; they stay on this device.
    pub async fn flush(&self) -> bool {
        self.engine.flush().await
    }
}

/// The drawings of one symbol on one chart.
pub struct SymbolDrawings {
    symbol: Symbol,
    view: View<DrawingKind>,
}

impl SymbolDrawings {
    /// The symbol.
    pub fn symbol(&self) -> Symbol {
        self.symbol.clone()
    }

    /// The drawings to show now, as documented under "The drawing format". Give
    /// all of them back in [`SymbolDrawings::edit`], also those the chart skipped.
    pub fn drawings(&self) -> Vec<Value> {
        list(self.view.content().as_ref()).to_vec()
    }

    /// The user changed the drawings: `drawings` are all the chart has now.
    /// Changes from elsewhere that the chart does not show yet are not lost.
    /// `undo`: by an undo or redo, which gives way to other devices.
    pub fn edit(&self, drawings: Vec<Value>, undo: bool) {
        self.view.edit(undo, |_| Some(Value::Array(drawings)));
    }

    /// Whether the drawings are saved.
    pub fn status(&self) -> SyncStatus {
        self.view.status()
    }

    /// Waits for news. `None`: the user signed out or the client was shut down.
    pub async fn next(&self) -> Option<DocumentEvent> {
        self.view.next().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(id: &str, price: i64) -> Value {
        json!({"id": id, "kind": "horizontal_line", "points": [{"time": 1, "price": price}], "style": {}})
    }

    fn red(id: &str, price: i64) -> Value {
        let mut drawing = d(id, price);
        drawing["style"] = json!({"color": "red"});
        drawing
    }

    fn plain(base: &[Value], local: &[Value], remote: &[Value]) -> Vec<Value> {
        merge(base, local, remote, &BTreeSet::new())
    }

    fn after_undo(base: &[Value], local: &[Value], remote: &[Value]) -> Vec<Value> {
        merge(base, local, remote, &BTreeSet::from(["a".to_owned()]))
    }

    #[test]
    fn each_side_keeps_its_change_and_ours_wins_when_both_changed() {
        let base = [d("ours", 1), d("theirs", 1), d("both", 1), d("none", 1)];
        let local = [d("ours", 11), d("theirs", 1), d("both", 12), d("none", 1)];
        let remote = [d("ours", 1), d("theirs", 21), d("both", 22), d("none", 1)];
        assert_eq!(
            plain(&base, &local, &remote),
            [d("ours", 11), d("theirs", 21), d("both", 12), d("none", 1)]
        );
    }

    #[test]
    fn a_change_beats_a_delete_on_either_side() {
        let base = [d("untouched", 1), d("edited", 1)];
        let changed = [d("untouched", 1), d("edited", 9), d("new", 1)];
        let kept = [d("edited", 9), d("new", 1)];
        assert_eq!(plain(&base, &changed, &[]), kept);
        assert_eq!(plain(&base, &[], &changed), kept);
    }

    #[test]
    fn the_order_is_theirs_then_what_only_we_have() {
        let local = [d("l2", 1), d("x", 1), d("l1", 1)];
        let remote = [d("r1", 1), d("x", 1), d("r2", 1)];
        let merged = plain(&[], &local, &remote);
        let ids: Vec<_> = merged.iter().map(id).collect();
        assert_eq!(ids, ["r1", "x", "r2", "l2", "l1"]);
    }

    #[test]
    fn an_undo_gives_way_to_other_devices() {
        // They moved it, the undo took the colour away: both.
        assert_eq!(
            after_undo(&[red("a", 1)], &[d("a", 1)], &[red("a", 5)]),
            [d("a", 5)]
        );
        // The same member: theirs.
        assert_eq!(
            after_undo(&[d("a", 2)], &[d("a", 1)], &[d("a", 5)]),
            [d("a", 5)]
        );
        // Deleted elsewhere stays deleted.
        assert_eq!(
            after_undo(&[d("a", 2)], &[d("a", 1)], &[]),
            Vec::<Value>::new()
        );
        // What this device had deleted comes back.
        assert_eq!(
            after_undo(&[], &[d("a", 1)], &[d("b", 1)]),
            [d("b", 1), d("a", 1)]
        );
        // Nobody else touched it: a change like any other.
        assert_eq!(
            after_undo(&[d("a", 2)], &[d("a", 1)], &[d("a", 2), d("b", 1)]),
            [d("a", 1), d("b", 1)]
        );
    }
}
