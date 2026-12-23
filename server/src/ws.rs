//! WebSocket multiplexer: `GET /api/v1/ws`.
//!
//! One socket per client carries every real-time subscription. Messages are
//! JSON text frames; the schema is documented in `docs/api-market.md`.
//!
//! - **Auth.** Browsers cannot set headers on WebSockets, so the first message
//!   must be `{"op":"auth","token":"<access token>"}` (native clients may
//!   send `Authorization: Bearer …` with the upgrade instead). Tokens never go
//!   in the URL, which would put them in access logs. Before the token
//!   expires, send `auth` again with a fresh one; otherwise the server closes
//!   the socket with code 4401.
//! - **Subscriptions** are per symbol, each with any number of bar timeframes.
//!   Trades and quotes of a symbol are sent once regardless of timeframes.
//! - **Paper accounts** (`account_subscribe`) push the account's new events
//!   and state; see `docs/api-paper.md`.
//! - **Drawings** (`drawings_subscribe`) push `drawings_changed` after every
//!   write to the user's drawings; see `docs/api-drawings.md`.
//! - **Scripts** (`scripts_subscribe`) push `scripts_changed` after every
//!   write to the user's Pine scripts; see `docs/api-scripts.md`.
//! - **Workspace** (`workspace_subscribe`) pushes `workspace_changed` after
//!   every write to a watchlist or a chart layout; see `docs/api-workspace.md`.
//! - **Alerts** (`alerts_subscribe`) push `alert_triggered`, `alert_state`
//!   and `alert_deleted`; see `docs/api-alerts.md`.

use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use axum::{
    extract::{
        State, WebSocketUpgrade,
        ws::{CloseFrame, Message, WebSocket},
    },
    http::{HeaderMap, header},
    response::{IntoResponse, Response},
};
use candela_market::Realtime;
use candela_model::{Bar, Instrument, Quote, Symbol, Tick, Timeframe};
use candela_paper::EventRecord;
use serde::{Deserialize, Serialize};
use tokio::{
    sync::{broadcast, mpsc},
    task::JoinHandle,
    time::{Instant, MissedTickBehavior},
};
use uuid::Uuid;

use crate::{
    AppState,
    alerts::{AlertView, Notice, TriggerView},
    drawings::DrawingsChanged,
    error::ApiError,
    market::{
        Resolved,
        hub::{HubEvent, StreamStatus, Subscription},
        now_ms,
    },
    paper::{AccountView, Push},
    scripts::ScriptsChanged,
    workspace::WorkspaceChanged,
};

/// Time allowed for the first `auth` message.
pub const AUTH_TIMEOUT: Duration = Duration::from_secs(10);
/// Most symbols per connection.
pub const MAX_SYMBOLS: usize = 100;
/// Most bar timeframes per symbol and connection.
pub const MAX_TIMEFRAMES: usize = 8;
/// Interval of server pings (keeps proxies from closing idle sockets).
const PING_INTERVAL: Duration = Duration::from_secs(30);
/// Close code for missing, invalid or expired tokens.
pub const CLOSE_UNAUTHORIZED: u16 = 4401;
/// Largest accepted client message.
const MAX_MESSAGE_BYTES: usize = 16 * 1024;

// ---- Protocol (part of the API contract) ----

/// Client → server.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ClientMessage {
    /// Authenticate, or extend the session with a fresh access token.
    Auth { token: String },
    /// Start trades/quotes of `symbol`, plus bar updates of `timeframe` if given.
    Subscribe {
        #[serde(default)]
        id: Option<u64>,
        symbol: String,
        #[serde(default)]
        timeframe: Option<String>,
    },
    /// Stop bar updates of `timeframe`, or the whole symbol if omitted.
    Unsubscribe {
        #[serde(default)]
        id: Option<u64>,
        symbol: String,
        #[serde(default)]
        timeframe: Option<String>,
    },
    Ping {
        #[serde(default)]
        id: Option<u64>,
    },
    /// Start real-time updates of one of the user's paper accounts.
    AccountSubscribe {
        #[serde(default)]
        id: Option<u64>,
        account: Uuid,
    },
    /// Stop updates of a paper account.
    AccountUnsubscribe {
        #[serde(default)]
        id: Option<u64>,
        account: Uuid,
    },
    /// Start `drawings_changed` messages for every symbol of the user.
    DrawingsSubscribe {
        #[serde(default)]
        id: Option<u64>,
    },
    /// Stop `drawings_changed` messages.
    DrawingsUnsubscribe {
        #[serde(default)]
        id: Option<u64>,
    },
    /// Start `scripts_changed` messages for every script of the user.
    ScriptsSubscribe {
        #[serde(default)]
        id: Option<u64>,
    },
    /// Stop `scripts_changed` messages.
    ScriptsUnsubscribe {
        #[serde(default)]
        id: Option<u64>,
    },
    /// Start `workspace_changed` messages for every watchlist and layout.
    WorkspaceSubscribe {
        #[serde(default)]
        id: Option<u64>,
    },
    /// Stop `workspace_changed` messages.
    WorkspaceUnsubscribe {
        #[serde(default)]
        id: Option<u64>,
    },
    /// Start alert notices (`alert_triggered`, `alert_state`, `alert_deleted`).
    AlertsSubscribe {
        #[serde(default)]
        id: Option<u64>,
    },
    /// Stop alert notices.
    AlertsUnsubscribe {
        #[serde(default)]
        id: Option<u64>,
    },
}

