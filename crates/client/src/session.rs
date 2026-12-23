//! The signed-in session: the access token in memory, the refresh token in the
//! platform's store, and the one place that rotates them.
//!
//! The rules come from `docs/api-auth.md`. A refresh token works once, and
//! showing the server an old one ends the session. Therefore:
//!
//! - one change of the session at a time (`State::flight`): a refresh, a sign-in
//!   or a sign-out; whoever needs a token meanwhile waits for its result;
//! - each is its own task, so a caller that gives up cannot lose the new token
//!   between the server's answer and the store;
//! - the new refresh token is stored before anybody gets the new access token;
//! - a refresh without an answer is repeated once, soon: for 30 seconds the
//!   server gives the same new token again (`Session::exchange`);
//! - a sign-out or another sign-in meanwhile wins (`generation`): the tokens of
//!   the refresh are then revoked, not stored;
//! - a token goes only to work that began in the same session
//!   (`SessionCounters::ended`): what one user started never runs as the next.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use futures_util::FutureExt;
use futures_util::future::{Shared, select};
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use tokio::runtime::Handle;
use tokio::sync::{oneshot, watch};
use tokio::time::{Instant, timeout};

use crate::auth::User;
use crate::events::{Listeners, Overflow, Queue};
use crate::http::{CONNECT_TIMEOUT, Http, Request, Response, deliver};
use crate::token::{Secret, TokenStore, TokenStoreError};
use crate::{Error, Result};

/// A token is not used this close to its end, for slow requests and clocks.
const EXPIRY_MARGIN: Duration = Duration::from_secs(30);
/// Everything waits for a refresh. Not too short either: when no answer comes,
/// the stored token may be used up and the user has to sign in again.
const REFRESH_TIMEOUT: Duration = Duration::from_secs(45);
/// How long the server repeats the answer to a refresh, from when it handled the
/// first request. The same token later than that ends the session.
const SERVER_REPEATS: Duration = Duration::from_secs(30);
/// When to repeat a refresh that has no answer. Longer than connecting takes, so
/// a server out of reach is not asked twice; and early enough: connected or given
/// up `CONNECT_TIMEOUT` later, the repeat leaves long before `SERVER_REPEATS`.
pub(crate) const REFRESH_REPEAT: Duration = Duration::from_secs(12);
const _: () = assert!(
    REFRESH_REPEAT.as_secs() > CONNECT_TIMEOUT.as_secs()
        && REFRESH_REPEAT.as_secs() + CONNECT_TIMEOUT.as_secs() + 5 < SERVER_REPEATS.as_secs()
);
/// How long `Client::shut_down` waits for a change under way. Its docs say so.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(2);
/// Signing out must not hang on a dead connection.
const LOGOUT_TIMEOUT: Duration = Duration::from_secs(10);

/// What happened to the session.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum SessionEvent {
    /// Someone signed in, a stored session was resumed, or the user's details
    /// changed.
    SignedIn {
        /// The signed-in user.
        user: User,
    },
    /// The session is over: show the sign-in screen and drop the user's data.
    SignedOut {
        /// `true` when the server ended it (expired, revoked, password reset),
        /// `false` when the app signed out.
        expired: bool,
    },
    /// The platform's store did not take the new token. The session works until
    /// the app quits; then the user has to sign in again.
    NotSaved {
        /// The store's message.
        message: String,
    },
}

impl Overflow for SessionEvent {
    fn droppable(&self) -> bool {
        false
    }
    fn lagged() -> Option<Self> {
        None
    }
}

/// Session events for one listener. Dropping it ends the subscription.
pub struct SessionEvents {
    queue: Arc<Queue<SessionEvent>>,
}

impl SessionEvents {
    /// Waits for the next event; `None` once the client was shut down.
    pub async fn next(&self) -> Option<SessionEvent> {
        self.queue.next().await
    }
}

/// The answer to every kind of sign-in and to a refresh.
#[derive(Deserialize)]
pub(crate) struct TokenResponse {
    access_token: Secret,
    /// Seconds.
    expires_in: u64,
    refresh_token: Secret,
    user: User,
}

#[derive(Serialize)]
struct RefreshBody<'a> {
    refresh_token: &'a Secret,
}

