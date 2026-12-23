//! The user's Pine scripts (`docs/api-scripts.md`). All of them are on the device.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use candela_model::TimestampMs;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::engine::{Engine, Event, Kind, Merged, Remote, Summary, SyncStatus, What};
use crate::events::Queue;
use crate::http::{Request, Response};
use crate::libraries::ScriptKind;
use crate::stream::Topic;
use crate::{Result, random};

const COPY_SUFFIX: &str = " (conflict copy)";
/// Characters the server allows in a name.
const MAX_NAME: usize = 100;

/// What the server says about a script.
#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct Info {
    kind: Option<ScriptKind>,
    created_at: TimestampMs,
    updated_at: TimestampMs,
}

#[derive(Clone)]
pub(super) struct ScriptDocument;

impl Kind for ScriptDocument {
    const FOLDER: &'static str = "scripts";
    const ALL: bool = true;
    type Info = Info;

    fn topic() -> Topic {
        Topic::Scripts
    }

    fn empty() -> Option<Value> {
        None
    }

    fn list() -> Option<Request> {
        Some(Request::get(&["scripts"]))
    }

    fn read_list(res: &Response) -> Result<Vec<Summary>> {
        #[derive(Deserialize)]
        struct List {
            scripts: Vec<Item>,
        }
        #[derive(Deserialize)]
        struct Item {
            id: String,
            version: i64,
            deleted: bool,
        }
        let list: List = res.json()?;
        Ok(list
            .scripts
            .into_iter()
            .map(|item| Summary {
                key: item.id,
                version: item.version,
                deleted: item.deleted,
            })
            .collect())
    }

    fn get(key: &str) -> Request {
        Request::get(&["scripts", key])
    }

    fn put(key: &str, content: &Value) -> Result<Request> {
        Request::new(Method::PUT, &["scripts", key]).json(content)
    }

    fn delete(key: &str) -> Request {
        Request::new(Method::DELETE, &["scripts", key])
    }

    fn read(res: &Response) -> Result<Remote<Info>> {
        #[derive(Deserialize)]
        struct Document {
            name: String,
            source: String,
            version: i64,
            deleted: bool,
            #[serde(flatten)]
            info: Info,
        }
        let document: Document = res.json()?;
        Ok(Remote {
            version: document.version,
            content: (!document.deleted).then(|| content(&document.name, &document.source)),
            info: document.info,
        })
    }

    /// Nothing is ever lost: a change beats a delete, and when both sides changed
    /// the source, theirs stays here and ours becomes a script of its own.
    fn merge(
        base: Option<&Value>,
        local: Option<&Value>,
        remote: Option<&Value>,
        _undone: &BTreeSet<String>,
    ) -> Merged {
        let (Some(ours), Some(theirs)) = (local, remote) else {
            return Merged {
                local: local.or(remote).cloned(),
                copy: None,
            };
        };
        let base_name = base.map_or(name(theirs), name);
        let base_source = base.map_or("", source);
        let our_name = if name(ours) == base_name {
            name(theirs)
        } else {
            name(ours)
        };
        let changed = |script| source(script) != base_source;
        if changed(ours) && changed(theirs) && source(ours) != source(theirs) {
            let room = MAX_NAME - COPY_SUFFIX.len();
            let short: String = name(ours).chars().take(room).collect();
            return Merged {
                local: Some(theirs.clone()),
                copy: Some(content(&format!("{short}{COPY_SUFFIX}"), source(ours))),
            };
        }
        let text = if changed(ours) { ours } else { theirs };
        Merged {
            local: Some(content(our_name, source(text))),
            copy: None,
        }
    }
}

fn content(name: &str, source: &str) -> Value {
    json!({ "name": name, "source": source })
}

fn name(script: &Value) -> &str {
    script["name"].as_str().unwrap_or_default()
}

fn source(script: &Value) -> &str {
    script["source"].as_str().unwrap_or_default()
}

fn now() -> TimestampMs {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| d.as_millis().try_into().ok())
        .unwrap_or_default()
}

/// A Pine script of the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    /// Id.
    pub id: String,
    /// Name.
    pub name: String,
    /// Source.
    pub source: String,
    /// As the server read it from the last saved source; `None` before that.
    pub kind: Option<ScriptKind>,
    /// Version on the server, which publishing asks for; 0 before the first save.
    pub version: i64,
    /// UTC ms.
    pub created_at: TimestampMs,
    /// UTC ms.
    pub updated_at: TimestampMs,
}

/// News about the user's scripts.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ScriptEvent {
    /// A script is new or was changed, here or elsewhere.
    Changed {
        /// Its id.
        id: String,
    },
    /// A script was deleted, here or elsewhere.
    Removed {
        /// Its id.
        id: String,
    },
    /// The [`Scripts::status`] of a script is another one.
    Status {
        /// Its id.
        id: String,
    },
    /// This listener was too slow: read the list again.
    Reload,
}

