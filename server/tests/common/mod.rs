//! Harness shared by the paper and journal integration tests: a real
//! PostgreSQL (`DATABASE_URL`, one database per test via `sqlx::test`) and
//! mock market-data providers whose streams the tests drive.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

pub mod authenticator;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use candela_market::{
    Capabilities, EventStream, HistoryLimit, HistoryRequest, Provider, Realtime, StreamEvent,
    StreamRequest,
};
use candela_model::{Bar, Instrument, InstrumentKind, Session, Symbol, Tick, Timeframe, Timezone};
use candela_server::{
    AppState,
    auth::tokens::JwtKeys,
    config::Config,
    email::Mailer,
    market::{
        hub::HubConfig,
        providers::{Credentials, KeyEnvironment, ProviderFactory},
    },
    rate_limit::AuthQuotas,
    router,
};
use futures_util::StreamExt;
use http_body_util::BodyExt;
use serde_json::Value;
use sqlx::PgPool;
use tokio::sync::{Semaphore, mpsc};
use tower::ServiceExt;
use uuid::Uuid;

pub const JWT_SECRET: &str = "integration-test-secret-0123456789";

type Sender = mpsc::UnboundedSender<candela_market::Result<StreamEvent>>;

/// Requests to a [`MockProvider`] that tests can hold up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Call {
    Instrument,
    History,
}

/// Every ticker, for [`MockProvider::hold`].
pub const ANY: &str = "*";

/// Counts a held request until it goes on or is given up.
struct Waiting<'a> {
    provider: &'a MockProvider,
    call: Call,
}

impl<'a> Waiting<'a> {
    fn new(provider: &'a MockProvider, call: Call) -> Self {
        *provider.waiting.lock().unwrap().entry(call).or_default() += 1;
        Self { provider, call }
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        if let Some(n) = self.provider.waiting.lock().unwrap().get_mut(&self.call) {
            *n -= 1;
        }
    }
}

pub struct MockProvider {
    id: &'static str,
    streams: Mutex<Vec<(StreamRequest, Sender)>>,
    /// History per ticker (any timeframe); empty by default.
    history: Mutex<HashMap<String, Vec<Bar>>>,
    /// Declared history depth (`Capabilities::history_limits`).
    limits: Mutex<Vec<HistoryLimit>>,
    /// What `search` returns, whatever the query.
    hits: Mutex<Vec<Instrument>>,
    /// Requests that do not get an answer for now.
    held: Mutex<HashMap<(Call, String), Arc<Semaphore>>>,
    waiting: Mutex<HashMap<Call, usize>>,
    /// Tickers whose metadata the provider refuses (a bad key).
    refused: Mutex<HashSet<String>>,
    /// How long `search` takes; `None` fails at once.
    search_takes: Mutex<Option<Duration>>,
    /// What `search` was asked for.
    searched: Mutex<Vec<String>>,
    /// `history` fails instead of answering.
    history_fails: AtomicBool,
}

impl MockProvider {
    pub fn new(id: &'static str) -> Arc<Self> {
        Arc::new(Self {
            id,
            streams: Mutex::default(),
            history: Mutex::default(),
            limits: Mutex::default(),
            hits: Mutex::default(),
            held: Mutex::default(),
            waiting: Mutex::default(),
            refused: Mutex::default(),
            search_takes: Mutex::new(Some(Duration::ZERO)),
            searched: Mutex::default(),
            history_fails: AtomicBool::new(false),
        })
    }

    /// From now on `call` for `ticker` (or [`ANY`]) hangs until
    /// [`Self::release`].
    pub fn hold(&self, call: Call, ticker: &str) {
        self.held
            .lock()
            .unwrap()
            .insert((call, ticker.to_owned()), Arc::new(Semaphore::new(0)));
    }

    /// Answers the held requests, and later ones at once.
    pub fn release(&self, call: Call, ticker: &str) {
        let gate = self.held.lock().unwrap().remove(&(call, ticker.to_owned()));
        gate.expect("not held").close();
    }

    /// Requests that hang at the moment.
    pub fn waiting(&self, call: Call) -> usize {
        self.waiting
            .lock()
            .unwrap()
            .get(&call)
            .copied()
            .unwrap_or(0)
    }

    /// Answers metadata requests for `ticker` with "unauthorized".
    pub fn refuse(&self, ticker: &str) {
        self.refused.lock().unwrap().insert(ticker.to_owned());
    }