#[derive(Clone)]
struct Access {
    token: Secret,
    /// Both clocks, whichever is first: the monotonic one stands still while
    /// some computers sleep, the wall clock can be set back.
    expires: Instant,
    expires_wall: SystemTime,
}

impl Access {
    fn new(token: Secret, lifetime: Duration) -> Self {
        Self {
            token,
            expires: Instant::now() + lifetime,
            expires_wall: SystemTime::now() + lifetime,
        }
    }

    /// Time left before the token expires.
    fn remaining(&self) -> Duration {
        let wall = self
            .expires_wall
            .duration_since(SystemTime::now())
            .unwrap_or_default();
        self.expires
            .saturating_duration_since(Instant::now())
            .min(wall)
    }
}

/// An access token and how long it still lives.
#[derive(Clone)]
pub(crate) struct AccessToken {
    pub(crate) token: Secret,
    pub(crate) remaining: Duration,
}

type Flight = Shared<Pin<Box<dyn Future<Output = Result<()>> + Send>>>;

#[derive(Default)]
struct State {
    /// Changes with every sign-in and sign-out; answers of older ones are void.
    generation: u64,
    access: Option<Access>,
    user: Option<User>,
    /// The refresh token when the store did not take it.
    unsaved: Option<Secret>,
    /// The change of the session under way and its number.
    flight: Option<(u64, Flight)>,
    flights: u64,
    shut_down: bool,
}

/// `ended` counts the sessions that are over, `started` the ones that began.
/// `ended` also tells sessions apart: it changes under the lock of the state,
/// together with the token and the user, and not when the same user signs in again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct SessionCounters {
    pub(crate) started: u64,
    pub(crate) ended: u64,
}

pub(crate) struct Session {
    http: Arc<Http>,
    store: Arc<dyn TokenStore>,
    handle: Handle,
    refresh_repeat: Duration,
    state: Mutex<State>,
    /// Held while the store changes, so a sign-out cannot be overtaken by the
    /// `save` of a refresh.
    storing: tokio::sync::Mutex<()>,
    listeners: Listeners<SessionEvent>,
    counters: watch::Sender<SessionCounters>,
}

