//! Documents that follow the user across devices and survive being offline:
//! drawings, scripts, the watchlist and the layout. `engine.rs` does the work.

mod drawings;
mod engine;
mod json;
mod merge3;
mod scripts;
mod store;
mod view;
mod workspace;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tokio::runtime::Handle;
use tokio::sync::Mutex;

use self::drawings::DrawingKind;
pub use self::drawings::{Drawings, SymbolDrawings};
pub use self::engine::SyncStatus;
use self::engine::{Engine, Kind};
use self::scripts::ScriptDocument;
pub use self::scripts::{Script, ScriptEvent, ScriptEvents, Scripts};
use self::store::Folder;
pub use self::view::DocumentEvent;
use self::workspace::WorkspaceKind;
pub use self::workspace::{Layout, Watchlist, WatchlistEntry, Workspace};
use crate::session::Session;
use crate::stream::{MarketStream, Timing};
use crate::{Client, Error, Result};

/// An id for a handle; 0 is nobody.
fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The engines of a client. They belong to one session of one user; after the next
/// sign-in there are new ones.
pub(crate) struct Sync {
    session: Arc<Session>,
    stream: MarketStream,
    handle: Handle,
    timing: Timing,
    data_dir: Option<PathBuf>,
    engines: Mutex<Engines>,
}

#[derive(Default)]
struct Engines {
    /// The user and the count of ended sessions they belong to.
    owner: Option<(String, u64)>,
    drawings: Option<Arc<Engine<DrawingKind>>>,
    scripts: Option<Arc<Engine<ScriptDocument>>>,
    workspace: Option<Arc<Engine<WorkspaceKind>>>,
}

impl Engines {
    async fn close(&mut self) {
        if let Some(engine) = self.drawings.take() {
            engine.close();
            engine.stored().await;
        }
        if let Some(engine) = self.scripts.take() {
            engine.close();
            engine.stored().await;
        }
        if let Some(engine) = self.workspace.take() {
            engine.close();
            engine.stored().await;
        }
    }
}

impl Sync {
    pub(crate) fn new(
        session: Arc<Session>,
        stream: MarketStream,
        handle: Handle,
        timing: Timing,
        data_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            session,
            stream,
            handle,
            timing,
            data_dir,
            engines: Mutex::default(),
        }
    }

    /// The engine of a kind for the session of now, started on the first call.
    async fn engine<K: Kind>(
        &self,
        slot: fn(&mut Engines) -> &mut Option<Arc<Engine<K>>>,
    ) -> Result<Arc<Engine<K>>> {
        let mut engines = self.engines.lock().await;
        let (user, ended) = self.session.owner().ok_or(Error::NotSignedIn)?;
        let owner = Some((user.id.clone(), ended));
        if engines.owner != owner {
            engines.close().await;
            engines.owner = owner;
        }
        if let Some(engine) = slot(&mut engines) {
            return Ok(Arc::clone(engine));
        }
        let notices = self.stream.topic(K::topic(), ended);
        let (session, handle, timing) =
            (Arc::clone(&self.session), self.handle.clone(), self.timing);
        let data_dir = self.data_dir.clone();
        let start = move || {
            let folder = data_dir
                .and_then(|dir| Folder::open(&dir, session.http().server(), &user.id, K::FOLDER));
            Engine::start(session, ended, handle, timing, folder, notices)
        };
        let engine = self
            .handle
            .spawn_blocking(start)
            .await
            .map_err(|_| Error::ShutDown)?;
        *slot(&mut engines) = Some(Arc::clone(&engine));
        Ok(engine)
    }

    /// Ends all engines once the disk has everything.
    pub(crate) async fn shut_down(&self) {
        self.engines.lock().await.close().await;
    }
}

impl Client {
    /// The user's drawings. `NotSignedIn` without a session.
    pub async fn drawings(&self) -> Result<Drawings> {
        let sync = Arc::clone(self.sync());
        let engine = self
            .run(async move { sync.engine(|e| &mut e.drawings).await })
            .await?;
        Ok(Drawings { engine })
    }

    /// The user's Pine scripts. `NotSignedIn` without a session.
    pub async fn scripts(&self) -> Result<Scripts> {
        let sync = Arc::clone(self.sync());
        let engine = self
            .run(async move { sync.engine(|e| &mut e.scripts).await })
            .await?;
        Ok(Scripts { engine })
    }

    /// The user's watchlist and chart layout. `NotSignedIn` without a session.
    pub async fn workspace(&self) -> Result<Workspace> {
        let sync = Arc::clone(self.sync());
        let engine = self
            .run(async move { sync.engine(|e| &mut e.workspace).await })
            .await?;
        Ok(Workspace { engine })
    }
}