/// Server → client.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    /// Authenticated; `expires_at` is the token's expiry (UTC ms).
    Ready {
        user_id: Uuid,
        expires_at: i64,
    },
    Subscribed {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        symbol: String,
        /// Where the data comes from (differs from `symbol` on fallback).
        source: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        timeframe: Option<String>,
        realtime: Realtime,
    },
    Unsubscribed {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        symbol: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        timeframe: Option<String>,
    },
    Trade {
        symbol: String,
        #[serde(flatten)]
        tick: Tick,
    },
    Quote {
        symbol: String,
        #[serde(flatten)]
        quote: Quote,
    },
    /// A new or updated bar; the same `bar.time` repeats while it forms. The
    /// previous bar may still get updates until it arrives with `closed: true`.
    Bar {
        symbol: String,
        timeframe: String,
        bar: Bar,
        closed: bool,
    },
    /// Upstream state of `symbol`. On `closed`, the subscription is gone.
    Status {
        symbol: String,
        state: StreamStatus,
    },
    Error {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        /// Same codes as the REST API, plus `lagged`, `not_subscribed`,
        /// `too_many_subscriptions` and `token_expired`.
        code: &'static str,
        message: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        symbol: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        account: Option<Uuid>,
    },
    Pong {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
    },
    AccountSubscribed {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        account: Uuid,
    },
    AccountUnsubscribed {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        account: Uuid,
    },
    /// The account's full state: right after `account_subscribed`, after
    /// every change, and at most once per second while prices move.
    Account {
        account: Box<AccountView>,
    },
    /// Events appended to the account's log, oldest first (always followed
    /// by an `account` message with the new state).
    AccountEvents {
        account: Uuid,
        events: Vec<EventRecord>,
    },
    /// The account was deleted; its subscription is gone.
    AccountDeleted {
        account: Uuid,
    },
    DrawingsSubscribed {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
    },
    DrawingsUnsubscribed {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
    },
    /// A symbol's drawings were written (by any client of the user, this one
    /// included): `version` is the new version, `count` the number of drawings.
    DrawingsChanged {
        #[serde(flatten)]
        change: DrawingsChanged,
    },
    /// `dropped` notifications were lost (slow connection): compare every
    /// symbol's version with `GET /drawings`.
    DrawingsLagged {
        dropped: u64,
    },
    ScriptsSubscribed {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
    },
    ScriptsUnsubscribed {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
    },
    /// A script was written or deleted (by any client of the user, this one
    /// included): `version` is the new version.
    ScriptsChanged {
        #[serde(flatten)]
        change: ScriptsChanged,
    },
    /// `dropped` notifications were lost (slow connection): compare every
    /// script's version with `GET /scripts`.
    ScriptsLagged {
        dropped: u64,
    },
    WorkspaceSubscribed {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
    },
    WorkspaceUnsubscribed {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
    },
    /// A watchlist or layout was written or deleted (by any client of the
    /// user, this one included): `version` is the new version.
    WorkspaceChanged {
        #[serde(flatten)]
        change: WorkspaceChanged,
    },
    /// `dropped` notifications were lost (slow connection): compare the
    /// versions with `GET /watchlists` and `GET /layouts`.
    WorkspaceLagged {
        dropped: u64,
    },
    AlertsSubscribed {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
    },
    AlertsUnsubscribed {
        #[serde(skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
    },
    /// An alert fired (`trigger.delivery` is still `null`).
    AlertTriggered {
        alert_id: Uuid,
        trigger: TriggerView,
    },
    /// An alert was created or changed, by any client or by the server
    /// (triggered, expired, paused with an error).
    AlertState {
        alert: Box<AlertView>,
    },
    AlertDeleted {
        alert_id: Uuid,
    },
    /// `dropped` notices were lost (slow connection): reload `GET /alerts`.
    AlertsLagged {
        dropped: u64,
    },
}

impl ServerMessage {
    fn error(id: Option<u64>, code: &'static str, message: impl Into<String>) -> Self {
        Self::Error {
            id,
            code,
            message: message.into(),
            symbol: None,
            account: None,
        }
    }

    fn api_error(id: Option<u64>, symbol: &str, err: &ApiError) -> Self {
        let mut message = err.to_string();
        match err {
            ApiError::Validation(fields) => {
                for f in fields {
                    message = format!("{message}: {} {}", f.field, f.message);
                }
            }
            _ => {
                if let Some(detail) = err.detail() {
                    message = format!("{message}: {detail}");
                }
            }
        }
        if let ApiError::Internal(e) = err {
            tracing::error!(error = %format!("{e:#}"), "internal error on websocket");
        }
        Self::Error {
            id,
            code: err.code(),
            message,
            symbol: Some(symbol.to_owned()),
            account: None,
        }
    }
}

/// Upgrade to the market WebSocket.
#[utoipa::path(get, path = "/api/v1/ws", tag = "market", operation_id = "open_websocket",
    responses(
        (status = 101, description = "Switching protocols; see docs/api-market.md for the message schema"),
        (status = 403, description = "`origin_not_allowed`: the `Origin` header is neither this server's origin nor in `CANDELA_CORS_ORIGINS`", body = crate::error::Problem, content_type = "application/problem+json"),
    ))]
pub async fn handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    // Browsers always send `Origin` on a WebSocket handshake and do not apply
    // CORS to it, so a page on any site could open a socket here. Only the
    // server's own origin and `CANDELA_CORS_ORIGINS` may; native clients send
    // no `Origin` and are let through (they authenticate like everyone else).
    if let Some(origin) = headers.get(header::ORIGIN)
        && !origin
            .to_str()
            .is_ok_and(|o| state.config.is_allowed_origin(o))
    {
        return ApiError::OriginNotAllowed.into_response();
    }
    let pre_auth = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.strip_prefix("Bearer ")
                .or_else(|| v.strip_prefix("bearer "))
        })
        .and_then(|token| state.jwt.verify(token.trim()))
        .map(|claims| (claims.sub, claims.exp));
    ws.max_message_size(MAX_MESSAGE_BYTES)
        .on_upgrade(move |socket| async move {
            Connection::new(state, socket, pre_auth).run().await;
        })
}

