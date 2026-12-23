//! Keeps versioned JSON documents in step with the server.
//!
//! Every document has a `base` (what the server had as `version`) and a `local`
//! copy (what the app shows). When they differ there is something to send: a
//! `PUT` or `DELETE` with `If-Match`, a moment after the last change. `412` means
//! somebody else was faster: fetch, merge, try again. The merge rules belong to
//! the kind of document, everything else is here.
//!
//! One task per document that has something to do, so its requests never overlap
//! and a slow one holds up no other document. All state is behind one lock that
//! is never held while waiting.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::runtime::Handle;
use tokio::sync::{Notify, Semaphore, watch};
use tokio::time::{Instant, sleep_until};

use super::json::same;
use super::store::Folder;
use crate::error::ErrorCode;
use crate::events::{Listeners, Overflow, Queue};
use crate::http::{Request, Response};
use crate::session::Session;
use crate::stream::{Notice, Timing, Topic, TopicSubscription};
use crate::{Error, Result, random};

/// Conflicts in a row before a save waits.
const MAX_CONFLICTS: u32 = 3;
/// Requests at the same time, e.g. for the first copy of every script.
const PARALLEL: usize = 4;
/// Events one listener may be behind.
const QUEUE: usize = 256;
/// Fetch whatever version there is.
const ANY: i64 = i64::MAX;

/// Whether a document has reached the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncStatus {
    /// There is no copy on this device, and the server has not answered yet.
    Loading,
    /// The server has everything.
    Saved,
    /// Changes are on their way.
    Unsaved,
    /// The server cannot be reached or is busy. Changes stay on this device, and
    /// the client tries again by itself.
    Retrying {
        /// The reason, for people.
        message: String,
    },
    /// The server does not take the document (too large, invalid, a limit). It
    /// stays on this device and is sent again after the next change.
    Refused {
        /// The reason, for people.
        message: String,
    },
    /// A newer version of the app wrote it in a way this one would misread. It is
    /// neither shown nor overwritten: tell the user to update.
    Newer,
}

/// A document as the server has it.
pub(super) struct Remote<I> {
    /// 0: the server has none.
    pub(super) version: i64,
    /// `None`: deleted.
    pub(super) content: Option<Value>,
    pub(super) info: I,
}

/// A document in the server's list.
pub(super) struct Summary {
    pub(super) key: String,
    pub(super) version: i64,
    pub(super) deleted: bool,
}

/// The result of a merge.
pub(super) struct Merged {
    /// `None`: deleted.
    pub(super) local: Option<Value>,
    /// What could not be merged, as a new document.
    pub(super) copy: Option<Value>,
}

/// A kind of document: its endpoints and how two changes become one.
pub(super) trait Kind: Clone + Send + Sync + 'static {
    /// Folder of the offline copies.
    const FOLDER: &'static str;
    /// The device has all documents, not only those that were opened.
    const ALL: bool;
    /// What the server says about a document besides its content.
    type Info: Clone + Default + Serialize + DeserializeOwned + Send + Sync;

    fn topic() -> Topic;
    /// The content of a document the server does not have.
    fn empty() -> Option<Value>;
    /// Lists the versions of all documents; `None`: there is no such request.
    fn list() -> Option<Request>;
    fn read_list(res: &Response) -> Result<Vec<Summary>>;
    fn get(key: &str) -> Request;
    fn put(key: &str, content: &Value) -> Result<Request>;
    fn delete(key: &str) -> Request;
    fn read(res: &Response) -> Result<Remote<Self::Info>>;
    /// `local` and `remote` both differ from `base`. `undone`: see `parts`.
    fn merge(
        base: Option<&Value>,
        local: Option<&Value>,
        remote: Option<&Value>,
        undone: &BTreeSet<String>,
    ) -> Merged;
    /// Names of the parts in which two contents differ, to remember which of them
    /// were last changed by an undo.
    fn parts(_before: Option<&Value>, _after: Option<&Value>) -> Vec<String> {
        Vec::new()
    }
    /// Whether this version of the app understands the content.
    fn readable(_content: &Value) -> bool {
        true
    }
}

