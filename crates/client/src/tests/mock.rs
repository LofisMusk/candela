//! The mock server. Tokens are `access-<n>` and `refresh-<n>`; `n` counts every
//! issued pair.

use std::collections::{BTreeMap, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::ws::{CloseFrame, Message, WebSocket};
use axum::extract::{ConnectInfo, FromRequestParts, Request, State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use serde_json::{Value, json};
use tokio::sync::{Mutex as AsyncMutex, mpsc};

use super::soon;
use crate::ServerUrl;

pub(super) const PASSWORD: &str = "correct horse";

/// One request as the server saw it.
#[derive(Debug, Clone)]
pub(super) struct Seen {
    pub(super) method: String,
    /// Path and query.
    pub(super) uri: String,
    pub(super) headers: HeaderMap,
    pub(super) body: Value,
    pub(super) raw: Vec<u8>,
    /// The client's end of the connection.
    pub(super) peer: SocketAddr,
}

impl Seen {
    pub(super) fn token(&self) -> Option<&str> {
        self.headers
            .get(header::AUTHORIZATION)?
            .to_str()
            .ok()?
            .strip_prefix("Bearer ")
    }
}

/// A versioned document; `None` is a deleted one.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Document {
    pub(super) version: i64,
    pub(super) content: Option<Value>,
}

/// How the answer to a refresh travels.
#[derive(Debug, Clone, Copy)]
pub(super) enum Travel {
    Takes(Duration),
    /// It never comes, and nothing says so.
    Lost,
    /// The connection breaks on the way.
    Breaks,
}

type Canned = (StatusCode, Vec<(&'static str, String)>, Vec<u8>);

pub(super) struct Inner {
    issued: u64,
    /// The one valid refresh token; `None` when the session is revoked.
    refresh: Option<String>,
    /// Refresh tokens that were used up: showing one again is theft.
    used: Vec<String>,
    pub(super) valid_access: Vec<String>,
    pub(super) expires_in: u64,
    /// How long the answer of `/refresh` travels.
    pub(super) refresh_delay: Duration,
    /// The same for the next answers, one by one.
    pub(super) refresh_travels: VecDeque<Travel>,
    /// The last refresh was less than 30 seconds ago: the token before gets the
    /// same new one again. Else that is a replay.
    pub(super) repeats: bool,
    /// How long answers travel that need an access token.
    pub(super) answer_delay: Duration,
    /// Answers `/refresh` with this instead.
    pub(super) refresh_answer: Option<Canned>,
    pub(super) replays: u32,
    pub(super) user_id: String,
    /// Answers for everything that is not auth, by path.
    canned: Vec<(String, Canned)>,
    pub(super) seen: Vec<Seen>,
    /// By path, e.g. `drawings/BINANCE:BTCUSDT`.
    pub(super) documents: BTreeMap<String, Document>,
    /// Answers every request about documents with this problem.
    pub(super) broken: Option<(u16, &'static str)>,
}

impl Inner {
    /// Another device writes a document.
    pub(super) fn write(&mut self, path: &str, content: Option<Value>) -> i64 {
        let version = self.documents.get(path).map_or(0, |d| d.version) + 1;
        let document = Document { version, content };
        self.documents.insert(path.to_owned(), document);
        version
    }

    fn issue(&mut self) -> Value {
        let refresh = format!("refresh-{}", self.issued + 1);
        self.used.extend(self.refresh.replace(refresh));
        self.valid_access.clear();
        self.issue_access()
    }

    /// A new access token with the refresh token of now.
    fn issue_access(&mut self) -> Value {
        self.issued += 1;
        let access = format!("access-{}", self.issued);
        self.valid_access.push(access.clone());
        json!({
            "access_token": access, "token_type": "Bearer", "expires_in": self.expires_in,
            "refresh_token": self.refresh, "refresh_expires_in": 2_592_000,
            "user": self.user(),
        })
    }

    fn user(&self) -> Value {
        json!({
            "id": self.user_id, "email": "ada@example.org", "username": "ada",
            "email_verified": true, "has_password": true, "created_at": 1_765_000_000_000_i64,
        })
    }
}

#[derive(Clone)]
struct Shared {
    inner: Arc<Mutex<Inner>>,
    sockets: mpsc::UnboundedSender<Peer>,
}

pub(super) struct Mock {
    url: ServerUrl,
    inner: Arc<Mutex<Inner>>,
    sockets: AsyncMutex<mpsc::UnboundedReceiver<Peer>>,
}

impl Mock {
    pub(super) async fn start() -> Self {
        let inner = Arc::new(Mutex::new(Inner {
            issued: 0,
            refresh: None,
            used: Vec::new(),
            valid_access: Vec::new(),
            expires_in: 900,
            refresh_delay: Duration::ZERO,
            refresh_travels: VecDeque::new(),
            repeats: false,
            answer_delay: Duration::ZERO,
            refresh_answer: None,
            replays: 0,
            user_id: "user-1".into(),
            canned: Vec::new(),
            seen: Vec::new(),
            documents: BTreeMap::new(),
            broken: None,
        }));
        let (tx, sockets) = mpsc::unbounded_channel();
        let app = Router::new().fallback(handle).with_state(Shared {
            inner: Arc::clone(&inner),
            sockets: tx,
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            {
                let app = app.into_make_service_with_connect_info::<SocketAddr>();
                axum::serve(listener, app).await
            }
        });
        Self {
            url: url.parse().unwrap(),
            inner,
            sockets: AsyncMutex::new(sockets),
        }
    }

    pub(super) fn url(&self) -> ServerUrl {
        self.url.clone()
    }

    pub(super) fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap()
    }

    /// Makes `token` the valid refresh token, as if from an earlier start.
    pub(super) fn accept_refresh(&self, token: &str) {
        self.inner().refresh = Some(token.into());
    }

    /// The access tokens stop working (e.g. the server restarted with new keys).
    pub(super) fn expire_access(&self) {
        self.inner().valid_access.clear();
    }

    /// Answers `path` (below `/api/v1`) with JSON.
    pub(super) fn answer(&self, path: &str, status: u16, body: &Value) {
        let headers = vec![("content-type", "application/json".to_owned())];
        self.answer_raw(path, status, headers, body.to_string().into_bytes());
    }

    pub(super) fn answer_raw(
        &self,
        path: &str,
        status: u16,
        headers: Vec<(&'static str, String)>,
        body: Vec<u8>,
    ) {
        let status = StatusCode::from_u16(status).unwrap();
        let mut inner = self.inner();
        inner.canned.retain(|(p, _)| p != path);
        inner
            .canned
            .push((path.to_owned(), (status, headers, body)));
    }

    /// The document as the server has it now.
    pub(super) fn document(&self, path: &str) -> Option<Document> {
        self.inner().documents.get(path).cloned()
    }

    /// Requests whose path ends with `path`.
    pub(super) fn seen(&self, path: &str) -> Vec<Seen> {
        self.inner()
            .seen
            .iter()
            .filter(|r| r.uri.split('?').next().unwrap().ends_with(path))
            .cloned()
            .collect()
    }

    /// The next WebSocket a client opens.
    pub(super) async fn socket(&self) -> Peer {
        soon("a socket", async {
            self.sockets.lock().await.recv().await.unwrap()
        })
        .await
    }

    /// The next WebSocket, signed in with a valid token.
    pub(super) async fn live_socket(&self) -> Peer {
        let mut peer = self.socket().await;
        let auth = peer.recv().await;
        assert_eq!(auth["op"], "auth");
        let token = auth["token"].as_str().unwrap().to_owned();
        assert!(self.inner().valid_access.contains(&token), "{token}");
        peer.ready();
        peer
    }

    /// Whether no socket is opened for a while.
    pub(super) async fn no_socket(&self) -> bool {
        let mut sockets = self.sockets.lock().await;
        tokio::time::timeout(Duration::from_millis(150), sockets.recv())
            .await
            .is_err()
    }
}

/// The server's end of a WebSocket; the test plays the server.
pub(super) struct Peer {
    received: mpsc::UnboundedReceiver<Value>,
    send: mpsc::UnboundedSender<Message>,
}

impl Peer {
    /// The client's next message.
    pub(super) async fn recv(&mut self) -> Value {
        soon("a message from the client", self.received.recv())
            .await
            .expect("the client closed the socket")
    }

    /// Whether the client says nothing for a while.
    pub(super) async fn is_quiet(&mut self) -> bool {
        tokio::time::timeout(Duration::from_millis(100), self.received.recv())
            .await
            .is_err()
    }

    /// Waits until the client closes the socket.
    pub(super) async fn closed(&mut self) {
        soon("the client's close", async {
            while self.received.recv().await.is_some() {}
        })
        .await;
    }

    pub(super) fn send(&self, message: Value) {
        self.send
            .send(Message::Text(message.to_string().into()))
            .unwrap();
    }

    pub(super) fn ready(&self) {
        // A time long gone, like that of a server with another clock.
        self.send(json!({"type": "ready", "user_id": "user-1", "expires_at": 1000}));
    }

    /// Closes like the server after a refused token.
    pub(super) fn refuse(&self) {
        self.send(json!({"type": "error", "code": "token_expired", "message": "expired"}));
        let frame = CloseFrame {
            code: 4401,
            reason: "token_expired".into(),
        };
        self.send.send(Message::Close(Some(frame))).unwrap();
    }
}

async fn play(mut socket: WebSocket, sockets: mpsc::UnboundedSender<Peer>) {
    let (received_tx, received) = mpsc::unbounded_channel();
    let (send, mut to_send) = mpsc::unbounded_channel();
    let _ = sockets.send(Peer { received, send });
    loop {
        tokio::select! {
            message = socket.recv() => match message {
                Some(Ok(Message::Text(text))) => {
                    let _ = received_tx.send(serde_json::from_str(&text).unwrap());
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(_)) => {}
            },
            message = to_send.recv() => match message {
                Some(message) => { let _ = socket.send(message).await; }
                // The test dropped its end: cut the connection without a word.
                None => return,
            },
        }
    }
}

fn problem(status: u16, code: &str) -> Response {
    (
        StatusCode::from_u16(status).unwrap(),
        [(header::CONTENT_TYPE, "application/problem+json")],
        json!({"type": "about:blank", "title": code, "status": status, "code": code}).to_string(),
    )
        .into_response()
}

fn canned((status, headers, body): Canned) -> Response {
    let mut res = (status, body).into_response();
    res.headers_mut().remove(header::CONTENT_TYPE);
    for (name, value) in headers {
        res.headers_mut().insert(name, value.parse().unwrap());
    }
    res
}

async fn handle(
    State(shared): State<Shared>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request,
) -> Response {
    let (mut parts, body) = req.into_parts();
    if parts.uri.path() == "/api/v1/ws" {
        let upgrade = WebSocketUpgrade::from_request_parts(&mut parts, &())
            .await
            .unwrap();
        return upgrade.on_upgrade(move |socket| play(socket, shared.sockets));
    }
    let body: Bytes = axum::body::to_bytes(body, usize::MAX).await.unwrap();
    let seen = Seen {
        method: parts.method.to_string(),
        uri: parts.uri.to_string(),
        headers: parts.headers.clone(),
        body: serde_json::from_slice(&body).unwrap_or(Value::Null),
        raw: body.to_vec(),
        peer,
    };
    let path = parts.uri.path().to_owned();
    let path = path.strip_prefix("/api/v1").unwrap_or(&path);
    let travel = {
        let mut inner = shared.inner.lock().unwrap();
        inner.seen.push(seen.clone());
        match path {
            "/auth/refresh" => {
                let delay = Travel::Takes(inner.refresh_delay);
                inner.refresh_travels.pop_front().unwrap_or(delay)
            }
            _ if path.starts_with("/auth/") && path != "/auth/me" => Travel::Takes(Duration::ZERO),
            _ => Travel::Takes(inner.answer_delay),
        }
    };
    let res = answer(&shared, path, &seen);
    // It is decided: the old refresh token is used up, the access token was
    // refused or not, while the answer travels.
    match travel {
        Travel::Takes(delay) if delay.is_zero() => res,
        Travel::Takes(delay) => {
            tokio::time::sleep(delay).await;
            res
        }
        Travel::Lost => std::future::pending().await,
        Travel::Breaks => {
            let broken = std::future::ready(Err::<Bytes, _>(std::io::Error::other("broken")));
            axum::body::Body::from_stream(futures_util::stream::once(broken)).into_response()
        }
    }
}

fn answer(shared: &Shared, path: &str, seen: &Seen) -> Response {
    let mut inner = shared.inner.lock().unwrap();
    match path {
        "/auth/login" if seen.body["password"] == PASSWORD => Json(inner.issue()).into_response(),
        "/auth/login" => problem(401, "invalid_credentials"),
        "/auth/refresh" => {
            if let Some(answer) = inner.refresh_answer.clone() {
                return canned(answer);
            }
            let token = seen.body["refresh_token"].as_str().unwrap().to_owned();
            if inner.refresh.as_ref() == Some(&token) {
                return Json(inner.issue()).into_response();
            }
            if inner.repeats && inner.used.last() == Some(&token) && inner.refresh.is_some() {
                return Json(inner.issue_access()).into_response();
            }
            if inner.used.contains(&token) {
                inner.replays += 1;
                inner.refresh = None;
            }
            problem(401, "invalid_token")
        }
        "/auth/logout" => {
            if inner.refresh.as_deref() == seen.body["refresh_token"].as_str() {
                inner.refresh = None;
            }
            StatusCode::NO_CONTENT.into_response()
        }
        "/healthz" | "/auth/native/token" | "/auth/passkeys/login/options" | "/auth/register" => {
            match inner.canned.iter().find(|(p, _)| p == path) {
                Some((_, answer)) => canned(answer.clone()),
                None => StatusCode::NOT_FOUND.into_response(),
            }
        }
        _ => {
            let valid = seen
                .token()
                .is_some_and(|t| inner.valid_access.iter().any(|v| v == t));
            if !valid {
                return problem(401, "unauthorized");
            }
            if path == "/auth/me" {
                return Json(inner.user()).into_response();
            }
            if let Some((_, answer)) = inner.canned.iter().find(|(p, _)| p == path) {
                return canned(answer.clone());
            }
            documents(&mut inner, &path.replace("%3A", ":"), seen)
        }
    }
}

/// Drawings, scripts, watchlists and layouts, with the rules for versions that all documents share.
fn documents(inner: &mut Inner, path: &str, seen: &Seen) -> Response {
    let path = path.trim_start_matches('/');
    let (folder, id) = path.split_once('/').unwrap_or((path, ""));
    if !matches!(folder, "drawings" | "scripts" | "watchlists" | "layouts") || id.contains('/') {
        return problem(404, "not_found");
    }
    if let Some((status, code)) = inner.broken {
        return problem(status, code);
    }
    if id.is_empty() {
        let list: Vec<_> = inner
            .documents
            .iter()
            .filter_map(|(path, d)| Some((path.strip_prefix(folder)?.strip_prefix('/')?, d)))
            .map(|(id, d)| {
                json!({"id": id, "symbol": id, "version": d.version, "deleted": d.content.is_none()})
            })
            .collect();
        let name = if folder == "drawings" {
            "symbols"
        } else {
            folder
        };
        return Json(json!({ name: list })).into_response();
    }
    let current = inner.documents.get(path).cloned();
    let version = current.as_ref().map_or(0, |d| d.version);
    let tag = |name: &str| {
        let value = seen.headers.get(name)?.to_str().unwrap();
        Some(value.trim_matches('"').parse::<i64>().unwrap())
    };
    let written = match seen.method.as_str() {
        "GET" if tag("if-none-match") == Some(version) => {
            return StatusCode::NOT_MODIFIED.into_response();
        }
        "GET" => None,
        "PUT" | "DELETE" if tag("if-match") != Some(version) => {
            return problem(412, "version_conflict");
        }
        "PUT" if folder == "drawings" => Some(Some(seen.body["drawings"].clone())),
        "PUT" if folder == "watchlists" => Some(Some(seen.body["items"].clone())),
        "PUT" if folder == "layouts" => Some(Some(seen.body["layout"].clone())),
        "PUT" => Some(Some(seen.body.clone())),
        "DELETE" => Some(None),
        other => panic!("{other} {path}"),
    };
    if let Some(content) = written {
        inner.write(path, content);
    }
    let document = match inner.documents.get(path).cloned() {
        Some(document) => document,
        None if folder == "drawings" => Document {
            version: 0,
            content: None,
        },
        None => return problem(404, "not_found"),
    };
    let mut body = json!({"version": document.version, "deleted": document.content.is_none()});
    let content = document.content.unwrap_or(Value::Null);
    if folder == "drawings" {
        body["symbol"] = id.into();
        body["drawings"] = if content.is_null() {
            json!([])
        } else {
            content
        };
    } else if folder == "watchlists" {
        body["items"] = content;
    } else if folder == "layouts" {
        body["layout"] = content;
    } else {
        body["id"] = id.into();
        body["kind"] = "indicator".into();
        body["name"] = content.get("name").cloned().unwrap_or("".into());
        body["source"] = content.get("source").cloned().unwrap_or("".into());
        body["created_at"] = 1.into();
        body["updated_at"] = 2.into();
    }
    Json(body).into_response()
}

/// Makes the mock issue the pair that `sign_in` would get, as a JSON body.
pub(super) fn issue(mock: &Mock) -> Value {
    mock.inner().issue()
}