    async fn pass(&self, call: Call, ticker: &str) {
        let gate = {
            let held = self.held.lock().unwrap();
            held.get(&(call, ticker.to_owned()))
                .or_else(|| held.get(&(call, ANY.to_owned())))
                .cloned()
        };
        if let Some(gate) = gate {
            let _waiting = Waiting::new(self, call);
            // Fails when the gate is closed, which opens it.
            let _ = gate.acquire().await;
        }
    }

    /// Whether an upstream stream for `ticker` is open.
    pub fn streams(&self, ticker: &str) -> bool {
        self.streams
            .lock()
            .unwrap()
            .iter()
            .any(|(req, tx)| !tx.is_closed() && req.tickers.iter().any(|t| t == ticker))
    }

    /// History served for `ticker` (oldest first), whatever the timeframe.
    pub fn set_history(&self, ticker: &str, bars: Vec<Bar>) {
        self.history.lock().unwrap().insert(ticker.to_owned(), bars);
    }

    /// Declares a history depth limit, as Yahoo does for intraday bars.
    pub fn set_history_limits(&self, limits: Vec<HistoryLimit>) {
        *self.limits.lock().unwrap() = limits;
    }

    /// Search results returned for every query.
    pub fn set_search(&self, hits: Vec<Instrument>) {
        *self.hits.lock().unwrap() = hits;
    }

    /// How long the next searches take; `None`: they fail at once.
    pub fn set_search_takes(&self, time: Option<Duration>) {
        *self.search_takes.lock().unwrap() = time;
    }

    /// The queries `search` was called with.
    pub fn searched(&self) -> Vec<String> {
        self.searched.lock().unwrap().clone()
    }

    /// Whether `history` fails with a transport error.
    pub fn set_history_fails(&self, fails: bool) {
        self.history_fails.store(fails, Ordering::SeqCst);
    }

    /// Sends a 1-minute bar (forming until a newer minute arrives) on every
    /// open stream that carries `ticker`.
    pub fn minute(&self, ticker: &str, bar: Bar) {
        let symbol = Symbol::new(self.id, ticker).unwrap();
        for (req, tx) in self.streams.lock().unwrap().iter() {
            if req.tickers.iter().any(|t| t == ticker) {
                let _ = tx.send(Ok(StreamEvent::Bar {
                    symbol: symbol.clone(),
                    timeframe: Timeframe::Minutes(1),
                    bar,
                    closed: false,
                }));
            }
        }
    }

    /// Sends a trade on every open stream that carries `ticker`.
    pub fn trade(&self, ticker: &str, price: f64) {
        let symbol = Symbol::new(self.id, ticker).unwrap();
        let tick = Tick {
            time: now_ms(),
            price,
            size: 1.0,
        };
        for (req, tx) in self.streams.lock().unwrap().iter() {
            if req.tickers.iter().any(|t| t == ticker) {
                let _ = tx.send(Ok(StreamEvent::Trade {
                    symbol: symbol.clone(),
                    tick,
                }));
            }
        }
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

#[async_trait]
impl Provider for MockProvider {
    fn id(&self) -> &'static str {
        self.id
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            native_timeframes: vec![Timeframe::Minutes(1)],
            needs_key: false,
            realtime: Realtime::Live,
            quotes: false,
            history_limits: self.limits.lock().unwrap().clone(),
        }
    }

    async fn search(&self, query: &str) -> candela_market::Result<Vec<Instrument>> {
        self.searched.lock().unwrap().push(query.to_owned());
        let takes = *self.search_takes.lock().unwrap();
        match takes {
            Some(time) => tokio::time::sleep(time).await,
            None => return Err(candela_market::Error::Transport("down".into())),
        }
        Ok(self.hits.lock().unwrap().clone())
    }

    async fn instrument(&self, ticker: &str) -> candela_market::Result<Instrument> {
        self.pass(Call::Instrument, ticker).await;
        assert_ne!(ticker, "PANIC", "a bug in the provider");
        if self.refused.lock().unwrap().contains(ticker) {
            return Err(candela_market::Error::Unauthorized);
        }
        if ticker == "MISSING" {
            return Err(candela_market::Error::NotFound(ticker.into()));
        }
        Ok(Instrument {
            symbol: Symbol::new(self.id, ticker).unwrap(),
            name: format!("{ticker} test instrument"),
            kind: InstrumentKind::Crypto,
            exchange: self.id.into(),
            currency: "USD".into(),
            base_currency: None,
            tick_size: 0.01,
            timezone: Timezone::UTC,
            session: Session::always(),
        })
    }