/// A document on this device, as it is stored.
#[derive(Clone, Serialize, Deserialize)]
#[serde(bound = "")]
struct Entry<K: Kind> {
    /// 0: the server has none.
    version: i64,
    base: Option<Value>,
    /// `None`: deleted here.
    local: Option<Value>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    undone: BTreeSet<String>,
    #[serde(default)]
    info: K::Info,
}

impl<K: Kind> Entry<K> {
    fn is_dirty(&self) -> bool {
        !same(self.base.as_ref(), self.local.as_ref())
    }

    /// Neither side has it any more.
    fn is_gone(&self) -> bool {
        self.base.is_none() && self.local.is_none()
    }
}

#[derive(Serialize)]
#[serde(bound = "")]
struct FileOut<'a, K: Kind> {
    format: u32,
    key: &'a str,
    #[serde(flatten)]
    entry: &'a Entry<K>,
}

#[derive(Deserialize)]
#[serde(bound = "")]
struct FileIn<K: Kind> {
    format: u32,
    key: String,
    #[serde(flatten)]
    entry: Entry<K>,
}

const FORMAT: u32 = 1;

struct Doc<K: Kind> {
    entry: Entry<K>,
    /// There is a copy from the server or from the last start.
    known: bool,
    /// Handles that show it.
    open: usize,
    /// `Retrying`, `Refused` or `Newer`.
    problem: Option<SyncStatus>,
    /// As last told.
    status: SyncStatus,
    /// The server has at least this version: fetch it.
    fetch: Option<i64>,
    /// When to send; pushed back by every change.
    due: Instant,
    /// No requests before this.
    pause: Option<Instant>,
    retry: Duration,
    conflicts: u32,
    /// A task works on it.
    busy: bool,
    wake: Arc<Notify>,
}

impl<K: Kind> Doc<K> {
    fn new(entry: Entry<K>, known: bool, timing: Timing) -> Self {
        let mut doc = Self {
            entry,
            known,
            open: 0,
            problem: None,
            status: SyncStatus::Loading,
            fetch: None,
            due: Instant::now(),
            pause: None,
            retry: timing.retry_min,
            conflicts: 0,
            busy: false,
            wake: Arc::new(Notify::new()),
        };
        doc.status = doc.current_status();
        doc
    }

    fn absent(timing: Timing) -> Self {
        let entry = Entry {
            version: 0,
            base: K::empty(),
            local: K::empty(),
            undone: BTreeSet::new(),
            info: K::Info::default(),
        };
        Self::new(entry, false, timing)
    }

    fn current_status(&self) -> SyncStatus {
        match &self.problem {
            Some(problem) => problem.clone(),
            None if self.entry.is_dirty() => SyncStatus::Unsaved,
            None if self.known => SyncStatus::Saved,
            None => SyncStatus::Loading,
        }
    }

    /// Changes of the user must not be sent now.
    fn is_blocked(&self) -> bool {
        matches!(
            self.problem,
            Some(SyncStatus::Refused { .. } | SyncStatus::Newer)
        )
    }

    /// The server's copy matters also without a change here.
    fn is_wanted(&self) -> bool {
        K::ALL || self.open > 0 || self.entry.is_dirty()
    }

    fn settle(&mut self, timing: Timing) {
        self.known = true;
        self.pause = None;
        self.retry = timing.retry_min;
        if matches!(self.problem, Some(SyncStatus::Retrying { .. })) || !self.entry.is_dirty() {
            self.problem = None;
        }
        if !self.entry.is_dirty() {
            self.entry.undone.clear();
            self.conflicts = 0;
        }
    }

    fn back_off(&mut self, message: String, at_least: Option<u64>, timing: Timing) {
        let wait = self.retry.max(Duration::from_secs(at_least.unwrap_or(0)));
        self.pause = Some(Instant::now() + wait);
        self.retry = (self.retry * 2).min(timing.retry_max);
        self.problem = Some(SyncStatus::Retrying { message });
    }
}

