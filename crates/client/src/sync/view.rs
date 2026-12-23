//! One document as one part of the app shows it.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::Value;

use super::engine::{Engine, Event, Kind, SyncStatus, What};
use super::json::same;
use crate::events::Queue;

/// News about a document that is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentEvent {
    /// It changed on another device or in another window: read it and show it. In
    /// the middle of a drag or while a dialog is open, finish that first; the
    /// change waits, and what the user does meanwhile is merged with it.
    Changed,
    /// Its status is another one.
    Status,
}

pub(super) struct View<K: Kind> {
    id: u64,
    key: String,
    /// What was read last: the user's changes are changes of this.
    shown: Mutex<Option<Value>>,
    events: Arc<Queue<Event>>,
    engine: Arc<Engine<K>>,
}

impl<K: Kind> View<K> {
    pub(super) fn new(engine: &Arc<Engine<K>>, key: String) -> Self {
        let events = engine.listen();
        engine.open(&key);
        Self {
            id: super::next_id(),
            key,
            shown: Mutex::new(None),
            events,
            engine: Arc::clone(engine),
        }
    }

    /// The document to show now.
    pub(super) fn content(&self) -> Option<Value> {
        let mut shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        *shown = self.engine.content(&self.key);
        shown.clone()
    }

    /// The user made `change` out of what is shown (`None`: nothing changed). News
    /// that is not shown yet is merged with it.
    pub(super) fn edit(&self, undo: bool, change: impl FnOnce(Option<&Value>) -> Option<Value>) {
        let mut shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(new) = change(shown.as_ref()) else {
            return;
        };
        let before = shown.replace(new.clone());
        self.engine
            .edit(&self.key, self.id, undo, move |current, _| {
                if same(current, before.as_ref()) {
                    return (Some(new), true);
                }
                let merged = K::merge(before.as_ref(), Some(&new), current, &BTreeSet::new()).local;
                let exact = same(merged.as_ref(), Some(&new));
                (merged, exact)
            });
    }

    pub(super) fn status(&self) -> SyncStatus {
        self.engine.status(&self.key).unwrap_or(SyncStatus::Loading)
    }

    pub(super) async fn next(&self) -> Option<DocumentEvent> {
        loop {
            let event = self.events.next().await?;
            match event.what {
                What::Lagged => return Some(DocumentEvent::Changed),
                _ if event.key != self.key || event.source == self.id => {}
                What::Changed | What::Removed => return Some(DocumentEvent::Changed),
                What::Status => return Some(DocumentEvent::Status),
            }
        }
    }
}

impl<K: Kind> Drop for View<K> {
    fn drop(&mut self) {
        self.engine.release(&self.key);
    }
}