// ---- Connection ----

/// What a forwarder task hands to the connection.
enum Forward {
    Event(HubEvent),
    Lagged(u64),
    Closed,
}

struct ConnSub {
    /// Distinguishes re-subscriptions of the same symbol.
    id: u64,
    resolved: Resolved,
    instrument: Instrument,
    sub: Subscription,
    forwarder: JoinHandle<()>,
}

impl Drop for ConnSub {
    fn drop(&mut self) {
        self.forwarder.abort();
    }
}

struct Connection {
    state: AppState,
    socket: WebSocket,
    user: Option<Uuid>,
    /// Token expiry (or the auth deadline before authentication).
    deadline: Instant,
    subs: HashMap<Symbol, ConnSub>,
    next_sub: u64,
    events_tx: mpsc::Sender<(Symbol, u64, Forward)>,
    events_rx: mpsc::Receiver<(Symbol, u64, Forward)>,
    /// Paper account updates of this user (after the first `account_subscribe`).
    pushes: Option<broadcast::Receiver<Push>>,
    accounts: HashSet<Uuid>,
    /// Drawing changes of this user (after `drawings_subscribe`).
    drawing_changes: Option<broadcast::Receiver<DrawingsChanged>>,
    /// Script changes of this user (after `scripts_subscribe`).
    script_changes: Option<broadcast::Receiver<ScriptsChanged>>,
    /// Watchlist and layout changes of this user (after `workspace_subscribe`).
    workspace_changes: Option<broadcast::Receiver<WorkspaceChanged>>,
    /// Alert notices of this user (after `alerts_subscribe`).
    alert_notices: Option<broadcast::Receiver<Notice>>,
}

/// Monotonic instant of a UTC expiry in seconds.
fn instant_at(exp_secs: i64) -> Instant {
    let remaining = exp_secs
        .saturating_mul(1000)
        .saturating_sub(now_ms())
        .max(0);
    Instant::now() + Duration::from_millis(u64::try_from(remaining).unwrap_or(0))
}

enum Flow {
    Continue,
    Stop,
}

impl Connection {
    fn new(state: AppState, socket: WebSocket, pre_auth: Option<(Uuid, i64)>) -> Self {
        let (events_tx, events_rx) = mpsc::channel(256);
        Self {
            state,
            socket,
            user: pre_auth.map(|(user, _)| user),
            deadline: pre_auth
                .map_or_else(|| Instant::now() + AUTH_TIMEOUT, |(_, exp)| instant_at(exp)),
            subs: HashMap::new(),
            next_sub: 0,
            events_tx,
            events_rx,
            pushes: None,
            accounts: HashSet::new(),
            drawing_changes: None,
            script_changes: None,
            workspace_changes: None,
            alert_notices: None,
        }
    }

    async fn send(&mut self, msg: &ServerMessage) -> Flow {
        let Ok(text) = serde_json::to_string(msg) else {
            return Flow::Continue;
        };
        match self.socket.send(Message::Text(text.into())).await {
            Ok(()) => Flow::Continue,
            Err(_) => Flow::Stop,
        }
    }

    async fn close(&mut self, code: u16, reason: &'static str) {
        let _ = self
            .socket
            .send(Message::Close(Some(CloseFrame {
                code,
                reason: reason.into(),
            })))
            .await;
    }

    async fn run(mut self) {
        if let Some(user) = self.user {
            let expires_at = self.deadline_ms();
            if let Flow::Stop = self
                .send(&ServerMessage::Ready {
                    user_id: user,
                    expires_at,
                })
                .await
            {
                return;
            }
        }
        let mut ping = tokio::time::interval(PING_INTERVAL);
        ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
        ping.tick().await;

        loop {
            let flow = tokio::select! {
                msg = self.socket.recv() => match msg {
                    Some(Ok(Message::Text(text))) => self.on_text(text.as_str()).await,
                    Some(Ok(Message::Binary(_))) => {
                        self.send(&ServerMessage::error(None, "bad_request", "send JSON text frames")).await
                    }
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => Flow::Stop,
                    Some(Ok(_)) => Flow::Continue, // ping/pong are handled by axum
                },
                Some((symbol, id, fwd)) = self.events_rx.recv() => self.on_forward(symbol, id, fwd).await,
                push = next_push(&mut self.pushes) => self.on_push(push).await,
                change = next_change(&mut self.drawing_changes) => self.on_drawings(change).await,
                change = next_change(&mut self.script_changes) => self.on_scripts(change).await,
                change = next_change(&mut self.workspace_changes) => self.on_workspace(change).await,
                notice = next_notice(&mut self.alert_notices) => self.on_alert(notice).await,
                () = tokio::time::sleep_until(self.deadline) => {
                    let (code, message) = if self.user.is_some() {
                        ("token_expired", "access token expired; reconnect")
                    } else {
                        ("unauthorized", "send {\"op\":\"auth\"} first")
                    };
                    let _ = self.send(&ServerMessage::error(None, code, message)).await;
                    self.close(CLOSE_UNAUTHORIZED, code).await;
                    Flow::Stop
                }
                _ = ping.tick() => match self.socket.send(Message::Ping(Default::default())).await {
                    Ok(()) => Flow::Continue,
                    Err(_) => Flow::Stop,
                },
            };
            if let Flow::Stop = flow {
                break;
            }
        }
        // Dropping `subs` leaves every hub channel.
    }