struct State<K: Kind> {
    docs: HashMap<String, Doc<K>>,
    closed: bool,
    /// Documents whose copy on the disk is out of date.
    unwritten: HashSet<String>,
    writing: bool,
}

/// What happened to a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum What {
    /// Its content, not necessarily elsewhere: see [`Event::source`].
    Changed,
    Removed,
    Status,
    /// Events were lost; it may concern any document.
    Lagged,
}

#[derive(Debug, Clone)]
pub(super) struct Event {
    pub(super) key: String,
    pub(super) what: What,
    /// The handle whose user made the change; 0 for changes made elsewhere.
    pub(super) source: u64,
}

impl Overflow for Event {
    fn droppable(&self) -> bool {
        true
    }

    fn lagged() -> Option<Self> {
        Some(Self {
            key: String::new(),
            what: What::Lagged,
            source: 0,
        })
    }
}

/// What the task of a document does next.
enum Step {
    Done,
    Wait(Instant, Arc<Notify>),
    Fetch(Request),
    /// With the content it carries.
    Send(Request, Option<Value>),
}

pub(super) struct Engine<K: Kind> {
    session: Arc<Session>,
    /// The session the documents belong to: nothing is sent in a later one.
    ended: u64,
    handle: Handle,
    timing: Timing,
    folder: Option<Arc<Folder>>,
    state: Mutex<State<K>>,
    listeners: Listeners<Event>,
    slots: Semaphore,
    /// Counts whatever `flush` and `stored` may wait for.
    progress: watch::Sender<u64>,
    /// Ends `run` when the engine is dropped.
    _notices: TopicSubscription,
}

impl<K: Kind> Engine<K> {
    /// Starts with the copies in `folder`. Reads files.
    pub(super) fn start(
        session: Arc<Session>,
        ended: u64,
        handle: Handle,
        timing: Timing,
        folder: Option<Folder>,
        notices: TopicSubscription,
    ) -> Arc<Self> {
        let stored = folder.as_ref().map(Folder::load::<FileIn<K>>);
        let docs = stored
            .into_iter()
            .flatten()
            .filter(|file| file.format == FORMAT)
            .map(|file| (file.key, Doc::new(file.entry, true, timing)))
            .collect();
        let queue = notices.queue();
        let engine = Arc::new(Self {
            session,
            ended,
            handle,
            timing,
            folder: folder.map(Arc::new),
            state: Mutex::new(State {
                docs,
                closed: false,
                unwritten: HashSet::new(),
                writing: false,
            }),
            listeners: Listeners::default(),
            slots: Semaphore::new(PARALLEL),
            progress: watch::Sender::new(0),
            _notices: notices,
        });
        {
            let mut state = engine.state();
            let dirty = keys(&state, |doc| doc.entry.is_dirty());
            for key in dirty {
                engine.kick(&mut state, &key);
            }
        }
        engine
            .handle
            .spawn(Self::run(Arc::downgrade(&engine), queue));
        engine
    }

    fn state(&self) -> MutexGuard<'_, State<K>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Follows the server until the session ends or the engine is dropped.
    async fn run(engine: Weak<Self>, notices: Arc<Queue<Notice>>) {
        let timing = match engine.upgrade() {
            Some(engine) => engine.timing,
            None => return,
        };
        let mut compare_at = Some(Instant::now());
        let mut wait = timing.retry_min;
        loop {
            let notice = tokio::select! {
                notice = notices.next() => notice,
                () = sleep_until(compare_at.unwrap_or_else(Instant::now)), if compare_at.is_some() => {
                    let Some(engine) = engine.upgrade() else { return };
                    compare_at = match engine.compare().await {
                        Ok(()) => None,
                        Err(err) => {
                            tracing::debug!(error = %err, kind = K::FOLDER, "cannot compare versions");
                            let at = Instant::now() + wait;
                            wait = (wait * 2).min(timing.retry_max);
                            Some(at)
                        }
                    };
                    continue;
                }
            };
            let Some(engine) = engine.upgrade() else {
                return;
            };
            match notice {
                None => return engine.close(),
                Some(Notice::Subscribed | Notice::Lagged) => {
                    compare_at = Some(Instant::now());
                    wait = timing.retry_min;
                }
                Some(Notice::Document {
                    key,
                    version,
                    deleted,
                }) => engine.announced(&key, version, deleted),
                Some(notice) => tracing::debug!(?notice, kind = K::FOLDER, "no live notices"),
            }
        }
    }