impl Session {
    pub(crate) fn new(
        http: Arc<Http>,
        store: Arc<dyn TokenStore>,
        handle: Handle,
        refresh_repeat: Duration,
    ) -> Arc<Self> {
        Arc::new(Self {
            http,
            store,
            handle,
            refresh_repeat,
            state: Mutex::default(),
            storing: tokio::sync::Mutex::default(),
            listeners: Listeners::default(),
            counters: watch::Sender::default(),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn http(&self) -> &Http {
        &self.http
    }

    pub(crate) fn events(&self) -> SessionEvents {
        SessionEvents {
            queue: self.listeners.add(64),
        }
    }

    pub(crate) fn counters(&self) -> watch::Receiver<SessionCounters> {
        self.counters.subscribe()
    }

    pub(crate) fn user(&self) -> Option<User> {
        self.state().user.clone()
    }

    /// The session of now, for [`Session::call`] and [`Session::access_token`].
    pub(crate) fn ended(&self) -> u64 {
        self.counters.borrow().ended
    }

    /// The user and their session.
    pub(crate) fn owner(&self) -> Option<(User, u64)> {
        let state = self.state();
        Some((state.user.clone()?, self.ended()))
    }

    /// `NotSignedIn` once the session `ended` is over.
    fn check(&self, ended: u64) -> Result<()> {
        if self.ended() == ended {
            Ok(())
        } else {
            Err(Error::NotSignedIn)
        }
    }

    /// Refuses everything from now on. The stored session stays.
    pub(crate) fn shut_down(&self) {
        {
            let mut state = self.state();
            state.shut_down = true;
            state.access = None;
        }
        self.listeners.close();
    }

    /// Waits until the change under way is over and the store up to date, but not
    /// for long. After [`Session::shut_down`], when no new one starts.
    pub(crate) async fn settled(&self) {
        let flight = self.state().flight.as_ref().map(|(_, f)| f.clone());
        if let Some(flight) = flight
            && timeout(SETTLE_TIMEOUT, flight).await.is_err()
        {
            tracing::debug!("shut down before the session's change was over");
        }
    }

    /// Sends with the access token of the session `ended`. After a `401` it gets a
    /// new token and tries once more. `Err` for every answer but 2xx, and
    /// `NotSignedIn` when that session is over, also if it ended meanwhile.
    pub(crate) async fn call(self: &Arc<Self>, ended: u64, req: Request) -> Result<Response> {
        let (res, token) = self.send(ended, &req).await?;
        if res.status != StatusCode::UNAUTHORIZED {
            return res.into_result();
        }
        self.reject(&token);
        self.send(ended, &req).await?.0.into_result()
    }

    async fn send(self: &Arc<Self>, ended: u64, req: &Request) -> Result<(Response, Secret)> {
        let access = self.access_token(ended, EXPIRY_MARGIN).await?;
        let res = self.http.send(req, Some(&access.token)).await;
        self.check(ended)?;
        Ok((res?, access.token))
    }

    /// The server refused `token`: forget it, unless it was replaced already.
    pub(crate) fn reject(&self, token: &Secret) {
        let mut state = self.state();
        if state.access.as_ref().is_some_and(|a| a.token == *token) {
            state.access = None;
        }
    }

    /// A token of the session `ended` that lives longer than `margin`, refreshed
    /// first if necessary.
    pub(crate) async fn access_token(
        self: &Arc<Self>,
        ended: u64,
        margin: Duration,
    ) -> Result<AccessToken> {
        let flight = {
            let mut state = self.state();
            if state.shut_down {
                return Err(Error::ShutDown);
            }
            self.check(ended)?;
            match &state.access {
                Some(access) if access.remaining() > margin => {
                    return Ok(AccessToken {
                        token: access.token.clone(),
                        remaining: access.remaining(),
                    });
                }
                // Decided under the same lock, so two callers never start two.
                _ => self.join_refresh(&mut state),
            }
        };
        flight.await?;
        // Not checked against `margin` again: a server with very short tokens
        // would keep this going for ever.
        let state = self.state();
        if state.shut_down {
            // The refresh was only finished for the next start.
            return Err(Error::ShutDown);
        }
        // What was waited for may have been the sign-in of somebody else.
        self.check(ended)?;
        let access = state.access.as_ref().ok_or(Error::NotSignedIn)?;
        Ok(AccessToken {
            token: access.token.clone(),
            remaining: access.remaining(),
        })
    }

    /// The change under way, or a new refresh.
    fn join_refresh(self: &Arc<Self>, state: &mut State) -> Flight {
        if let Some((_, flight)) = &state.flight {
            return flight.clone();
        }
        let session = Arc::clone(self);
        let generation = state.generation;
        self.launch(state, async move { session.refresh(generation).await })
    }

    /// Makes `change` the change under way and starts it.
    fn launch(
        self: &Arc<Self>,
        state: &mut State,
        change: impl Future<Output = Result<()>> + Send + 'static,
    ) -> Flight {
        state.flights += 1;
        let number = state.flights;
        let session = Arc::clone(self);
        let task = self.handle.spawn(async move {
            // Also when the change panics.
            let _done = FlightEnd {
                session: &session,
                number,
            };
            change.await
        });
        let flight = async move { task.await.unwrap_or(Err(Error::ShutDown)) }
            .boxed()
            .shared();
        state.flight = Some((number, flight.clone()));
        flight
    }

    async fn refresh(self: &Arc<Self>, generation: u64) -> Result<()> {
        let Some(token) = self.refresh_token().await? else {
            self.end(generation, None).await;
            return Err(Error::NotSignedIn);
        };
        let req = Request::new(Method::POST, &["auth", "refresh"]).json(&RefreshBody {
            refresh_token: &token,
        })?;
        if self.state().shut_down {
            // Not sent yet, so the stored token stays good for the next start.
            return Err(Error::ShutDown);
        }
        let res = self.exchange(req).await?;
        if res.status.is_success() {
            return self.adopt(generation, res.json()?).await;
        }
        if is_refusal(&res) {
            self.end(generation, Some(&token)).await;
            return Err(Error::NotSignedIn);
        }
        Err(Error::Api(res.api_error().0))
    }

    /// Sends a refresh, and once more when the connection breaks or no answer
    /// comes for `refresh_repeat`. The first request is not given up then: on a
    /// slow connection its answer may still be on the way, and both bring the
    /// same refresh token.
    async fn exchange(&self, req: Request) -> Result<Response> {
        let started = Instant::now();
        let mut first = deliver(self.http.apart(&req.clone().timeout(REFRESH_TIMEOUT))?).boxed();
        let first = match timeout(self.refresh_repeat, &mut first).await {
            // Without a connection the server has seen nothing.
            Ok(Err(err)) if !err.is_connect() => None,
            Ok(answer) => return Ok(answer?),
            Err(_) => Some(first),
        };
        tracing::debug!("no answer to the refresh, repeating it");
        let left = REFRESH_TIMEOUT.saturating_sub(started.elapsed());
        let repeat = deliver(self.http.apart(&req.timeout(left))?).boxed();
        let Some(first) = first else {
            return Ok(repeat.await?);
        };
        let (answer, other) = select(first, repeat).await.factor_first();
        match answer {
            Ok(res) if res.status.is_success() || is_refusal(&res) => Ok(res),
            _ => Ok(other.await?),
        }
    }

    /// Starts a session with the tokens of a sign-in.
    pub(crate) async fn sign_in(self: &Arc<Self>, tokens: TokenResponse) -> Result<User> {
        let user = tokens.user.clone();
        let flight = {
            let mut state = self.state();
            if state.shut_down {
                return Err(Error::ShutDown);
            }
            state.generation += 1;
            state.access = None;
            let session = Arc::clone(self);
            let generation = state.generation;
            // Replaces a refresh under way: its tokens belong to the session
            // before and are revoked when they come.
            self.launch(&mut state, async move {
                session.adopt(generation, tokens).await
            })
        };
        flight.await?;
        Ok(user)
    }

    /// Stores the pair and only then lets others use it.
    async fn adopt(self: &Arc<Self>, generation: u64, tokens: TokenResponse) -> Result<()> {
        let access = Access::new(tokens.access_token, Duration::from_secs(tokens.expires_in));
        let _storing = self.storing.lock().await;
        if self.state().generation != generation {
            self.revoke(tokens.refresh_token);
            return Err(Error::NotSignedIn);
        }
        let token = tokens.refresh_token.expose().to_owned();
        let saved = self
            .with_store(move |store, server| store.save(server, token))
            .await;
        if let Err(err) = &saved {
            tracing::warn!(error = %err, "the refresh token was not saved");
            // The stored one is used up: the next start would only get the
            // session revoked with it.
            let _ = self.with_store(|store, server| store.clear(server)).await;
        }

        let mut state = self.state();
        if state.generation != generation {
            // Signed out while saving; that sign-out waits for `storing` and
            // clears the store next.
            drop(state);
            self.revoke(tokens.refresh_token);
            return Err(Error::NotSignedIn);
        }
        state.unsaved = saved.is_err().then_some(tokens.refresh_token);
        state.access = Some(access);
        // Over as of now: whoever finds this token refused needs a new refresh.
        state.flight = None;
        let before = state.user.replace(tokens.user.clone());
        let same_user = before.as_ref().is_some_and(|u| u.id == tokens.user.id);
        let replaced = before.is_some() && !same_user;
        if !same_user {
            self.counters.send_modify(|c| {
                c.ended += u64::from(replaced);
                c.started += 1;
            });
        }
        drop(state);

        if replaced {
            self.listeners
                .emit(&SessionEvent::SignedOut { expired: false });
        }
        if before.as_ref() != Some(&tokens.user) {
            self.listeners
                .emit(&SessionEvent::SignedIn { user: tokens.user });
        }
        if let Err(err) = saved {
            self.listeners.emit(&SessionEvent::NotSaved {
                message: err.message,
            });
        }
        Ok(())
    }

    /// Ends the session of `generation` after the server refused it, or after
    /// the stored token disappeared (`refused` is then `None`).
    async fn end(self: &Arc<Self>, generation: u64, refused: Option<&Secret>) {
        let _storing = self.storing.lock().await;
        let over = {
            let mut state = self.state();
            if state.generation != generation {
                return;
            }
            state.generation += 1;
            state.access = None;
            state.unsaved = None;
            let over = state.user.take().is_some() || refused.is_some();
            if over {
                self.counters.send_modify(|c| c.ended += 1);
            }
            over
        };
        if let Some(refused) = refused {
            let refused = refused.expose().to_owned();
            let cleared = self
                .with_store(move |store, server| {
                    // Not a newer one that something else stored meanwhile.
                    if store.load(server.clone())?.as_deref() == Some(&refused) {
                        store.clear(server)?;
                    }
                    Ok(())
                })
                .await;
            if let Err(err) = cleared {
                tracing::warn!(error = %err, "the ended session was not removed from the store");
            }
        }
        if over {
            self.listeners
                .emit(&SessionEvent::SignedOut { expired: true });
        }
    }

    /// Signs out: locally at once, then on the server as far as it answers.
    pub(crate) async fn sign_out(self: Arc<Self>) -> Result<()> {
        let (result, local) = oneshot::channel();
        {
            let mut state = self.state();
            state.generation += 1;
            state.access = None;
            state.user = None;
            self.counters.send_modify(|c| c.ended += 1);
            let unsaved = state.unsaved.take();
            let session = Arc::clone(&self);
            // A request made meanwhile waits for this instead of refreshing with
            // the token that is about to go.
            drop(self.launch(&mut state, async move {
                let _storing = session.storing.lock().await;
                let stored = session.with_store(|store, server| store.load(server)).await;
                let cleared = session
                    .with_store(|store, server| store.clear(server))
                    .await;
                let token = unsaved.or_else(|| stored.ok().flatten().map(Secret::new));
                let _ = result.send((token, cleared));
                Err(Error::NotSignedIn)
            }));
        }
        self.listeners
            .emit(&SessionEvent::SignedOut { expired: false });

        let (token, cleared) = local.await.map_err(|_| Error::ShutDown)?;
        if let Some(token) = token {
            self.revoke_now(&token).await;
        }
        cleared.map_err(store_error)
    }

    /// Whether a session is stored, so `resume` is worth trying.
    pub(crate) async fn is_stored(&self) -> Result<bool> {
        Ok(self.refresh_token().await?.is_some())
    }

    async fn refresh_token(&self) -> Result<Option<Secret>> {
        if let Some(token) = self.state().unsaved.clone() {
            return Ok(Some(token));
        }
        self.with_store(|store, server| store.load(server))
            .await
            .map(|token| token.map(Secret::new))
            .map_err(store_error)
    }

    /// Runs a call to the platform's store, which may block.
    async fn with_store<T: Send + 'static>(
        &self,
        f: impl FnOnce(&dyn TokenStore, crate::ServerUrl) -> Result<T, TokenStoreError> + Send + 'static,
    ) -> Result<T, TokenStoreError> {
        let store = Arc::clone(&self.store);
        let server = self.http.server().clone();
        self.handle
            .spawn_blocking(move || f(store.as_ref(), server))
            .await
            .unwrap_or_else(|_| {
                Err(TokenStoreError {
                    message: "the token store failed".to_owned(),
                })
            })
    }

    /// Revokes the tokens of a session nobody will use.
    fn revoke(self: &Arc<Self>, token: Secret) {
        let session = Arc::clone(self);
        self.handle
            .spawn(async move { session.revoke_now(&token).await });
    }

    async fn revoke_now(&self, token: &Secret) {
        let body = RefreshBody {
            refresh_token: token,
        };
        let sent = match Request::new(Method::POST, &["auth", "logout"]).json(&body) {
            Ok(req) => self.http.send(&req.timeout(LOGOUT_TIMEOUT), None).await,
            Err(err) => Err(err),
        };
        if let Err(err) = sent {
            // It expires on its own.
            tracing::debug!(error = %err, "the session was not revoked on the server");
        }
    }
}

/// Whether the server ends the session with this answer to a refresh. Only its
/// own word does, not the 403 of a proxy or of a hotel's network.
fn is_refusal(res: &Response) -> bool {
    let (err, from_server) = res.api_error();
    from_server && matches!(err.status, 401 | 403)
}

fn store_error(err: TokenStoreError) -> Error {
    Error::TokenStore {
        message: err.message,
    }
}

/// Clears `State::flight` when its task ends, whatever way it ends.
struct FlightEnd<'a> {
    session: &'a Session,
    number: u64,
}

impl Drop for FlightEnd<'_> {
    fn drop(&mut self) {
        let mut state = self.session.state();
        if state
            .flight
            .as_ref()
            .is_some_and(|(n, _)| *n == self.number)
        {
            state.flight = None;
        }
    }
}