    fn deadline_ms(&self) -> i64 {
        let left = self.deadline.saturating_duration_since(Instant::now());
        now_ms() + i64::try_from(left.as_millis()).unwrap_or(0)
    }

    async fn on_text(&mut self, text: &str) -> Flow {
        let msg = match serde_json::from_str::<ClientMessage>(text) {
            Ok(msg) => msg,
            Err(err) => {
                return self
                    .send(&ServerMessage::error(
                        None,
                        "bad_request",
                        format!("invalid message: {err}"),
                    ))
                    .await;
            }
        };
        if let ClientMessage::Auth { token } = msg {
            return self.on_auth(&token).await;
        }
        let Some(user) = self.user else {
            let _ = self
                .send(&ServerMessage::error(
                    None,
                    "unauthorized",
                    "send {\"op\":\"auth\"} first",
                ))
                .await;
            self.close(CLOSE_UNAUTHORIZED, "unauthorized").await;
            return Flow::Stop;
        };
        match msg {
            ClientMessage::Auth { .. } => Flow::Continue,
            ClientMessage::Ping { id } => self.send(&ServerMessage::Pong { id }).await,
            ClientMessage::Subscribe {
                id,
                symbol,
                timeframe,
            } => {
                let reply = match self
                    .subscribe(user, id, &symbol, timeframe.as_deref())
                    .await
                {
                    Ok(reply) => reply,
                    Err(err) => err,
                };
                self.send(&reply).await
            }
            ClientMessage::Unsubscribe {
                id,
                symbol,
                timeframe,
            } => {
                let reply = self.unsubscribe(id, &symbol, timeframe.as_deref());
                self.send(&reply).await
            }
            ClientMessage::AccountSubscribe { id, account } => {
                self.account_subscribe(user, id, account).await
            }
            ClientMessage::AccountUnsubscribe { id, account } => {
                let reply = if self.accounts.remove(&account) {
                    ServerMessage::AccountUnsubscribed { id, account }
                } else {
                    ServerMessage::Error {
                        id,
                        code: "not_subscribed",
                        message: "not subscribed".into(),
                        symbol: None,
                        account: Some(account),
                    }
                };
                self.send(&reply).await
            }
            ClientMessage::DrawingsSubscribe { id } => {
                if self.drawing_changes.is_none() {
                    self.drawing_changes = Some(self.state.drawings.subscribe(user));
                }
                self.send(&ServerMessage::DrawingsSubscribed { id }).await
            }
            ClientMessage::AlertsSubscribe { id } => {
                if self.alert_notices.is_none() {
                    self.alert_notices = Some(self.state.alerts.subscribe(user));
                }
                self.send(&ServerMessage::AlertsSubscribed { id }).await
            }
            ClientMessage::AlertsUnsubscribe { id } => {
                let reply = if self.alert_notices.take().is_some() {
                    ServerMessage::AlertsUnsubscribed { id }
                } else {
                    ServerMessage::error(id, "not_subscribed", "not subscribed to alerts")
                };
                self.send(&reply).await
            }
            ClientMessage::ScriptsSubscribe { id } => {
                if self.script_changes.is_none() {
                    self.script_changes = Some(self.state.scripts.subscribe(user));
                }
                self.send(&ServerMessage::ScriptsSubscribed { id }).await
            }
            ClientMessage::ScriptsUnsubscribe { id } => {
                let reply = if self.script_changes.take().is_some() {
                    ServerMessage::ScriptsUnsubscribed { id }
                } else {
                    ServerMessage::error(id, "not_subscribed", "not subscribed to scripts")
                };
                self.send(&reply).await
            }
            ClientMessage::WorkspaceSubscribe { id } => {
                if self.workspace_changes.is_none() {
                    self.workspace_changes = Some(self.state.workspace.subscribe(user));
                }
                self.send(&ServerMessage::WorkspaceSubscribed { id }).await
            }
            ClientMessage::WorkspaceUnsubscribe { id } => {
                let reply = if self.workspace_changes.take().is_some() {
                    ServerMessage::WorkspaceUnsubscribed { id }
                } else {
                    ServerMessage::error(id, "not_subscribed", "not subscribed to the workspace")
                };
                self.send(&reply).await
            }
            ClientMessage::DrawingsUnsubscribe { id } => {
                let reply = if self.drawing_changes.take().is_some() {
                    ServerMessage::DrawingsUnsubscribed { id }
                } else {
                    ServerMessage::error(id, "not_subscribed", "not subscribed to drawings")
                };
                self.send(&reply).await
            }
        }
    }

    async fn on_alert(&mut self, notice: Result<Notice, broadcast::error::RecvError>) -> Flow {
        let msg = match notice {
            Ok(Notice::Triggered { alert_id, trigger }) => {
                ServerMessage::AlertTriggered { alert_id, trigger }
            }
            Ok(Notice::State(alert)) => ServerMessage::AlertState { alert },
            Ok(Notice::Deleted { alert_id }) => ServerMessage::AlertDeleted { alert_id },
            Err(broadcast::error::RecvError::Lagged(dropped)) => {
                ServerMessage::AlertsLagged { dropped }
            }
            Err(broadcast::error::RecvError::Closed) => {
                // The engine forgot the channel; listen on a new one.
                self.alert_notices = self.user.map(|u| self.state.alerts.subscribe(u));
                ServerMessage::AlertsLagged { dropped: 0 }
            }
        };
        self.send(&msg).await
    }