    /// The session is over: ends the handles. What is unsaved stays on the disk.
    pub(super) fn close(&self) {
        let mut state = self.state();
        state.closed = true;
        for doc in state.docs.values() {
            doc.wake.notify_one();
        }
        drop(state);
        self.listeners.close();
        self.bump();
    }

    fn bump(&self) {
        self.progress.send_modify(|n| *n = n.wrapping_add(1));
    }

    // ---- For the handles ----

    pub(super) fn listen(&self) -> Arc<Queue<Event>> {
        let queue = self.listeners.add(QUEUE);
        // `close` may have run already.
        if self.state().closed {
            queue.close();
        }
        queue
    }

    /// Something shows the document: its copy is fetched and kept current.
    pub(super) fn open(self: &Arc<Self>, key: &str) {
        let mut state = self.state();
        let timing = self.timing;
        let doc = state
            .docs
            .entry(key.to_owned())
            .or_insert_with(|| Doc::absent(timing));
        doc.open += 1;
        doc.fetch = Some(ANY);
        self.kick(&mut state, key);
    }

    pub(super) fn release(&self, key: &str) {
        if let Some(doc) = self.state().docs.get_mut(key) {
            doc.open = doc.open.saturating_sub(1);
        }
    }

    pub(super) fn content(&self, key: &str) -> Option<Value> {
        self.state().docs.get(key)?.entry.local.clone()
    }

    pub(super) fn status(&self, key: &str) -> Option<SyncStatus> {
        self.state().docs.get(key).map(Doc::current_status)
    }

    /// Every document that exists here, in no order.
    pub(super) fn all<T>(&self, read: impl Fn(&str, &Value, &K::Info, i64) -> T) -> Vec<T> {
        self.state()
            .docs
            .iter()
            .filter_map(|(key, doc)| {
                let content = doc.entry.local.as_ref()?;
                Some(read(key, content, &doc.entry.info, doc.entry.version))
            })
            .collect()
    }

    pub(super) fn one<T>(
        &self,
        key: &str,
        read: impl FnOnce(&Value, &K::Info, i64) -> T,
    ) -> Option<T> {
        let state = self.state();
        let entry = &state.docs.get(key)?.entry;
        Some(read(entry.local.as_ref()?, &entry.info, entry.version))
    }

    /// The user changed a document. `change` gets the current content and returns
    /// the new one, and whether it is exactly what the user made (else the handle
    /// `source` has to show it).
    pub(super) fn edit(
        self: &Arc<Self>,
        key: &str,
        source: u64,
        undo: bool,
        change: impl FnOnce(Option<&Value>, &mut K::Info) -> (Option<Value>, bool),
    ) {
        let mut state = self.state();
        if state.closed {
            return;
        }
        let timing = self.timing;
        let doc = state
            .docs
            .entry(key.to_owned())
            .or_insert_with(|| Doc::absent(timing));
        let before = doc.entry.local.take();
        let (local, exact) = change(before.as_ref(), &mut doc.entry.info);
        for part in K::parts(before.as_ref(), local.as_ref()) {
            if undo {
                doc.entry.undone.insert(part);
            } else {
                doc.entry.undone.remove(&part);
            }
        }
        let changed = !same(before.as_ref(), local.as_ref());
        doc.entry.local = local;
        // The new content may be fine.
        if matches!(doc.problem, Some(SyncStatus::Refused { .. })) {
            doc.problem = None;
        }
        doc.due = Instant::now() + timing.debounce;
        if changed || !exact {
            self.tell_changed(doc, key, if exact { source } else { 0 });
        }
        self.write_soon(&mut state, key);
        self.kick(&mut state, key);
        self.publish(&mut state, key);
    }