    async fn history(&self, req: HistoryRequest) -> candela_market::Result<Vec<Bar>> {
        self.pass(Call::History, &req.ticker).await;
        if self.history_fails.load(Ordering::SeqCst) {
            return Err(candela_market::Error::Transport("timed out".into()));
        }
        Ok(self
            .history
            .lock()
            .unwrap()
            .get(&req.ticker)
            .map(|bars| {
                bars.iter()
                    .filter(|b| b.time >= req.from && b.time < req.to)
                    .copied()
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn subscribe(&self, req: StreamRequest) -> candela_market::Result<EventStream> {
        let (tx, rx) = mpsc::unbounded_channel();
        self.streams.lock().unwrap().push((req, tx));
        Ok(futures_util::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|item| (item, rx))
        })
        .boxed())
    }
}

pub struct MockFactory {
    pub binance: Arc<MockProvider>,
    pub yahoo: Arc<MockProvider>,
    /// Instances for users with keys, by key id.
    pub alpaca: Mutex<HashMap<String, Arc<MockProvider>>>,
}

impl MockFactory {
    /// Makes Alpaca keys with this id work; the instance they get.
    pub fn accept_alpaca_key(&self, key_id: &str) -> Arc<MockProvider> {
        let provider = MockProvider::new("ALPACA");
        self.alpaca
            .lock()
            .unwrap()
            .insert(key_id.to_owned(), provider.clone());
        provider
    }
}

impl ProviderFactory for MockFactory {
    fn shared(&self, id: &str) -> Option<Arc<dyn Provider>> {
        match id {
            "BINANCE" => Some(self.binance.clone()),
            "YAHOO" => Some(self.yahoo.clone()),
            _ => None,
        }
    }

    fn keyed(
        &self,
        id: &str,
        credentials: &Credentials,
        _environment: KeyEnvironment,
    ) -> Option<Arc<dyn Provider>> {
        if id != "ALPACA" {
            return None;
        }
        let known = self.alpaca.lock().unwrap();
        Some(known.get(&credentials.key_id)?.clone())
    }
}

pub struct TestApp {
    pub router: Router,
    pub pool: PgPool,
    pub mocks: Arc<MockFactory>,
    pub state: AppState,
    pub data_dir: Arc<DataDir>,
}

/// A fresh `CANDELA_DATA_DIR` for one test, removed on drop.
pub struct DataDir(pub PathBuf);

impl DataDir {
    pub fn new() -> Arc<Self> {
        Arc::new(Self(
            std::env::temp_dir().join(format!("candela-test-{}", Uuid::new_v4())),
        ))
    }

    /// Directory holding the stored attachment files.
    pub fn attachments(&self) -> PathBuf {
        self.0.join("attachments")
    }
}

impl Drop for DataDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn config(data_dir: &DataDir, extra: &[(&str, &str)]) -> Config {
    let data_dir = data_dir.0.to_string_lossy().into_owned();
    let vars = [
        ("CANDELA_PUBLIC_URL", "https://candela.test"),
        ("DATABASE_URL", "postgres://unused"),
        ("CANDELA_JWT_SECRET", JWT_SECRET),
        (
            "CANDELA_SECRET_KEY",
            "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=",
        ),
    ];
    Config::from_lookup(|key| {
        if key == "CANDELA_DATA_DIR" {
            return Some(data_dir.clone());
        }
        extra
            .iter()
            .chain(vars.iter())
            .find(|(k, _)| *k == key)
            .map(|(_, v)| (*v).to_owned())
    })
    .unwrap()
}

impl TestApp {
    /// A server on `pool`. A second `TestApp` on the same pool behaves like
    /// the same server after a restart.
    pub fn new(pool: PgPool) -> Self {
        Self::with_env(pool, &[])
    }

    /// A server with extra environment variables (e.g. attachment limits).
    pub fn with_env(pool: PgPool, env: &[(&str, &str)]) -> Self {
        Self::with_config(pool, env, |_| {})
    }