/// The user's Pine scripts, kept in step with the server and other devices. Get it
/// from [`Client::scripts`](crate::Client::scripts); it lasts until the user signs
/// out. All calls answer at once from the copy on this device.
#[derive(Clone)]
pub struct Scripts {
    pub(super) engine: Arc<Engine<ScriptDocument>>,
}

fn script(id: &str, content: &Value, info: &Info, version: i64) -> Script {
    Script {
        id: id.to_owned(),
        name: name(content).to_owned(),
        source: source(content).to_owned(),
        kind: info.kind,
        version,
        created_at: info.created_at,
        updated_at: info.updated_at,
    }
}

impl Scripts {
    /// All scripts by name.
    pub fn list(&self) -> Vec<Script> {
        let mut scripts = self.engine.all(script);
        scripts.sort_by_cached_key(|s| (s.name.to_lowercase(), s.id.clone()));
        scripts
    }

    /// One script.
    pub fn get(&self, id: String) -> Option<Script> {
        self.engine.one(&id, |content, info, version| {
            script(&id, content, info, version)
        })
    }

    /// Adds a script and returns its id. An empty name is refused by the server.
    pub fn create(&self, name: String, source: String) -> Result<String> {
        let id = random::id()?;
        self.engine.edit(&id, 0, false, |_, info| {
            info.created_at = now();
            info.updated_at = info.created_at;
            (Some(content(&name, &source)), true)
        });
        Ok(id)
    }

    /// Changes a script; what is `None` stays. Nothing happens when it does not
    /// exist (any more). An editor that has not taken over a
    /// [`ScriptEvent::Changed`] yet would overwrite it.
    pub fn update(&self, id: String, name: Option<String>, source: Option<String>) {
        if self.get(id.clone()).is_none() {
            return;
        }
        self.engine.edit(&id, 0, false, |current, info| {
            let new = current.map(|current| {
                content(
                    name.as_deref().unwrap_or(self::name(current)),
                    source.as_deref().unwrap_or(self::source(current)),
                )
            });
            info.updated_at = now();
            (new, true)
        });
    }

    /// Deletes a script. Published versions of a library stay.
    pub fn delete(&self, id: String) {
        if self.get(id.clone()).is_some() {
            self.engine.edit(&id, 0, false, |_, _| (None, true));
        }
    }

    /// Whether a script is saved; `None` when there is no such script.
    pub fn status(&self, id: String) -> Option<SyncStatus> {
        self.engine.status(&id)
    }

    /// Follows changes of all scripts, the user's own on this device included.
    pub fn events(&self) -> ScriptEvents {
        ScriptEvents {
            events: self.engine.listen(),
        }
    }

    /// Sends unsaved changes now, e.g. before publishing or a sign-out. `false`:
    /// some could not be sent; they stay on this device.
    pub async fn flush(&self) -> bool {
        self.engine.flush().await
    }
}

/// Events of the user's scripts for one listener.
pub struct ScriptEvents {
    events: Arc<Queue<Event>>,
}

impl ScriptEvents {
    /// Waits for the next event. `None`: the user signed out or the client was
    /// shut down.
    pub async fn next(&self) -> Option<ScriptEvent> {
        let Event { key: id, what, .. } = self.events.next().await?;
        Some(match what {
            What::Changed => ScriptEvent::Changed { id },
            What::Removed => ScriptEvent::Removed { id },
            What::Status => ScriptEvent::Status { id },
            What::Lagged => ScriptEvent::Reload,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merge(base: Option<Value>, local: Option<Value>, remote: Option<Value>) -> Merged {
        ScriptDocument::merge(
            base.as_ref(),
            local.as_ref(),
            remote.as_ref(),
            &BTreeSet::new(),
        )
    }

    #[test]
    fn name_and_source_merge_on_their_own() {
        let merged = merge(
            Some(content("a", "1")),
            Some(content("ours", "1")),
            Some(content("a", "2")),
        );
        assert_eq!(merged.local, Some(content("ours", "2")));
        assert_eq!(merged.copy, None);
    }

    #[test]
    fn two_new_texts_are_both_kept() {
        let long = "ł".repeat(100);
        let merged = merge(
            Some(content("a", "1")),
            Some(content(&long, "ours")),
            Some(content("theirs", "theirs")),
        );
        assert_eq!(merged.local, Some(content("theirs", "theirs")));
        let copy = merged.copy.unwrap_or_default();
        assert_eq!(source(&copy), "ours");
        assert!(name(&copy).ends_with("ł (conflict copy)"));
        assert_eq!(name(&copy).chars().count(), 100);
        // The same text on both sides, or a first upload that was answered to
        // nobody, is no conflict.
        let merged = merge(None, Some(content("a", "x")), Some(content("a", "x")));
        assert_eq!(merged.copy, None);
    }

    #[test]
    fn a_change_beats_a_delete() {
        let (old, new) = (Some(content("a", "1")), Some(content("a", "2")));
        assert_eq!(merge(old.clone(), None, new.clone()).local, new);
        assert_eq!(merge(old, new.clone(), None).local, new);
    }
}