    /// Sends what is unsaved without waiting; done when the server has everything
    /// (`true`) or cannot take it now.
    pub(super) async fn flush(self: &Arc<Self>) -> bool {
        let mut progress = self.progress.subscribe();
        {
            let mut state = self.state();
            for key in keys(&state, |doc| doc.entry.is_dirty()) {
                if let Some(doc) = state.docs.get_mut(&key) {
                    doc.due = Instant::now();
                    doc.pause = None;
                }
                self.kick(&mut state, &key);
            }
        }
        loop {
            progress.borrow_and_update();
            {
                let state = self.state();
                let mut dirty = state.docs.values().filter(|d| d.entry.is_dirty());
                if state.closed || dirty.clone().all(|d| !d.busy || d.pause.is_some()) {
                    return dirty.next().is_none();
                }
            }
            if progress.changed().await.is_err() {
                return false;
            }
        }
    }

    /// Waits until the disk has all changes.
    pub(super) async fn stored(&self) {
        let mut progress = self.progress.subscribe();
        while self.state().writing {
            if progress.changed().await.is_err() {
                return;
            }
        }
    }

    // ---- News from the server ----

    /// Compares all versions with the server's.
    async fn compare(self: &Arc<Self>) -> Result<()> {
        let on_server = match K::list() {
            None => None,
            Some(req) => {
                let res = self.session.call(self.ended, req).await?;
                let list = K::read_list(&res)?;
                Some(
                    list.into_iter()
                        .map(|s| (s.key.clone(), s))
                        .collect::<HashMap<_, _>>(),
                )
            }
        };
        let mut state = self.state();
        if state.closed {
            return Ok(());
        }
        for key in keys(&state, |_| true) {
            let Some(doc) = state.docs.get_mut(&key) else {
                continue;
            };
            let dirty = doc.entry.is_dirty();
            let differs = match &on_server {
                None => true,
                Some(list) => match list.get(&key) {
                    Some(s) if K::ALL && s.deleted && !dirty && s.version > doc.entry.version => {
                        self.forget(&mut state, &key);
                        continue;
                    }
                    Some(s) => s.version != doc.entry.version,
                    // The server knew it and does not any more (restored from a
                    // backup): this copy goes there again.
                    None if K::ALL && doc.entry.version > 0 => {
                        doc.entry.version = 0;
                        doc.entry.base = K::empty();
                        self.write_soon(&mut state, &key);
                        self.kick(&mut state, &key);
                        self.publish(&mut state, &key);
                        continue;
                    }
                    None => doc.entry.version != 0,
                },
            };
            if differs && doc.is_wanted() {
                doc.fetch = Some(ANY);
            }
            doc.pause = None;
            self.kick(&mut state, &key);
        }
        if K::ALL {
            for summary in on_server.into_iter().flatten().map(|(_, s)| s) {
                if !summary.deleted && !state.docs.contains_key(&summary.key) {
                    self.fetch_new(&mut state, &summary.key);
                }
            }
        }
        Ok(())
    }

    fn fetch_new(self: &Arc<Self>, state: &mut State<K>, key: &str) {
        let mut doc = Doc::absent(self.timing);
        doc.fetch = Some(ANY);
        state.docs.insert(key.to_owned(), doc);
        self.kick(state, key);
    }

    /// Somebody wrote a document, often this client itself.
    fn announced(self: &Arc<Self>, key: &str, version: i64, deleted: bool) {
        let mut state = self.state();
        let Some(doc) = state.docs.get_mut(key) else {
            if K::ALL && !deleted {
                self.fetch_new(&mut state, key);
            }
            return;
        };
        if version <= doc.entry.version || !doc.is_wanted() {
            return;
        }
        doc.fetch = Some(version.max(doc.fetch.unwrap_or(0)));
        self.kick(&mut state, key);
    }

