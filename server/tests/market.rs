//! Market gateway integration tests against a real PostgreSQL (`DATABASE_URL`)
//! with mock providers: no network.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use candela_market::{
    Capabilities, EventStream, HistoryRequest, Provider, Realtime, StreamEvent, StreamRequest,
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
use futures_util::{SinkExt, StreamExt};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tower::ServiceExt;
use uuid::Uuid;

const JWT_SECRET: &str = "integration-test-secret-0123456789";
const MIN: i64 = 60_000;
/// 2024-01-01T00:00:00Z: old enough that every bar is closed.
const T0: i64 = 1_704_067_200_000;

// ---- Mock provider ----

type Sender = mpsc::UnboundedSender<candela_market::Result<StreamEvent>>;

#[derive(Default)]
struct Calls {
    history: Vec<HistoryRequest>,
    subscribe: Vec<StreamRequest>,
    streams: Vec<Sender>,
}

struct MockProvider {
    id: &'static str,
    needs_key: bool,
    calls: Mutex<Calls>,
}

impl MockProvider {
    fn new(id: &'static str, needs_key: bool) -> Arc<Self> {
        Arc::new(Self {
            id,
            needs_key,
            calls: Mutex::default(),
        })
    }

    fn history_calls(&self) -> Vec<HistoryRequest> {
        self.calls.lock().unwrap().history.clone()
    }

    fn subscribe_calls(&self) -> usize {
        self.calls.lock().unwrap().subscribe.len()
    }

    fn stream(&self) -> Sender {
        self.calls
            .lock()
            .unwrap()
            .streams
            .last()
            .cloned()
            .expect("no stream")
    }

    fn instrument_of(&self, ticker: &str) -> Instrument {
        Instrument {
            symbol: Symbol::new(self.id, ticker).unwrap(),
            name: format!("{ticker} test instrument"),
            kind: InstrumentKind::Crypto,
            exchange: self.id.into(),
            currency: "USD".into(),
            base_currency: None,
            tick_size: 0.01,
            timezone: Timezone::UTC,
            session: Session::always(),
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

/// Deterministic bar for an open time.
fn bar_at(time: i64) -> Bar {
    let p = 100.0 + ((time / MIN) % 1000) as f64;
    Bar {
        time,
        open: p,
        high: p + 1.0,
        low: p - 1.0,
        close: p + 0.5,
        volume: 10.0,
    }
}

#[async_trait]
impl Provider for MockProvider {
    fn id(&self) -> &'static str {
        self.id
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            native_timeframes: vec![Timeframe::Minutes(1)],
            needs_key: self.needs_key,
            realtime: Realtime::Live,
            quotes: false,
            history_limits: Vec::new(),
        }
    }

    async fn search(&self, query: &str) -> candela_market::Result<Vec<Instrument>> {
        let q = query.to_ascii_uppercase();
        Ok(["BTCUSDT", "BTC", "XBTC"]
            .iter()
            .filter(|t| t.contains(&q))
            .map(|t| self.instrument_of(t))
            .collect())
    }

    async fn instrument(&self, ticker: &str) -> candela_market::Result<Instrument> {
        if ticker == "MISSING" {
            return Err(candela_market::Error::NotFound(ticker.into()));
        }
        Ok(self.instrument_of(ticker))
    }

    async fn history(&self, req: HistoryRequest) -> candela_market::Result<Vec<Bar>> {
        self.calls.lock().unwrap().history.push(req.clone());
        if req.ticker == "MISSING" {
            return Err(candela_market::Error::NotFound(req.ticker));
        }
        let step = req.timeframe.nominal_ms();
        let now = now_ms();
        let mut t = req.from.div_euclid(step) * step;
        let mut out = Vec::new();
        while t < req.to && t <= now {
            out.push(bar_at(t));
            t += step;
        }
        Ok(out)
    }

    async fn subscribe(&self, req: StreamRequest) -> candela_market::Result<EventStream> {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut calls = self.calls.lock().unwrap();
        calls.subscribe.push(req);
        calls.streams.push(tx);
        Ok(futures_util::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|item| (item, rx))
        })
        .boxed())
    }
}