    async fn on_drawings(
        &mut self,
        change: Result<DrawingsChanged, broadcast::error::RecvError>,
    ) -> Flow {
        let msg = match change {
            Ok(change) => ServerMessage::DrawingsChanged { change },
            Err(broadcast::error::RecvError::Lagged(dropped)) => {
                ServerMessage::DrawingsLagged { dropped }
            }
            Err(broadcast::error::RecvError::Closed) => {
                // The notifier forgot the channel; listen on a new one.
                self.drawing_changes = self.user.map(|u| self.state.drawings.subscribe(u));
                ServerMessage::DrawingsLagged { dropped: 0 }
            }
        };
        self.send(&msg).await
    }

    async fn on_scripts(
        &mut self,
        change: Result<ScriptsChanged, broadcast::error::RecvError>,
    ) -> Flow {
        let msg = match change {
            Ok(change) => ServerMessage::ScriptsChanged { change },
            Err(broadcast::error::RecvError::Lagged(dropped)) => {
                ServerMessage::ScriptsLagged { dropped }
            }
            Err(broadcast::error::RecvError::Closed) => {
                // The notifier forgot the channel; listen on a new one.
                self.script_changes = self.user.map(|u| self.state.scripts.subscribe(u));
                ServerMessage::ScriptsLagged { dropped: 0 }
            }
        };
        self.send(&msg).await
    }

    async fn on_workspace(
        &mut self,
        change: Result<WorkspaceChanged, broadcast::error::RecvError>,
    ) -> Flow {
        let msg = match change {
            Ok(change) => ServerMessage::WorkspaceChanged { change },
            Err(broadcast::error::RecvError::Lagged(dropped)) => {
                ServerMessage::WorkspaceLagged { dropped }
            }
            Err(broadcast::error::RecvError::Closed) => {
                // The notifier forgot the channel; listen on a new one.
                self.workspace_changes = self.user.map(|u| self.state.workspace.subscribe(u));
                ServerMessage::WorkspaceLagged { dropped: 0 }
            }
        };
        self.send(&msg).await
    }

    async fn account_subscribe(&mut self, user: Uuid, id: Option<u64>, account: Uuid) -> Flow {
        // Listen first, so no change between the snapshot and the first push is lost.
        if self.pushes.is_none() {
            self.pushes = Some(self.state.paper.subscribe_user(user));
        }
        match self.state.paper.view(user, account).await {
            Ok(view) => {
                self.accounts.insert(account);
                if let Flow::Stop = self
                    .send(&ServerMessage::AccountSubscribed { id, account })
                    .await
                {
                    return Flow::Stop;
                }
                self.send(&ServerMessage::Account {
                    account: Box::new(view),
                })
                .await
            }
            Err(err) => {
                if let ApiError::Internal(e) = &err {
                    tracing::error!(error = %format!("{e:#}"), "internal error on websocket");
                }
                self.send(&ServerMessage::Error {
                    id,
                    code: err.code(),
                    message: err.to_string(),
                    symbol: None,
                    account: Some(account),
                })
                .await
            }
        }
    }

    async fn on_push(&mut self, push: Result<Push, broadcast::error::RecvError>) -> Flow {
        let msg = match push {
            Ok(Push::Events { account, events }) if self.accounts.contains(&account) => {
                ServerMessage::AccountEvents {
                    account,
                    events: events.to_vec(),
                }
            }
            Ok(Push::State(view)) if self.accounts.contains(&view.id) => ServerMessage::Account {
                account: Box::new((*view).clone()),
            },
            Ok(Push::Deleted { account }) if self.accounts.remove(&account) => {
                ServerMessage::AccountDeleted { account }
            }
            Ok(_) => return Flow::Continue,
            Err(broadcast::error::RecvError::Lagged(n)) => {
                // Events were lost: say so, then resend every account's state.
                let lagged = ServerMessage::error(
                    None,
                    "lagged",
                    format!(
                        "{n} account updates dropped: the connection is too slow; reload events with GET /paper/accounts/{{id}}/events"
                    ),
                );
                if let Flow::Stop = self.send(&lagged).await {
                    return Flow::Stop;
                }
                let Some(user) = self.user else {
                    return Flow::Continue;
                };
                let accounts: Vec<Uuid> = self.accounts.iter().copied().collect();
                for account in accounts {
                    match self.state.paper.view(user, account).await {
                        Ok(view) => {
                            let msg = ServerMessage::Account {
                                account: Box::new(view),
                            };
                            if let Flow::Stop = self.send(&msg).await {
                                return Flow::Stop;
                            }
                        }
                        Err(_) => {
                            self.accounts.remove(&account);
                        }
                    }
                }
                return Flow::Continue;
            }
            Err(broadcast::error::RecvError::Closed) => {
                self.pushes = None;
                return Flow::Continue;
            }
        };
        self.send(&msg).await
    }

    async fn on_auth(&mut self, token: &str) -> Flow {
        match self.state.jwt.verify(token.trim()) {
            Some(claims) if self.user.is_none_or(|u| u == claims.sub) => {
                self.user = Some(claims.sub);
                self.deadline = instant_at(claims.exp);
                let msg = ServerMessage::Ready {
                    user_id: claims.sub,
                    expires_at: claims.exp.saturating_mul(1000),
                };
                self.send(&msg).await
            }
            _ => {
                let _ = self
                    .send(&ServerMessage::error(
                        None,
                        "unauthorized",
                        "invalid or expired access token",
                    ))
                    .await;
                self.close(CLOSE_UNAUTHORIZED, "unauthorized").await;
                Flow::Stop
            }
        }
    }