    // ---- The task of a document ----

    /// Makes sure that somebody works on the document.
    fn kick(self: &Arc<Self>, state: &mut State<K>, key: &str) {
        let closed = state.closed;
        let Some(doc) = state.docs.get_mut(key) else {
            return;
        };
        if doc.busy {
            doc.wake.notify_one();
        } else if !closed {
            doc.busy = true;
            self.handle.spawn(Arc::clone(self).work(key.to_owned()));
        }
    }

    async fn work(self: Arc<Self>, key: String) {
        loop {
            match self.step(&key) {
                Step::Done => return,
                Step::Wait(until, wake) => {
                    tokio::select! {
                        () = sleep_until(until) => {}
                        () = wake.notified() => {}
                    }
                }
                Step::Fetch(req) => {
                    let result = self.call(req).await;
                    self.fetched(&key, result);
                }
                Step::Send(req, sent) => {
                    let result = self.call(req).await;
                    self.sent(&key, sent.as_ref(), result);
                }
            }
        }
    }

    async fn call(&self, req: Request) -> Result<Response> {
        let _slot = self.slots.acquire().await.map_err(|_| Error::ShutDown)?;
        self.session.call(self.ended, req).await
    }

    fn step(self: &Arc<Self>, key: &str) -> Step {
        let mut state = self.state();
        let step = self.next_step(&mut state, key);
        if matches!(step, Step::Done)
            && let Some(doc) = state.docs.get_mut(key)
        {
            doc.busy = false;
            if K::ALL && doc.entry.is_gone() {
                self.forget(&mut state, key);
            }
        }
        drop(state);
        self.bump();
        step
    }

    fn next_step(self: &Arc<Self>, state: &mut State<K>, key: &str) -> Step {
        let closed = state.closed;
        let Some(doc) = state.docs.get_mut(key) else {
            return Step::Done;
        };
        doc.fetch = doc.fetch.filter(|version| *version > doc.entry.version);
        let send = doc.entry.is_dirty() && !doc.is_blocked();
        if closed || (doc.fetch.is_none() && !send) {
            return Step::Done;
        }
        let now = Instant::now();
        doc.pause = doc.pause.filter(|until| *until > now);
        if let Some(until) = doc.pause {
            return Step::Wait(until, Arc::clone(&doc.wake));
        }
        let version = doc.entry.version;
        if doc.fetch.take().is_some() {
            let req = K::get(key);
            // After a conflict the versions are not trusted.
            return Step::Fetch(if version > 0 && doc.conflicts == 0 {
                req.if_none_match(version)
            } else {
                req
            });
        }
        if doc.due > now {
            return Step::Wait(doc.due, Arc::clone(&doc.wake));
        }
        let local = doc.entry.local.clone();
        let req = match &local {
            Some(content) => K::put(key, content),
            None => Ok(K::delete(key)),
        };
        match req {
            Ok(req) => Step::Send(req.if_match(version), local),
            Err(err) => {
                doc.problem = Some(SyncStatus::Refused {
                    message: err.user_message(),
                });
                self.publish(state, key);
                Step::Done
            }
        }
    }

    fn fetched(self: &Arc<Self>, key: &str, result: Result<Response>) {
        let mut state = self.state();
        if state.closed {
            return;
        }
        let Some(doc) = state.docs.get_mut(key) else {
            return;
        };
        let remote = match result {
            Ok(res) if res.is_unchanged() => {
                doc.settle(self.timing);
                self.publish(&mut state, key);
                return;
            }
            Ok(res) => K::read(&res),
            Err(Error::Api(err)) if err.status == 404 => {
                // Never there, or lost by the server: then this copy goes again.
                doc.entry.version = 0;
                doc.entry.base = K::empty();
                doc.settle(self.timing);
                self.write_soon(&mut state, key);
                self.publish(&mut state, key);
                return;
            }
            Err(err) => Err(err),
        };
        match remote {
            Ok(remote) => self.adopt(&mut state, key, remote),
            Err(err) => {
                let wanted = doc.is_wanted();
                self.failed(doc, &err);
                if wanted && doc.pause.is_some() {
                    doc.fetch = Some(ANY);
                } else if !wanted {
                    doc.pause = None;
                    doc.problem = None;
                }
                self.publish(&mut state, key);
            }
        }
    }