struct MockFactory {
    binance: Arc<MockProvider>,
    yahoo: Arc<MockProvider>,
    alpaca: Arc<MockProvider>,
    keyed_with: Mutex<Vec<(String, String, KeyEnvironment)>>,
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
        environment: KeyEnvironment,
    ) -> Option<Arc<dyn Provider>> {
        (id == "ALPACA").then(|| {
            self.keyed_with.lock().unwrap().push((
                credentials.key_id.clone(),
                credentials.secret.clone(),
                environment,
            ));
            self.alpaca.clone() as Arc<dyn Provider>
        })
    }
}

// ---- Harness ----

struct TestApp {
    router: Router,
    pool: PgPool,
    mocks: Arc<MockFactory>,
    state: AppState,
}

fn config() -> Config {
    let vars = [
        ("CANDELA_PUBLIC_URL", "https://candela.test"),
        ("DATABASE_URL", "postgres://unused"),
        ("CANDELA_JWT_SECRET", JWT_SECRET),
        (
            "CANDELA_SECRET_KEY",
            "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=",
        ),
    ];
    // No uploads here; one shared directory keeps `./data` out of the source tree.
    let data_dir = std::env::temp_dir().join("candela-server-tests");
    Config::from_lookup(|key| {
        if key == "CANDELA_DATA_DIR" {
            return Some(data_dir.to_string_lossy().into_owned());
        }
        vars.iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| (*v).to_owned())
    })
    .unwrap()
}

impl TestApp {
    fn new(pool: PgPool) -> Self {
        let mocks = Arc::new(MockFactory {
            binance: MockProvider::new("BINANCE", false),
            yahoo: MockProvider::new("YAHOO", false),
            alpaca: MockProvider::new("ALPACA", true),
            keyed_with: Mutex::default(),
        });
        let hub = HubConfig {
            channel_capacity: 64,
            resubscribe_delay: Duration::from_millis(10),
            backoff_min: Duration::from_millis(20),
            backoff_max: Duration::from_millis(100),
        };
        let state = AppState::with_providers(
            config(),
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
        }
    }

    /// A verified user and an access token for them.
    async fn user(&self, name: &str) -> (Uuid, String) {
        let id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO users (email, username, password_hash, email_verified_at)
             VALUES ($1, $2, 'x', now()) RETURNING id",
        )
        .bind(format!("{name}@example.com"))
        .bind(name)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        let token = JwtKeys::new(JWT_SECRET.as_bytes())
            .unwrap()
            .issue(id, Uuid::new_v4(), time::OffsetDateTime::now_utc())
            .unwrap();
        (id, token)
    }

    async fn call(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value, axum::http::HeaderMap) {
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
        let headers = res.headers().clone();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, body, headers)
    }

    async fn get(&self, path: &str, token: &str) -> (StatusCode, Value) {
        let (s, b, _) = self.call("GET", path, Some(token), None).await;
        (s, b)
    }
}

fn bar_times(body: &Value) -> Vec<i64> {
    body["bars"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["time"].as_i64().unwrap())
        .collect()
}

// ---- Provider credentials ----

