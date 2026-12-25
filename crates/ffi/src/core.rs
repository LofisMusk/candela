//! [`CandelaCore`]: one server and one user.

use std::path::PathBuf;
use std::sync::Arc;

use candela_client::{
    Client, ClientConfig, ConnectionState, ServerUrl, SessionEvent, SyncStatus, TokenStore,
    TokenStoreError, WatchlistEntry,
};

use crate::types::parse_symbol;
use crate::{FfiError, FfiResult, UserInfo};

/// Where the app keeps the refresh token (the Keychain on Apple). The methods
/// may block; `save` must be durable when it returns.
#[uniffi::export(with_foreign)]
pub trait SecretStore: Send + Sync {
    /// The token stored for `server`, if any.
    fn load(&self, server: String) -> Result<Option<String>, StoreError>;
    /// Stores `token` for `server`, replacing the old one.
    fn save(&self, server: String, token: String) -> Result<(), StoreError>;
    /// Forgets the token of `server`.
    fn clear(&self, server: String) -> Result<(), StoreError>;
}

/// A [`SecretStore`] failed.
#[derive(Debug, Clone, thiserror::Error, uniffi::Error)]
pub enum StoreError {
    /// The platform's store refused.
    #[error("{message}")]
    Failed {
        /// What went wrong (shown to the user).
        message: String,
    },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for StoreError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed { message: e.reason }
    }
}

struct Store(Arc<dyn SecretStore>);

impl TokenStore for Store {
    fn load(&self, server: ServerUrl) -> Result<Option<String>, TokenStoreError> {
        self.0.load(server.to_string()).map_err(store_error)
    }
    fn save(&self, server: ServerUrl, refresh_token: String) -> Result<(), TokenStoreError> {
        self.0
            .save(server.to_string(), refresh_token)
            .map_err(store_error)
    }
    fn clear(&self, server: ServerUrl) -> Result<(), TokenStoreError> {
        self.0.clear(server.to_string()).map_err(store_error)
    }
}

fn store_error(e: StoreError) -> TokenStoreError {
    TokenStoreError {
        message: e.to_string(),
    }
}

/// What a session event means for the app.
#[derive(Debug, Clone, uniffi::Enum)]
pub enum SessionChange {
    /// Signed in, resumed, or the user's details changed.
    SignedIn {
        /// The user.
        user: UserInfo,
    },
    /// Over: show the sign-in screen. `expired`: the server ended it.
    SignedOut {
        /// `true` when the server ended it (expired, revoked, password reset).
        expired: bool,
    },
    /// The token could not be stored: the next start will ask to sign in again.
    NotSaved {
        /// Why.
        message: String,
    },
}

/// The live connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum LinkState {
    /// Nothing to receive.
    Idle,
    /// Connecting or reconnecting.
    Connecting,
    /// Connected.
    Live,
    /// No connection; it tries again by itself.
    Offline,
}

/// The server's identity, from `/healthz`.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ServerDetails {
    /// The address as stored (normalised).
    pub url: String,
    /// The server's version.
    pub version: String,
}

/// One row of the watchlist.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum WatchItem {
    /// A section title.
    Section {
        /// The title.
        title: String,
    },
    /// A symbol.
    Symbol {
        /// `PROVIDER:TICKER` or `EXCHANGE:TICKER`.
        symbol: String,
    },
}

/// Whether a synced document is saved on the server.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SaveState {
    /// Being read.
    Loading,
    /// On the server.
    Saved,
    /// Waiting to be sent.
    Unsaved,
    /// Sending failed; it tries again.
    Retrying {
        /// Why.
        message: String,
    },
    /// The server refused the change.
    Refused {
        /// Why.
        message: String,
    },
    /// Anything else (a newer app wrote it).
    Other {
        /// Text to show.
        message: String,
    },
}

impl From<SyncStatus> for SaveState {
    fn from(s: SyncStatus) -> Self {
        match s {
            SyncStatus::Loading => Self::Loading,
            SyncStatus::Saved => Self::Saved,
            SyncStatus::Unsaved => Self::Unsaved,
            SyncStatus::Retrying { message } => Self::Retrying { message },
            SyncStatus::Refused { message } => Self::Refused { message },
            other => Self::Other {
                message: format!("{other:?}"),
            },
        }
    }
}

/// One server and one user: session, data and settings. Make one at start
/// (after the user picked a server) and keep it; for another server sign out
/// and make a new one.
#[derive(uniffi::Object)]
pub struct CandelaCore {
    pub(crate) client: Client,
    workspace:
        tokio::sync::Mutex<Option<(candela_client::Workspace, Arc<candela_client::Watchlist>)>>,
    session_events: candela_client::SessionEvents,
    link_events: candela_client::ConnectionEvents,
}

/// Checks what the user typed as the server: normalises it and asks
/// `/healthz` whether a Candela server answers there.
#[uniffi::export(async_runtime = "tokio")]
pub async fn check_server(address: String) -> FfiResult<ServerDetails> {
    let server = ServerUrl::parse(address)?;
    let client = Client::new(ClientConfig {
        server: server.clone(),
        user_agent: "Candela".into(),
        token_store: Arc::new(candela_client::MemoryTokenStore::new()),
        data_dir: None,
    })?;
    let info = client.server_info().await?;
    Ok(ServerDetails {
        url: server.to_string(),
        version: info.version,
    })
}