    /// Takes the server's document as the new base and merges what is unsaved.
    fn adopt(self: &Arc<Self>, state: &mut State<K>, key: &str, remote: Remote<K::Info>) {
        let Some(doc) = state.docs.get_mut(key) else {
            return;
        };
        if remote.content.as_ref().is_some_and(|c| !K::readable(c)) {
            doc.known = true;
            doc.problem = Some(SyncStatus::Newer);
            self.publish(state, key);
            return;
        }
        if doc.problem == Some(SyncStatus::Newer) {
            doc.problem = None;
        }
        let entry = &mut doc.entry;
        let (local, copy) = if !entry.is_dirty() {
            (remote.content.clone(), None)
        } else if same(entry.base.as_ref(), remote.content.as_ref())
            || same(entry.local.as_ref(), remote.content.as_ref())
        {
            (entry.local.take(), None)
        } else {
            let merged = K::merge(
                entry.base.as_ref(),
                entry.local.as_ref(),
                remote.content.as_ref(),
                &entry.undone,
            );
            (merged.local, merged.copy)
        };
        let before = std::mem::replace(&mut entry.local, local);
        entry.base = remote.content;
        entry.version = remote.version;
        entry.info = remote.info;
        doc.settle(self.timing);
        if !same(before.as_ref(), doc.entry.local.as_ref()) {
            self.tell_changed(doc, key, 0);
        }
        self.write_soon(state, key);
        self.publish(state, key);
        if let Some(copy) = copy {
            self.keep_copy(state, copy);
        }
    }

    /// Stores what a merge could not keep in place as a new document.
    fn keep_copy(self: &Arc<Self>, state: &mut State<K>, content: Value) {
        let key = match random::id() {
            Ok(key) => key,
            Err(err) => {
                tracing::error!(error = %err, "a conflicting change was lost");
                return;
            }
        };
        let mut doc = Doc::absent(self.timing);
        doc.known = true;
        doc.entry.local = Some(content);
        self.tell_changed(&doc, &key, 0);
        state.docs.insert(key.clone(), doc);
        self.write_soon(state, &key);
        self.kick(state, &key);
        self.publish(state, &key);
    }

    fn sent(self: &Arc<Self>, key: &str, sent: Option<&Value>, result: Result<Response>) {
        let mut state = self.state();
        // Too late to note it: the next start finds out by comparing.
        if state.closed {
            return;
        }
        let Some(doc) = state.docs.get_mut(key) else {
            return;
        };
        let remote = match result {
            Ok(res) => K::read(&res),
            // Deleted twice.
            Err(Error::Api(err)) if err.status == 404 && sent.is_none() => Ok(Remote {
                version: 0,
                content: None,
                info: K::Info::default(),
            }),
            Err(err) => Err(err),
        };
        match remote {
            Ok(remote) => {
                let entry = &mut doc.entry;
                let mut before = None;
                // The server's form of what was sent, unless the user went on.
                let untouched = same(entry.local.as_ref(), sent);
                if untouched {
                    before = std::mem::replace(&mut entry.local, remote.content.clone());
                }
                entry.base = remote.content;
                entry.version = remote.version;
                entry.info = remote.info;
                doc.conflicts = 0;
                doc.settle(self.timing);
                if untouched && !same(before.as_ref(), doc.entry.local.as_ref()) {
                    self.tell_changed(doc, key, 0);
                }
                self.write_soon(&mut state, key);
            }
            Err(Error::Api(err)) if err.code == ErrorCode::VersionConflict => {
                doc.conflicts += 1;
                doc.fetch = Some(ANY);
                if doc.conflicts >= MAX_CONFLICTS {
                    let message = "It keeps changing on another device".to_owned();
                    doc.back_off(message, None, self.timing);
                }
            }
            Err(err) => self.failed(doc, &err),
        }
        self.publish(&mut state, key);
    }