#[sqlx::test]
async fn credentials_crud_masks_and_encrypts(pool: PgPool) {
    let app = TestApp::new(pool);
    let (alice, token) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;

    let (status, _, _) = app.call("GET", "/api/v1/providers", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, list) = app.get("/api/v1/providers", &token).await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "BINANCE",
            "ALPACA",
            "YAHOO",
            "DATABENTO",
            "COINBASE",
            "FINNHUB"
        ]
    );
    assert_eq!(list[1]["key_kind"], "pair");
    assert_eq!(list[1]["purpose"], "market_data");
    assert!(
        list.as_array()
            .unwrap()
            .iter()
            .all(|p| p["credentials"].is_null())
    );

    let secret = "s3cr3t-VALUE-never-returned";
    let (status, saved, _) = app
        .call(
            "PUT",
            "/api/v1/providers/alpaca/credentials",
            Some(&token),
            Some(json!({ "key_id": "PKTESTKEY123456", "secret": secret, "environment": "paper" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["provider"], "ALPACA");
    assert_eq!(saved["key_hint"], "PKTE…3456");
    assert_eq!(saved["environment"], "paper");
    assert!(!saved.to_string().contains(secret));

    let (status, got) = app
        .get("/api/v1/providers/ALPACA/credentials", &token)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(got["key_hint"], "PKTE…3456");
    assert!(!got.to_string().contains(secret));
    let (_, list) = app.get("/api/v1/providers", &token).await;
    assert_eq!(list[1]["credentials"]["key_hint"], "PKTE…3456");
    assert!(!list.to_string().contains(secret));

    // Encrypted at rest.
    let (ciphertext, nonce): (Vec<u8>, Vec<u8>) =
        sqlx::query_as("SELECT ciphertext, nonce FROM provider_credentials WHERE user_id = $1")
            .bind(alice)
            .fetch_one(&app.pool)
            .await
            .unwrap();
    assert_eq!(nonce.len(), 24);
    assert!(
        !ciphertext
            .windows(secret.len())
            .any(|w| w == secret.as_bytes())
    );
    assert!(!ciphertext.windows(15).any(|w| w == b"PKTESTKEY123456"));

    // Other users see nothing.
    let (status, _) = app.get("/api/v1/providers/ALPACA/credentials", &bob).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Validation.
    let (status, body, headers) = app
        .call(
            "PUT",
            "/api/v1/providers/ALPACA/credentials",
            Some(&token),
            Some(json!({ "key_id": "  ", "secret": "has space" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(headers[header::CONTENT_TYPE], "application/problem+json");
    assert_eq!(body["errors"].as_array().unwrap().len(), 2);
    let (status, body, _) = app
        .call(
            "PUT",
            "/api/v1/providers/YAHOO/credentials",
            Some(&token),
            Some(json!({ "key_id": "a", "secret": "b" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let (status, body, _) = app
        .call(
            "PUT",
            "/api/v1/providers/NOPE/credentials",
            Some(&token),
            Some(json!({ "key_id": "a", "secret": "b" })),
        )
        .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::NOT_FOUND, Some("not_found"))
    );

    // Delete is idempotent.
    for _ in 0..2 {
        let (status, _, _) = app
            .call(
                "DELETE",
                "/api/v1/providers/ALPACA/credentials",
                Some(&token),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    let (status, _) = app
        .get("/api/v1/providers/ALPACA/credentials", &token)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// ---- History and cache ----

#[sqlx::test]
async fn history_is_cached_and_shared(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;
    let binance = app.mocks.binance.clone();

    let from = T0;
    let to = T0 + 100 * MIN;
    let path = format!("/api/v1/bars?symbol=BINANCE:BTCUSDT&timeframe=1&from={from}&to={to}");
    let (status, body) = app.get(&path, &alice).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["symbol"], "BINANCE:BTCUSDT");
    assert_eq!(body["source"], "BINANCE:BTCUSDT");
    assert_eq!(body["timeframe"], "1");
    let times = bar_times(&body);
    assert_eq!(times.len(), 100);
    assert_eq!((times[0], times[99]), (from, to - MIN));
    assert_eq!(body["bars"][0], serde_json::to_value(bar_at(from)).unwrap());
    assert_eq!(binance.history_calls().len(), 1);

    // Same request, and another user: served from the cache.
    let (_, again) = app.get(&path, &alice).await;
    assert_eq!(again, body);
    let (_, other) = app.get(&path, &bob).await;
    assert_eq!(other["bars"], body["bars"]);
    assert_eq!(binance.history_calls().len(), 1);

    // A wider range fetches only the missing parts.
    let wider = format!(
        "/api/v1/bars?symbol=BINANCE:BTCUSDT&timeframe=1&from={}&to={}",
        from - 10 * MIN,
        to + 10 * MIN
    );
    let (_, body) = app.get(&wider, &alice).await;
    assert_eq!(bar_times(&body).len(), 120);
    let calls = binance.history_calls();
    assert_eq!(calls.len(), 3);
    assert_eq!((calls[1].from, calls[1].to), (from - 10 * MIN, from));
    assert_eq!((calls[2].from, calls[2].to), (to, to + 10 * MIN));

    // Ranges were merged into one.
    let ranges: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT from_ms, to_ms FROM bars_cache_ranges WHERE symbol = 'BINANCE:BTCUSDT'",
    )
    .fetch_all(&app.pool)
    .await
    .unwrap();
    assert_eq!(ranges, [(from - 10 * MIN, to + 10 * MIN)]);

    // Other timeframes have their own cache.
    let (_, h) = app
        .get(
            &format!("/api/v1/bars?symbol=BINANCE:BTCUSDT&timeframe=60&from={from}&to={to}"),
            &alice,
        )
        .await;
    assert_eq!(bar_times(&h), [T0, T0 + 60 * MIN]);
    assert_eq!(binance.history_calls().len(), 4);
}

#[sqlx::test]
async fn limit_pages_backwards(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let to = T0 + 1000 * MIN;
    let (status, body) = app
        .get(
            &format!("/api/v1/bars?symbol=BINANCE:ETHUSDT&timeframe=1&to={to}&limit=50"),
            &token,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let times = bar_times(&body);
    assert_eq!(times.len(), 50);
    assert_eq!((times[0], times[49]), (to - 50 * MIN, to - MIN));

    // The next page ends where this one started; a span inside it is cached.
    let next = times[0];
    let (_, page) = app
        .get(
            &format!("/api/v1/bars?symbol=BINANCE:ETHUSDT&timeframe=1&to={next}&limit=50"),
            &token,
        )
        .await;
    assert_eq!(bar_times(&page).last(), Some(&(next - MIN)));
    let calls = app.mocks.binance.history_calls().len();
    app.get(
        &format!("/api/v1/bars?symbol=BINANCE:ETHUSDT&timeframe=1&to={to}&limit=100"),
        &token,
    )
    .await;
    assert_eq!(app.mocks.binance.history_calls().len(), calls);
}

#[sqlx::test]
async fn forming_bars_are_not_cached(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let now = now_ms();
    let from = (now - 30 * MIN).div_euclid(MIN) * MIN;
    let path = format!("/api/v1/bars?symbol=BINANCE:BTCUSDT&timeframe=1&from={from}");
    let (status, body) = app.get(&path, &token).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let times = bar_times(&body);
    assert!(
        *times.last().unwrap() > now - 2 * MIN,
        "includes the forming bar"
    );

    app.get(&path, &token).await;
    let calls = app.mocks.binance.history_calls();
    assert_eq!(calls.len(), 2);
    // The second call only fetches what was too recent to cache.
    assert!(
        calls[1].from >= now - 5 * MIN,
        "refetched {} min",
        (calls[1].to - calls[1].from) / MIN
    );
    let cached: i64 = sqlx::query_scalar("SELECT max(time) FROM bars_cache")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert!(cached < now - 2 * MIN);
}

#[sqlx::test]
async fn alpaca_falls_back_to_yahoo_without_keys(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let path = format!(
        "/api/v1/bars?symbol=ALPACA:BRK.B&timeframe=1D&from={T0}&to={}",
        T0 + 86_400_000
    );

    let (status, body) = app.get(&path, &token).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["symbol"], "ALPACA:BRK.B");
    assert_eq!(body["source"], "YAHOO:BRK-B");
    assert_eq!(app.mocks.yahoo.history_calls()[0].ticker, "BRK-B");
    assert!(app.mocks.alpaca.history_calls().is_empty());

    // With keys, the user's own Alpaca instance serves it.
    let (status, _, _) = app
        .call(
            "PUT",
            "/api/v1/providers/ALPACA/credentials",
            Some(&token),
            Some(json!({ "key_id": "PKLIVEKEY", "secret": "live-secret" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, body) = app.get(&path, &token).await;
    assert_eq!(body["source"], "ALPACA:BRK.B");
    assert_eq!(app.mocks.alpaca.history_calls()[0].ticker, "BRK.B");
    assert_eq!(
        app.mocks.keyed_with.lock().unwrap().as_slice(),
        [(
            "PKLIVEKEY".to_owned(),
            "live-secret".to_owned(),
            KeyEnvironment::Live
        )]
    );
}

#[sqlx::test]
async fn bad_requests_are_problems(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let cases = [
        (
            "/api/v1/bars?symbol=BTCUSDT&timeframe=1",
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation_failed",
        ),
        (
            "/api/v1/bars?symbol=BINANCE:BTCUSDT&timeframe=7X",
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation_failed",
        ),
        (
            "/api/v1/bars?symbol=NOPE:X&timeframe=1",
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation_failed",
        ),
        (
            "/api/v1/bars?symbol=COINBASE:BTC-USD&timeframe=1",
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation_failed",
        ),
        (
            "/api/v1/bars?symbol=BINANCE:BTCUSDT&timeframe=1&limit=0",
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation_failed",
        ),
        (
            "/api/v1/bars?symbol=BINANCE:BTCUSDT&timeframe=1&from=0&to=1000000000000",
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation_failed",
        ),
        (
            "/api/v1/bars?symbol=BINANCE:MISSING&timeframe=1&limit=5",
            StatusCode::NOT_FOUND,
            "unknown_symbol",
        ),
        (
            "/api/v1/bars?timeframe=1",
            StatusCode::BAD_REQUEST,
            "bad_request",
        ),
        (
            "/api/v1/symbols/resolve?symbol=YAHOO:MISSING",
            StatusCode::NOT_FOUND,
            "unknown_symbol",
        ),
        (
            "/api/v1/symbols?q=",
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation_failed",
        ),
    ];
    for (path, status, code) in cases {
        let (s, body, headers) = app.call("GET", path, Some(&token), None).await;
        assert_eq!(
            (s, body["code"].as_str()),
            (status, Some(code)),
            "{path}: {body}"
        );
        assert_eq!(headers[header::CONTENT_TYPE], "application/problem+json");
    }
    let (s, _, _) = app
        .call(
            "GET",
            "/api/v1/bars?symbol=BINANCE:X&timeframe=1",
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn search_and_resolve(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let (status, hits) = app.get("/api/v1/symbols?q=btc", &token).await;
    assert_eq!(status, StatusCode::OK);
    let symbols: Vec<&str> = hits
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["symbol"].as_str().unwrap())
        .collect();
    // Exchange symbols first (CME Bitcoin futures), then exact ticker
    // matches; Alpaca is skipped without keys.
    assert_eq!(
        symbols,
        [
            "CME:BTC1!",
            "BINANCE:BTC",
            "YAHOO:BTC",
            "BINANCE:BTCUSDT",
            "BINANCE:XBTC",
            "YAHOO:BTCUSDT",
            "YAHOO:XBTC"
        ]
    );
    let (_, only) = app
        .get("/api/v1/symbols?q=btc&provider=yahoo", &token)
        .await;
    assert_eq!(only.as_array().unwrap().len(), 3);

    let (status, info) = app
        .get("/api/v1/symbols/resolve?symbol=ALPACA:BTC", &token)
        .await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!(info["symbol"], "ALPACA:BTC");
    assert_eq!(info["source"], "YAHOO:BTC");
    assert_eq!(info["realtime"], json!({ "type": "live" }));
    assert_eq!(info["instrument"]["symbol"], "YAHOO:BTC");
    assert_eq!(info["instrument"]["session"], "24x7");
}

#[sqlx::test]
async fn openapi_lists_market_routes(pool: PgPool) {
    let app = TestApp::new(pool);
    let (status, doc, _) = app.call("GET", "/api/v1/openapi.json", None, None).await;
    assert_eq!(status, StatusCode::OK);
    for path in [
        "/api/v1/providers",
        "/api/v1/providers/{provider}/credentials",
        "/api/v1/bars",
        "/api/v1/symbols",
        "/api/v1/symbols/resolve",
        "/api/v1/ws",
    ] {
        assert!(doc["paths"].get(path).is_some(), "missing {path}");
    }
    let unauthorized = &doc["paths"]["/api/v1/bars"]["get"]["responses"]["401"]["content"];
    assert!(
        unauthorized.get("application/problem+json").is_some(),
        "{unauthorized}"
    );
    for schema in [
        "Bar",
        "Instrument",
        "Realtime",
        "Tick",
        "Quote",
        "BarsResponse",
    ] {
        assert!(
            doc["components"]["schemas"].get(schema).is_some(),
            "missing {schema}"
        );
    }
}

// ---- WebSocket ----

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn serve(app: &TestApp) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = router(app.state.clone());
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    format!("ws://{addr}/api/v1/ws")
}

async fn connect(url: &str) -> Ws {
    tokio_tungstenite::connect_async(url).await.unwrap().0
}

async fn send(ws: &mut Ws, msg: Value) {
    ws.send(Message::text(msg.to_string())).await.unwrap();
}

/// Next JSON message, skipping pings.
async fn recv(ws: &mut Ws) -> Value {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .expect("timed out waiting for a message")
            .expect("socket closed")
            .unwrap();
        match msg {
            Message::Text(t) => return serde_json::from_str(t.as_str()).unwrap(),
            Message::Close(frame) => return json!({ "closed": frame.map(|f| u16::from(f.code)) }),
            _ => {}
        }
    }
}

/// Skips messages until one matches.
async fn recv_until(ws: &mut Ws, pred: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..50 {
        let msg = recv(ws).await;
        if pred(&msg) {
            return msg;
        }
    }
    panic!("no matching message");
}

async fn eventually(what: &str, f: impl Fn() -> bool) {
    for _ in 0..200 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out waiting for {what}");
}

#[sqlx::test]
async fn ws_requires_auth(pool: PgPool) {
    let app = TestApp::new(pool);
    let url = serve(&app).await;

    let mut ws = connect(&url).await;
    send(
        &mut ws,
        json!({ "op": "subscribe", "symbol": "BINANCE:BTCUSDT" }),
    )
    .await;
    assert_eq!(recv(&mut ws).await["code"], "unauthorized");
    assert_eq!(recv(&mut ws).await, json!({ "closed": 4401 }));

    let mut ws = connect(&url).await;
    send(&mut ws, json!({ "op": "auth", "token": "garbage" })).await;
    assert_eq!(recv(&mut ws).await["code"], "unauthorized");

    let (user, token) = app.user("alice").await;
    let mut ws = connect(&url).await;
    send(&mut ws, json!({ "op": "auth", "token": token })).await;
    let ready = recv(&mut ws).await;
    assert_eq!(ready["type"], "ready");
    assert_eq!(ready["user_id"], user.to_string());
    send(&mut ws, json!({ "op": "ping", "id": 9 })).await;
    assert_eq!(recv(&mut ws).await, json!({ "type": "pong", "id": 9 }));
    send(&mut ws, json!({ "op": "bogus" })).await;
    assert_eq!(recv(&mut ws).await["code"], "bad_request");
}

#[sqlx::test]
async fn ws_fans_out_one_upstream_per_symbol(pool: PgPool) {
    let app = TestApp::new(pool);
    let url = serve(&app).await;
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;
    let binance = app.mocks.binance.clone();

    let mut a = connect(&url).await;
    send(&mut a, json!({ "op": "auth", "token": alice })).await;
    recv(&mut a).await;
    send(
        &mut a,
        json!({ "op": "subscribe", "id": 1, "symbol": "BINANCE:BTCUSDT", "timeframe": "5" }),
    )
    .await;
    let sub = recv(&mut a).await;
    assert_eq!(
        sub,
        json!({ "type": "subscribed", "id": 1, "symbol": "BINANCE:BTCUSDT", "source": "BINANCE:BTCUSDT",
                "timeframe": "5", "realtime": { "type": "live" } })
    );
    assert_eq!(
        recv(&mut a).await,
        json!({ "type": "status", "symbol": "BINANCE:BTCUSDT", "state": "live" })
    );
    assert_eq!(binance.subscribe_calls(), 1);
    let req = binance.calls.lock().unwrap().subscribe[0].clone();
    assert_eq!(req.tickers, ["BTCUSDT"]);
    assert_eq!(req.bars, Some(Timeframe::Minutes(1)));

    // A second client on the same symbol shares the upstream.
    let mut b = connect(&url).await;
    send(&mut b, json!({ "op": "auth", "token": bob })).await;
    recv(&mut b).await;
    send(
        &mut b,
        json!({ "op": "subscribe", "symbol": "BINANCE:BTCUSDT" }),
    )
    .await;
    assert_eq!(recv(&mut b).await["type"], "subscribed");
    assert_eq!(binance.subscribe_calls(), 1);
    assert_eq!(app.state.market.hub.counts(), (1, 1));

    // Events reach both; bars only those who asked for the timeframe.
    let now = now_ms();
    let minute = now.div_euclid(MIN) * MIN;
    let symbol: Symbol = "BINANCE:BTCUSDT".parse().unwrap();
    let up = binance.stream();
    up.send(Ok(StreamEvent::Trade {
        symbol: symbol.clone(),
        tick: Tick {
            time: now,
            price: 123.5,
            size: 2.0,
        },
    }))
    .unwrap();
    let bar = Bar {
        time: minute,
        open: 120.0,
        high: 130.0,
        low: 119.0,
        close: 125.0,
        volume: 3.0,
    };
    up.send(Ok(StreamEvent::Bar {
        symbol: symbol.clone(),
        timeframe: Timeframe::Minutes(1),
        bar,
        closed: false,
    }))
    .unwrap();

    let trade = recv_until(&mut b, |m| m["type"] == "trade").await;
    assert_eq!(
        trade,
        json!({ "type": "trade", "symbol": "BINANCE:BTCUSDT", "time": now, "price": 123.5, "size": 2.0 })
    );
    recv_until(&mut a, |m| m["type"] == "trade").await;
    let update = recv_until(&mut a, |m| m["type"] == "bar" && m["bar"]["close"] == 125.0).await;
    assert_eq!(update["timeframe"], "5");
    assert_eq!(update["closed"], false);
    assert_eq!(update["bar"]["time"], now.div_euclid(5 * MIN) * 5 * MIN);
    assert!(update["bar"]["high"].as_f64().unwrap() >= 130.0);

    // Unsubscribing everyone releases the upstream.
    send(
        &mut b,
        json!({ "op": "unsubscribe", "id": 2, "symbol": "BINANCE:BTCUSDT" }),
    )
    .await;
    recv_until(&mut b, |m| m["type"] == "unsubscribed").await;
    send(
        &mut b,
        json!({ "op": "unsubscribe", "symbol": "BINANCE:BTCUSDT" }),
    )
    .await;
    assert_eq!(
        recv_until(&mut b, |m| m["type"] == "error").await["code"],
        "not_subscribed"
    );
    assert_eq!(app.state.market.hub.counts(), (1, 1));
    drop(a);
    eventually("upstream release", || {
        app.state.market.hub.counts() == (0, 0)
    })
    .await;
    eventually("upstream stream dropped", || up.is_closed()).await;
}

#[sqlx::test]
async fn ws_reconnects_upstream_and_closes_on_key_change(pool: PgPool) {
    let app = TestApp::new(pool);
    let url = serve(&app).await;
    let (_, token) = app.user("alice").await;
    let (status, _, _) = app
        .call(
            "PUT",
            "/api/v1/providers/ALPACA/credentials",
            Some(&token),
            Some(json!({ "key_id": "PKKEY", "secret": "s" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let alpaca = app.mocks.alpaca.clone();

    let mut ws = connect(&url).await;
    send(&mut ws, json!({ "op": "auth", "token": token })).await;
    recv(&mut ws).await;
    for ticker in ["AAPL", "MSFT"] {
        send(
            &mut ws,
            json!({ "op": "subscribe", "symbol": format!("ALPACA:{ticker}") }),
        )
        .await;
        assert_eq!(
            recv_until(&mut ws, |m| m["type"] == "subscribed").await["source"],
            format!("ALPACA:{ticker}")
        );
    }
    // One multiplexed upstream for both of the user's symbols.
    eventually("multiplexed subscribe", || {
        alpaca
            .calls
            .lock()
            .unwrap()
            .subscribe
            .last()
            .is_some_and(|r| r.tickers.len() == 2)
    })
    .await;
    assert_eq!(app.state.market.hub.counts(), (1, 2));

    // The upstream drops: reconnect with backoff.
    let before = alpaca.subscribe_calls();
    let old = alpaca.stream();
    alpaca.calls.lock().unwrap().streams.clear();
    drop(old);
    recv_until(&mut ws, |m| m["state"] == "reconnecting").await;
    recv_until(&mut ws, |m| m["state"] == "live").await;
    assert!(alpaca.subscribe_calls() > before);

    // New keys end streams that used the old ones.
    app.call(
        "PUT",
        "/api/v1/providers/ALPACA/credentials",
        Some(&token),
        Some(json!({ "key_id": "PKNEWKEY", "secret": "s2" })),
    )
    .await;
    let closed = recv_until(&mut ws, |m| m["state"] == "closed").await;
    assert_eq!(closed["type"], "status");
    recv_until(&mut ws, |m| m["state"] == "closed").await;
    assert_eq!(app.state.market.hub.counts(), (0, 0));
}