    /// Like [`Self::with_env`], for settings no variable changes.
    pub fn with_config(
        pool: PgPool,
        env: &[(&str, &str)],
        adjust: impl FnOnce(&mut Config),
    ) -> Self {
        let data_dir = DataDir::new();
        let mut config = config(&data_dir, env);
        // No test may reach the internet: nothing listens on the discard port.
        if let Some(logos) = &mut config.logos {
            for url in [
                &mut logos.web3icons_url,
                &mut logos.logo_dev_url,
                &mut logos.logo_dev_images_url,
            ] {
                *url = "http://127.0.0.1:9/".parse().unwrap();
            }
        }
        for url in [
            &mut config.calendar.fed_url,
            &mut config.calendar.bea_url,
            &mut config.calendar.eurostat_url,
            &mut config.calendar.finnhub_url,
        ] {
            *url = "http://127.0.0.1:9/".parse().unwrap();
        }
        adjust(&mut config);
        let mocks = Arc::new(MockFactory {
            binance: MockProvider::new("BINANCE"),
            yahoo: MockProvider::new("YAHOO"),
            alpaca: Mutex::default(),
        });
        let hub = HubConfig {
            channel_capacity: 64,
            resubscribe_delay: Duration::from_millis(10),
            backoff_min: Duration::from_millis(20),
            backoff_max: Duration::from_millis(100),
        };
        let state = AppState::with_providers(
            config,
            pool.clone(),
            Mailer::Capture(Arc::default()),
            AuthQuotas::unlimited(),
            mocks.clone(),
            hub,
        )
        .unwrap();
        Self {
            router: router(state.clone()),
            pool,
            mocks,
            state,
            data_dir,
        }
    }

    /// A verified user and an access token for them.
    pub async fn user(&self, name: &str) -> (Uuid, String) {
        let id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO users (email, username, password_hash, email_verified_at)
             VALUES ($1, $2, 'x', now()) RETURNING id",
        )
        .bind(format!("{name}@example.com"))
        .bind(name)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        (id, token_for(id))
    }

    pub async fn call(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(path);
        if let Some(t) = token {
            req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
        }
        let req = match body {
            Some(b) => req
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(b.to_string())),
            None => req.body(Body::empty()),
        }
        .unwrap();
        let res = self.router.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, body)
    }

    /// Sends `req` and returns the raw response parts.
    pub async fn send(
        &self,
        req: Request<Body>,
    ) -> (StatusCode, axum::http::HeaderMap, axum::body::Bytes) {
        let res = self.router.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, headers, bytes)
    }

    /// Posts `parts` as `multipart/form-data`: `(name, file name, content type, bytes)`.
    pub async fn multipart(
        &self,
        path: &str,
        token: &str,
        parts: &[(&str, Option<&str>, &str, &[u8])],
    ) -> (StatusCode, Value) {
        const BOUNDARY: &str = "candela-test-boundary-7d1f";
        let mut body = Vec::new();
        for (name, file_name, content_type, bytes) in parts {
            body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
            let disposition = match file_name {
                Some(f) => format!("form-data; name=\"{name}\"; filename=\"{f}\""),
                None => format!("form-data; name=\"{name}\""),
            };
            body.extend_from_slice(
                format!(
                    "Content-Disposition: {disposition}\r\nContent-Type: {content_type}\r\n\r\n"
                )
                .as_bytes(),
            );
            body.extend_from_slice(bytes);
            body.extend_from_slice(b"\r\n");
        }
        body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
        let req = Request::builder()
            .method("POST")
            .uri(path)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={BOUNDARY}"),
            )
            .body(Body::from(body))
            .unwrap();
        let (status, _, bytes) = self.send(req).await;
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, body)
    }

    /// Uploads one file as the `file` part.
    pub async fn upload(
        &self,
        path: &str,
        token: &str,
        file_name: &str,
        content_type: &str,
        bytes: &[u8],
    ) -> (StatusCode, Value) {
        self.multipart(
            path,
            token,
            &[("file", Some(file_name), content_type, bytes)],
        )
        .await
    }

    pub async fn get(&self, path: &str, token: &str) -> (StatusCode, Value) {
        self.call("GET", path, Some(token), None).await
    }

    pub async fn post(&self, path: &str, token: &str, body: Value) -> (StatusCode, Value) {
        self.call("POST", path, Some(token), Some(body)).await
    }

    /// Serves the router on a local port; returns the WebSocket URL.
    pub async fn serve(&self) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let router = router(self.state.clone());
        tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        format!("ws://{addr}/api/v1/ws")
    }
}

pub fn token_for(user: Uuid) -> String {
    JwtKeys::new(JWT_SECRET.as_bytes())
        .unwrap()
        .issue(user, Uuid::new_v4(), time::OffsetDateTime::now_utc())
        .unwrap()
}

/// Polls `check` until it returns `Some`, for up to 5 seconds.
pub async fn eventually<T, F, Fut>(what: &str, mut check: F) -> T
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Option<T>>,
{
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(v) = check().await {
            return v;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
