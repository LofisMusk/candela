//! The client itself: what everything else hangs on.

use std::fmt;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll};
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use tokio::runtime::{Handle, Runtime};
use tokio::task::JoinHandle;

use crate::http::{Http, Request, Response};
use crate::session::{Session, SessionEvents};
use crate::stream::{MarketStream, Timing};
use crate::sync::Sync;
use crate::token::TokenStore;
use crate::{Error, Result, ServerUrl};

const HEALTH_TIMEOUT: Duration = Duration::from_secs(8);

/// How to build a [`Client`].
#[derive(Clone)]
pub struct ClientConfig {
    /// The user's server. For another server, sign out and build a new client.
    pub server: ServerUrl,
    /// App, version and platform, e.g. `Candela/1.2.0 (Linux)`. The server uses
    /// it as the name of the session's device.
    pub user_agent: String,
    /// Where the platform keeps the refresh token.
    pub token_store: Arc<dyn TokenStore>,
    /// The app's own folder for data (not one for caches: changes made offline
    /// wait there). Drawings, scripts, the watchlist and the layout are readable files in it, one folder per
    /// user. `None`: nothing survives the end of the app.
    pub data_dir: Option<PathBuf>,
}

impl fmt::Debug for ClientConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClientConfig")
            .field("server", &self.server)
            .field("user_agent", &self.user_agent)
            .finish_non_exhaustive()
    }
}

/// What a server says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerInfo {
    /// Version, e.g. `0.0.1`.
    pub version: String,
    /// Git commit it was built from, when known.
    pub commit: Option<String>,
}

/// A connection to one Candela server for one user: REST calls, the session and
/// the live stream. Cloning is cheap, and all clones share everything.
///
/// Its futures run on any executor (a GTK main loop, UniFFI): the work happens on
/// the Tokio runtime that `new` is called in, or else on one that this crate
/// starts. Dropping a future cancels its request.
#[derive(Clone)]
pub struct Client {
    session: Arc<Session>,
    stream: MarketStream,
    sync: Arc<Sync>,
    handle: Handle,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("server", self.server())
            .finish_non_exhaustive()
    }
}

impl Client {
    /// Builds the client. It connects to nothing yet; call [`Client::resume`] to
    /// continue the last session.
    pub fn new(config: ClientConfig) -> Result<Self> {
        Self::with_timing(config, Timing::default())
    }

    pub(crate) fn with_timing(config: ClientConfig, timing: Timing) -> Result<Self> {
        let handle = match Handle::try_current() {
            Ok(handle) => handle,
            Err(_) => own_runtime()?,
        };
        let http = Arc::new(Http::new(config.server, &config.user_agent)?);
        let session = Session::new(
            http,
            config.token_store,
            handle.clone(),
            timing.refresh_repeat,
        );
        let stream = MarketStream::start(Arc::clone(&session), &handle, timing)?;
        let sync = Arc::new(Sync::new(
            Arc::clone(&session),
            stream.clone(),
            handle.clone(),
            timing,
            config.data_dir,
        ));
        Ok(Self {
            session,
            stream,
            sync,
            handle,
        })
    }

    /// The server this client talks to.
    pub fn server(&self) -> &ServerUrl {
        self.session.http().server()
    }

    /// Checks that the address belongs to a Candela server that answers. Call it
    /// when the user enters an address, before asking for a password.
    pub async fn server_info(&self) -> Result<ServerInfo> {
        #[derive(Deserialize)]
        struct Health {
            status: String,
            #[serde(default)]
            version: String,
            commit: Option<String>,
        }
        let session = self.session.clone();
        self.run(async move {
            let req = Request::healthz().timeout(HEALTH_TIMEOUT);
            let res = session.http().send(&req, None).await?;
            match res.json::<Health>() {
                Ok(health) if res.status.is_success() && health.status == "ok" => Ok(ServerInfo {
                    version: health.version,
                    commit: health.commit,
                }),
                _ => Err(Error::NotACandelaServer),
            }
        })
        .await
    }

    /// The live stream of this client.
    pub fn stream(&self) -> MarketStream {
        self.stream.clone()
    }

    /// Follows the session: sign-in, sign-out, and the server ending it. Events
    /// from before this call are not repeated; see [`Client::current_user`].
    pub fn session_events(&self) -> SessionEvents {
        self.session.events()
    }

    /// Closes the stream and refuses further calls. The stored session stays, so
    /// the next start can resume it. Call it before the app quits.
    ///
    /// When it returns, unsaved drawings and scripts are on the disk (they are
    /// sent after the next start), and a token refresh, sign-in or sign-out that
    /// was under way has updated the token store. It waits at most 2 seconds for
    /// the latter; without an answer by then the store keeps the token it has.
    /// Whoever stops waiting earlier stops nothing: the work goes on as long as
    /// the process lives.
    pub async fn shut_down(&self) {
        self.session.shut_down();
        let session = Arc::clone(&self.session);
        // `run`, because the time limit needs the runtime. At the same time as the
        // rest: a slow server must not keep the documents from the disk.
        let settled = self.run(async move {
            session.settled().await;
            Ok(())
        });
        let _ = futures_util::future::join(settled, async {
            self.stream.shut_down().await;
            self.sync.shut_down().await;
        })
        .await;
    }

    pub(crate) fn session(&self) -> &Arc<Session> {
        &self.session
    }

    pub(crate) fn sync(&self) -> &Arc<Sync> {
        &self.sync
    }

    pub(crate) fn handle(&self) -> &Handle {
        &self.handle
    }

    /// An authenticated request, read as JSON.
    pub(crate) async fn fetch<T: DeserializeOwned>(&self, req: Request) -> Result<T> {
        self.call(req).await?.json()
    }

    /// An authenticated request of the user of now: it is never sent or repeated
    /// as somebody who signs in meanwhile.
    pub(crate) async fn call(&self, req: Request) -> Result<Response> {
        let session = Arc::clone(&self.session);
        let ended = session.ended();
        self.run(async move { session.call(ended, req).await })
            .await
    }

    /// Runs `work` on the client's runtime; dropping the returned future stops it.
    pub(crate) fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = Result<T>> + Send + 'static,
    ) -> Work<T> {
        Work(self.handle.spawn(work))
    }
}

/// A task that ends with whoever waits for it.
pub(crate) struct Work<T>(JoinHandle<Result<T>>);

impl<T> Future for Work<T> {
    type Output = Result<T>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        // It fails only when the runtime is gone or the work panicked.
        Pin::new(&mut self.0)
            .poll(cx)
            .map(|joined| joined.unwrap_or(Err(Error::ShutDown)))
    }
}

impl<T> Drop for Work<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The runtime for apps that have none; it lives as long as the process.
fn own_runtime() -> Result<Handle> {
    static RUNTIME: OnceLock<std::result::Result<Runtime, String>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("candela-client")
                .enable_all()
                .build()
                .map_err(|err| err.to_string())
        })
        .as_ref()
        .map(|runtime| runtime.handle().clone())
        .map_err(|err| Error::invalid(format!("Cannot start the network threads: {err}")))
}