    /// Decides whether a failed request is worth another try.
    fn failed(&self, doc: &mut Doc<K>, err: &Error) {
        match err {
            // The engine is about to close.
            Error::NotSignedIn | Error::ShutDown => {
                doc.pause = Some(Instant::now() + self.timing.retry_max);
            }
            Error::Api(api) if !err.is_transient() && api.status != 408 => {
                doc.problem = Some(SyncStatus::Refused {
                    message: err.user_message(),
                });
            }
            _ => doc.back_off(err.user_message(), err.retry_after_secs(), self.timing),
        }
    }

    // ---- Telling others ----

    fn tell_changed(&self, doc: &Doc<K>, key: &str, source: u64) {
        let what = if doc.entry.local.is_some() {
            What::Changed
        } else {
            What::Removed
        };
        self.emit(key, what, source);
    }

    fn emit(&self, key: &str, what: What, source: u64) {
        self.listeners.emit(&Event {
            key: key.to_owned(),
            what,
            source,
        });
    }

    /// Reports the status if it is another one.
    fn publish(&self, state: &mut State<K>, key: &str) {
        if let Some(doc) = state.docs.get_mut(key) {
            let status = doc.current_status();
            if status != doc.status {
                doc.status = status;
                self.emit(key, What::Status, 0);
            }
        }
    }

    /// The document is gone everywhere.
    fn forget(self: &Arc<Self>, state: &mut State<K>, key: &str) {
        if let Some(doc) = state.docs.remove(key) {
            doc.wake.notify_one();
            if doc.entry.local.is_some() {
                self.emit(key, What::Removed, 0);
            }
            self.write_soon(state, key);
        }
    }

    fn write_soon(self: &Arc<Self>, state: &mut State<K>, key: &str) {
        let Some(folder) = &self.folder else {
            return;
        };
        // The files may be another engine's by now.
        if state.closed {
            return;
        }
        state.unwritten.insert(key.to_owned());
        if !state.writing {
            state.writing = true;
            self.handle
                .spawn(Arc::clone(self).write(Arc::clone(folder)));
        }
    }

    /// Writes changed documents, a batch at a time, until there are none.
    async fn write(self: Arc<Self>, folder: Arc<Folder>) {
        loop {
            let batch: Vec<_> = {
                let mut state = self.state();
                std::mem::take(&mut state.unwritten)
                    .into_iter()
                    .map(|key| {
                        let entry = state.docs.get(&key).map(|doc| doc.entry.clone());
                        (key, entry)
                    })
                    .collect()
            };
            if !batch.is_empty() {
                let folder = Arc::clone(&folder);
                let write = move || {
                    for (key, entry) in batch {
                        let entry = entry.filter(|e| e.version > 0 || e.is_dirty());
                        let file = entry.as_ref().map(|entry| FileOut {
                            format: FORMAT,
                            key: &key,
                            entry,
                        });
                        match file.map(|file| serde_json::to_vec(&file)).transpose() {
                            Ok(content) => folder.write(&key, content.as_deref()),
                            Err(err) => tracing::warn!(error = %err, "no offline copy"),
                        }
                    }
                };
                if self.handle.spawn_blocking(write).await.is_err() {
                    tracing::warn!("writing offline copies failed");
                }
            }
            let mut state = self.state();
            if state.unwritten.is_empty() {
                state.writing = false;
                drop(state);
                self.bump();
                return;
            }
        }
    }
}

/// The keys of the documents that `pick` accepts.
fn keys<K: Kind>(state: &State<K>, pick: impl Fn(&Doc<K>) -> bool) -> Vec<String> {
    state
        .docs
        .iter()
        .filter(|(_, doc)| pick(doc))
        .map(|(key, _)| key.clone())
        .collect()
}