#[uniffi::export(async_runtime = "tokio")]
impl CandelaCore {
    /// A core for `server` (as typed; see [`check_server`]). `user_agent`
    /// names the app and device (`Candela/0.1 (iOS 26; iPhone)`), `data_dir`
    /// is the app's folder for offline copies.
    #[uniffi::constructor]
    pub fn new(
        server: String,
        user_agent: String,
        data_dir: Option<String>,
        secrets: Arc<dyn SecretStore>,
    ) -> FfiResult<Arc<Self>> {
        let _guard = crate::runtime::runtime().enter();
        let client = Client::new(ClientConfig {
            server: ServerUrl::parse(server)?,
            user_agent,
            token_store: Arc::new(Store(secrets)),
            data_dir: data_dir.map(PathBuf::from),
        })?;
        Ok(Arc::new(Self {
            session_events: client.session_events(),
            link_events: client.stream().state_events(),
            client,
            workspace: tokio::sync::Mutex::new(None),
        }))
    }

    /// The server's address as stored.
    pub fn server(&self) -> String {
        self.client.server().to_string()
    }

    /// Resumes the stored session at start. `None`: show the sign-in screen.
    /// A transient error means offline, not signed out.
    pub async fn resume(&self) -> FfiResult<Option<UserInfo>> {
        Ok(self.client.resume().await?.map(Into::into))
    }

    /// Signs in with a username or email and the password.
    pub async fn sign_in(&self, identifier: String, password: String) -> FfiResult<UserInfo> {
        Ok(self.client.sign_in(identifier, password).await?.into())
    }

    /// Signs out (after sending unsaved changes, at most a few seconds).
    pub async fn sign_out(&self) -> FfiResult<()> {
        if let Some((workspace, _)) = self.workspace.lock().await.take() {
            let _ = workspace.flush().await;
        }
        Ok(self.client.sign_out().await?)
    }

    /// The signed-in user, if any.
    pub fn current_user(&self) -> Option<UserInfo> {
        self.client.current_user().map(Into::into)
    }

    /// Creates an account; the server sends a verification email.
    pub async fn register(
        &self,
        email: String,
        username: String,
        password: String,
    ) -> FfiResult<()> {
        Ok(self.client.register(email, username, password).await?)
    }

    /// Sends the verification email again.
    pub async fn resend_verification(&self, email: String) -> FfiResult<()> {
        Ok(self.client.resend_verification(email).await?)
    }

    /// Sends a password reset email.
    pub async fn forgot_password(&self, email: String) -> FfiResult<()> {
        Ok(self.client.forgot_password(email).await?)
    }

    /// Session changes, one at a time; `None` when the core is gone.
    pub async fn next_session_change(&self) -> Option<SessionChange> {
        Some(match self.session_events.next().await? {
            SessionEvent::SignedIn { user } => SessionChange::SignedIn { user: user.into() },
            SessionEvent::SignedOut { expired } => SessionChange::SignedOut { expired },
            other => SessionChange::NotSaved {
                message: format!("{other:?}"),
            },
        })
    }

    /// The next change of the live connection (the first call returns the current state).
    pub async fn next_link_state(&self) -> Option<LinkState> {
        Some(match self.link_events.next().await? {
            ConnectionState::Idle => LinkState::Idle,
            ConnectionState::Connecting => LinkState::Connecting,
            ConnectionState::Live => LinkState::Live,
            _ => LinkState::Offline,
        })
    }

    /// Call when the app comes to the foreground or the network changes.
    pub fn wake(&self) {
        self.client.stream().wake();
    }

    /// Call before the app quits: lets a token refresh under way finish.
    pub async fn shut_down(&self) {
        if let Some((workspace, _)) = self.workspace.lock().await.as_ref() {
            let _ = workspace.flush().await;
        }
        self.client.shut_down().await;
    }

    /// The watchlist (the server's default until the user changes it).
    pub async fn watchlist(&self) -> FfiResult<Vec<WatchItem>> {
        Ok(self
            .watchlist_handle()
            .await?
            .entries()
            .into_iter()
            .map(|e| match e {
                WatchlistEntry::Section { title } => WatchItem::Section { title },
                WatchlistEntry::Symbol { symbol } => WatchItem::Symbol {
                    symbol: symbol.to_string(),
                },
            })
            .collect())
    }

    /// Replaces the watchlist; it is saved about a second later (and offline
    /// until the server is back).
    pub async fn set_watchlist(&self, items: Vec<WatchItem>) -> FfiResult<()> {
        let entries = items
            .into_iter()
            .map(|item| {
                Ok(match item {
                    WatchItem::Section { title } => WatchlistEntry::Section { title },
                    WatchItem::Symbol { symbol } => WatchlistEntry::Symbol {
                        symbol: parse_symbol(&symbol)?,
                    },
                })
            })
            .collect::<FfiResult<Vec<_>>>()?;
        self.watchlist_handle().await?.edit(entries);
        Ok(())
    }

    /// Whether the watchlist is saved.
    pub async fn watchlist_state(&self) -> FfiResult<SaveState> {
        Ok(self.watchlist_handle().await?.status().into())
    }

    /// Waits until the watchlist changed on another device or its state did;
    /// read it again then. `None`: the session ended.
    pub async fn next_watchlist_change(&self) -> Option<bool> {
        let handle = self.watchlist_handle().await.ok()?;
        handle.next().await.map(|_| true)
    }
}

impl CandelaCore {
    async fn watchlist_handle(&self) -> FfiResult<Arc<candela_client::Watchlist>> {
        let mut slot = self.workspace.lock().await;
        if let Some((_, watchlist)) = slot.as_ref() {
            return Ok(watchlist.clone());
        }
        let workspace = self.client.workspace().await?;
        let watchlist = Arc::new(workspace.watchlist());
        *slot = Some((workspace, watchlist.clone()));
        Ok(watchlist)
    }

    pub(crate) fn client(&self) -> &Client {
        &self.client
    }
}

#[allow(dead_code)]
fn _assert_send_sync() {
    fn check<T: Send + Sync>() {}
    check::<CandelaCore>();
    let _ = FfiError::invalid("");
}