    async fn subscribe(
        &mut self,
        user: Uuid,
        id: Option<u64>,
        raw_symbol: &str,
        raw_timeframe: Option<&str>,
    ) -> Result<ServerMessage, ServerMessage> {
        let invalid = |field: &str, message: &str| {
            let mut e =
                ServerMessage::error(id, "validation_failed", format!("{field}: {message}"));
            if let ServerMessage::Error { symbol, .. } = &mut e {
                *symbol = Some(raw_symbol.to_owned());
            }
            e
        };
        let symbol: Symbol = raw_symbol
            .parse()
            .map_err(|_| invalid("symbol", "expected PROVIDER:TICKER"))?;
        let timeframe = raw_timeframe
            .map(str::parse::<Timeframe>)
            .transpose()
            .map_err(|_| invalid("timeframe", "expected Pine notation, e.g. 1, 60, 1D"))?;

        if !self.subs.contains_key(&symbol) {
            if self.subs.len() >= MAX_SYMBOLS {
                return Err(ServerMessage::error(
                    id,
                    "too_many_subscriptions",
                    format!("at most {MAX_SYMBOLS} symbols per connection"),
                ));
            }
            let api = |e: ApiError| ServerMessage::api_error(id, raw_symbol, &e);
            let resolved = self
                .state
                .market
                .resolve(&self.state.db, user, &symbol)
                .await
                .map_err(api)?;
            let instrument = resolved
                .provider
                .instrument(resolved.source.ticker())
                .await
                .map_err(|e| api(e.into()))?;
            let (sub, rx) = self.state.market.hub.subscribe(
                resolved.owner,
                resolved.provider.clone(),
                instrument.clone(),
            );
            self.next_sub += 1;
            let sub_id = self.next_sub;
            let forwarder =
                tokio::spawn(forward(symbol.clone(), sub_id, rx, self.events_tx.clone()));
            self.subs.insert(
                symbol.clone(),
                ConnSub {
                    id: sub_id,
                    resolved,
                    instrument,
                    sub,
                    forwarder,
                },
            );
        }

        let db = self.state.db.clone();
        let entry = self
            .subs
            .get_mut(&symbol)
            .ok_or_else(|| ServerMessage::error(id, "internal", "subscription vanished"))?;
        if let Some(tf) = timeframe
            && !entry.sub.timeframes().contains(&tf)
        {
            if entry.sub.timeframes().len() >= MAX_TIMEFRAMES {
                return Err(ServerMessage::error(
                    id,
                    "too_many_subscriptions",
                    format!("at most {MAX_TIMEFRAMES} timeframes per symbol"),
                ));
            }
            if entry.sub.add_timeframe(tf) {
                let seed = self
                    .state
                    .market
                    .seed(&db, &entry.resolved, &entry.instrument, tf)
                    .await;
                entry.sub.seed(tf, seed);
            }
        }
        Ok(ServerMessage::Subscribed {
            id,
            symbol: symbol.to_string(),
            source: entry.resolved.source.to_string(),
            timeframe: timeframe.map(|tf| tf.to_string()),
            realtime: entry.resolved.provider.capabilities().realtime,
        })
    }

    fn unsubscribe(
        &mut self,
        id: Option<u64>,
        raw_symbol: &str,
        raw_timeframe: Option<&str>,
    ) -> ServerMessage {
        let not_subscribed = || ServerMessage::Error {
            id,
            code: "not_subscribed",
            message: "not subscribed".into(),
            symbol: Some(raw_symbol.to_owned()),
            account: None,
        };
        let Ok(symbol) = raw_symbol.parse::<Symbol>() else {
            return not_subscribed();
        };
        match raw_timeframe {
            None => {
                if self.subs.remove(&symbol).is_none() {
                    return not_subscribed();
                }
            }
            Some(raw) => {
                let (Ok(tf), Some(entry)) = (raw.parse::<Timeframe>(), self.subs.get_mut(&symbol))
                else {
                    return not_subscribed();
                };
                if !entry.sub.timeframes().contains(&tf) {
                    return not_subscribed();
                }
                entry.sub.remove_timeframe(tf);
            }
        }
        ServerMessage::Unsubscribed {
            id,
            symbol: symbol.to_string(),
            timeframe: raw_timeframe.map(str::to_owned),
        }
    }

    async fn on_forward(&mut self, symbol: Symbol, sub_id: u64, fwd: Forward) -> Flow {
        let Some(entry) = self.subs.get(&symbol).filter(|e| e.id == sub_id) else {
            return Flow::Continue; // from an earlier subscription
        };
        let name = symbol.to_string();
        let msg = match fwd {
            Forward::Event(HubEvent::Trade(tick)) => ServerMessage::Trade { symbol: name, tick },
            Forward::Event(HubEvent::Quote(quote)) => ServerMessage::Quote {
                symbol: name,
                quote,
            },
            Forward::Event(HubEvent::Bar {
                timeframe,
                bar,
                closed,
            }) => {
                if !entry.sub.timeframes().contains(&timeframe) {
                    return Flow::Continue;
                }
                ServerMessage::Bar {
                    symbol: name,
                    timeframe: timeframe.to_string(),
                    bar,
                    closed,
                }
            }
            Forward::Event(HubEvent::Status(state)) => {
                if state == StreamStatus::Closed {
                    self.subs.remove(&symbol);
                }
                ServerMessage::Status {
                    symbol: name,
                    state,
                }
            }
            Forward::Lagged(n) => ServerMessage::Error {
                id: None,
                code: "lagged",
                message: format!("{n} updates dropped: the connection is too slow"),
                symbol: Some(name),
                account: None,
            },
            Forward::Closed => {
                self.subs.remove(&symbol);
                ServerMessage::Status {
                    symbol: name,
                    state: StreamStatus::Closed,
                }
            }
        };
        self.send(&msg).await
    }
}

/// The next paper push, or never without a receiver.
async fn next_push(
    rx: &mut Option<broadcast::Receiver<Push>>,
) -> Result<Push, broadcast::error::RecvError> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

/// The next drawings, scripts or workspace notification, or never without a receiver.
async fn next_change<T: Clone>(
    rx: &mut Option<broadcast::Receiver<T>>,
) -> Result<T, broadcast::error::RecvError> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

/// The next alert notice, or never without a receiver.
async fn next_notice(
    rx: &mut Option<broadcast::Receiver<Notice>>,
) -> Result<Notice, broadcast::error::RecvError> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

/// Copies one channel's events into the connection's queue.
async fn forward(
    symbol: Symbol,
    sub_id: u64,
    mut rx: broadcast::Receiver<HubEvent>,
    tx: mpsc::Sender<(Symbol, u64, Forward)>,
) {
    loop {
        let (fwd, last) = match rx.recv().await {
            Ok(event) => {
                let last = matches!(event, HubEvent::Status(StreamStatus::Closed));
                (Forward::Event(event), last)
            }
            Err(broadcast::error::RecvError::Lagged(n)) => (Forward::Lagged(n), false),
            Err(broadcast::error::RecvError::Closed) => (Forward::Closed, true),
        };
        if tx.send((symbol.clone(), sub_id, fwd)).await.is_err() || last {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use serde_json::{Value, json};

    use super::*;
    use crate::workspace::Kind;

    #[test]
    fn client_messages_parse() {
        let m: ClientMessage = serde_json::from_str(r#"{"op":"auth","token":"t"}"#).unwrap();
        assert_eq!(m, ClientMessage::Auth { token: "t".into() });
        let m: ClientMessage = serde_json::from_str(
            r#"{"op":"subscribe","id":7,"symbol":"BINANCE:BTCUSDT","timeframe":"5"}"#,
        )
        .unwrap();
        assert_eq!(
            m,
            ClientMessage::Subscribe {
                id: Some(7),
                symbol: "BINANCE:BTCUSDT".into(),
                timeframe: Some("5".into())
            }
        );
        let m: ClientMessage =
            serde_json::from_str(r#"{"op":"unsubscribe","symbol":"YAHOO:ES=F"}"#).unwrap();
        assert_eq!(
            m,
            ClientMessage::Unsubscribe {
                id: None,
                symbol: "YAHOO:ES=F".into(),
                timeframe: None
            }
        );
        let m: ClientMessage = serde_json::from_str(r#"{"op":"ping"}"#).unwrap();
        assert_eq!(m, ClientMessage::Ping { id: None });
        let m: ClientMessage = serde_json::from_str(
            r#"{"op":"account_subscribe","id":2,"account":"6f1c2a52-0f3e-4b39-9d2b-3f0f5b1c9a10"}"#,
        )
        .unwrap();
        assert_eq!(
            m,
            ClientMessage::AccountSubscribe {
                id: Some(2),
                account: "6f1c2a52-0f3e-4b39-9d2b-3f0f5b1c9a10".parse().unwrap()
            }
        );
        assert!(
            serde_json::from_str::<ClientMessage>(r#"{"op":"account_unsubscribe","account":"x"}"#)
                .is_err()
        );
        let m: ClientMessage =
            serde_json::from_str(r#"{"op":"drawings_subscribe","id":4}"#).unwrap();
        assert_eq!(m, ClientMessage::DrawingsSubscribe { id: Some(4) });
        let m: ClientMessage = serde_json::from_str(r#"{"op":"drawings_unsubscribe"}"#).unwrap();
        assert_eq!(m, ClientMessage::DrawingsUnsubscribe { id: None });
        let m: ClientMessage =
            serde_json::from_str(r#"{"op":"scripts_subscribe","id":6}"#).unwrap();
        assert_eq!(m, ClientMessage::ScriptsSubscribe { id: Some(6) });
        let m: ClientMessage = serde_json::from_str(r#"{"op":"scripts_unsubscribe"}"#).unwrap();
        assert_eq!(m, ClientMessage::ScriptsUnsubscribe { id: None });
        let m: ClientMessage =
            serde_json::from_str(r#"{"op":"workspace_subscribe","id":7}"#).unwrap();
        assert_eq!(m, ClientMessage::WorkspaceSubscribe { id: Some(7) });
        let m: ClientMessage = serde_json::from_str(r#"{"op":"workspace_unsubscribe"}"#).unwrap();
        assert_eq!(m, ClientMessage::WorkspaceUnsubscribe { id: None });
        let m: ClientMessage = serde_json::from_str(r#"{"op":"alerts_subscribe","id":5}"#).unwrap();
        assert_eq!(m, ClientMessage::AlertsSubscribe { id: Some(5) });
        let m: ClientMessage = serde_json::from_str(r#"{"op":"alerts_unsubscribe"}"#).unwrap();
        assert_eq!(m, ClientMessage::AlertsUnsubscribe { id: None });
        assert!(serde_json::from_str::<ClientMessage>(r#"{"op":"nope"}"#).is_err());
        assert!(serde_json::from_str::<ClientMessage>(r#"{"op":"subscribe"}"#).is_err());
    }

    fn json(msg: ServerMessage) -> Value {
        serde_json::to_value(msg).unwrap()
    }

    #[test]
    fn server_messages_serialise() {
        assert_eq!(
            json(ServerMessage::Trade {
                symbol: "BINANCE:BTCUSDT".into(),
                tick: Tick {
                    time: 1,
                    price: 2.5,
                    size: 0.1
                }
            }),
            json!({"type": "trade", "symbol": "BINANCE:BTCUSDT", "time": 1, "price": 2.5, "size": 0.1})
        );
        assert_eq!(
            json(ServerMessage::Bar {
                symbol: "BINANCE:BTCUSDT".into(),
                timeframe: "5".into(),
                bar: Bar {
                    time: 0,
                    open: 1.0,
                    high: 2.0,
                    low: 0.5,
                    close: 1.5,
                    volume: 10.0
                },
                closed: false,
            }),
            json!({"type": "bar", "symbol": "BINANCE:BTCUSDT", "timeframe": "5",
                   "bar": {"time": 0, "open": 1.0, "high": 2.0, "low": 0.5, "close": 1.5, "volume": 10.0},
                   "closed": false})
        );
        assert_eq!(
            json(ServerMessage::Subscribed {
                id: None,
                symbol: "ALPACA:AAPL".into(),
                source: "YAHOO:AAPL".into(),
                timeframe: None,
                realtime: Realtime::Delayed { minutes: 15 },
            }),
            json!({"type": "subscribed", "symbol": "ALPACA:AAPL", "source": "YAHOO:AAPL",
                   "realtime": {"type": "delayed", "minutes": 15}})
        );
        assert_eq!(
            json(ServerMessage::Status {
                symbol: "YAHOO:ES=F".into(),
                state: StreamStatus::Reconnecting
            }),
            json!({"type": "status", "symbol": "YAHOO:ES=F", "state": "reconnecting"})
        );
        assert_eq!(
            json(ServerMessage::error(Some(3), "unauthorized", "no")),
            json!({"type": "error", "id": 3, "code": "unauthorized", "message": "no"})
        );
        assert_eq!(
            json(ServerMessage::Pong { id: None }),
            json!({"type": "pong"})
        );
        let account: Uuid = "6f1c2a52-0f3e-4b39-9d2b-3f0f5b1c9a10".parse().unwrap();
        assert_eq!(
            json(ServerMessage::AccountEvents {
                account,
                events: vec![EventRecord {
                    seq: 3,
                    time: 5,
                    event: candela_paper::Event::OrderTriggered {
                        order_id: candela_paper::OrderId(1)
                    },
                }],
            }),
            json!({"type": "account_events", "account": account,
                   "events": [{"seq": 3, "time": 5, "event": {"type": "order_triggered", "order_id": 1}}]})
        );
        assert_eq!(
            json(ServerMessage::AccountDeleted { account }),
            json!({"type": "account_deleted", "account": account})
        );
        assert_eq!(
            json(ServerMessage::AccountSubscribed { id: None, account }),
            json!({"type": "account_subscribed", "account": account})
        );
        assert_eq!(
            json(ServerMessage::DrawingsChanged {
                change: DrawingsChanged {
                    symbol: "BINANCE:BTCUSDT".into(),
                    version: 4,
                    count: 2
                }
            }),
            json!({"type": "drawings_changed", "symbol": "BINANCE:BTCUSDT", "version": 4, "count": 2})
        );
        assert_eq!(
            json(ServerMessage::DrawingsSubscribed { id: Some(1) }),
            json!({"type": "drawings_subscribed", "id": 1})
        );
        assert_eq!(
            json(ServerMessage::DrawingsLagged { dropped: 3 }),
            json!({"type": "drawings_lagged", "dropped": 3})
        );
        let m = ServerMessage::ScriptsChanged {
            change: ScriptsChanged {
                id: "a1".into(),
                version: 2,
                deleted: false,
            },
        };
        assert_eq!(
            serde_json::to_value(&m).unwrap(),
            json!({"type": "scripts_changed", "id": "a1", "version": 2, "deleted": false})
        );
        assert_eq!(
            json(ServerMessage::WorkspaceChanged {
                change: WorkspaceChanged {
                    kind: Kind::Watchlist,
                    id: "default".into(),
                    version: 3,
                    deleted: false,
                }
            }),
            json!({"type": "workspace_changed", "kind": "watchlist", "id": "default", "version": 3, "deleted": false})
        );
        assert_eq!(
            json(ServerMessage::WorkspaceLagged { dropped: 2 }),
            json!({"type": "workspace_lagged", "dropped": 2})
        );
        let alert_id = Uuid::nil();
        assert_eq!(
            json(ServerMessage::AlertTriggered {
                alert_id,
                trigger: TriggerView {
                    id: 7,
                    alert_id,
                    fired_at: 2,
                    bar_time: 1,
                    price: 1.5,
                    message: "m".into(),
                    delivery: None,
                }
            }),
            json!({"type": "alert_triggered", "alert_id": alert_id, "trigger": {
                "id": 7, "alert_id": alert_id, "fired_at": 2, "bar_time": 1, "price": 1.5,
                "message": "m", "delivery": null}})
        );
        assert_eq!(
            json(ServerMessage::AlertDeleted { alert_id }),
            json!({"type": "alert_deleted", "alert_id": alert_id})
        );
        assert_eq!(
            json(ServerMessage::AlertsSubscribed { id: Some(2) }),
            json!({"type": "alerts_subscribed", "id": 2})
        );
        assert_eq!(
            json(ServerMessage::Quote {
                symbol: "ALPACA:AAPL".into(),
                quote: Quote {
                    time: 1,
                    bid: 1.0,
                    bid_size: 2.0,
                    ask: 1.1,
                    ask_size: 3.0
                }
            }),
            json!({"type": "quote", "symbol": "ALPACA:AAPL", "time": 1, "bid": 1.0, "bid_size": 2.0,
                   "ask": 1.1, "ask_size": 3.0})
        );
    }
}
