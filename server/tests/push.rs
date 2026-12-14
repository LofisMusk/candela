//! Push notification integration tests: the `/api/v1/notifications` API
//! against a real PostgreSQL (`DATABASE_URL`), and deliveries through
//! `Notifier` to ntfy and push services mocked with wiremock.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::http::StatusCode;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64URL};
use candela_server::{
    email::{Email, Mailer},
    push::{Channel, DeliveryStatus, Notification, Notifier, NotifierOptions, SkipReason, ece},
    rate_limit::Quota,
};
use common::TestApp;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header, method, path},
};

const SETTINGS: &str = "/api/v1/notifications/settings";
const SUBS: &str = "/api/v1/notifications/subscriptions";

/// A device: its push keys as the browser would report them.
struct Device {
    private: p256::SecretKey,
    auth: [u8; 16],
}

impl Device {
    fn new() -> Self {
        let mut auth = [0u8; 16];
        getrandom::fill(&mut auth).unwrap();
        Self {
            private: ece::random_secret_key().unwrap(),
            auth,
        }
    }

    fn keys(&self) -> Value {
        json!({
            "p256dh": B64URL.encode(ece::public_bytes(&self.private.public_key())),
            "auth": B64URL.encode(self.auth),
        })
    }

    fn decrypt(&self, body: &[u8]) -> Value {
        serde_json::from_slice(&ece::decrypt(&self.private, &self.auth, body).unwrap()).unwrap()
    }
}

/// A server whose push endpoints and ntfy live on `mock`.
fn app_with_mock(pool: PgPool, mock: &MockServer) -> TestApp {
    let ntfy = format!("{}/", mock.uri());
    TestApp::with_env(
        pool,
        &[
            ("CANDELA_NTFY_URL", ntfy.as_str()),
            ("CANDELA_NTFY_PUBLIC_URL", "https://ntfy.example.com"),
            ("CANDELA_NTFY_TOKEN", "tk_test"),
            ("CANDELA_PUSH_ALLOW_PRIVATE_ENDPOINTS", "true"),
        ],
    )
}

fn fast_options() -> NotifierOptions {
    NotifierOptions {
        attempts: 3,
        backoff_min: Duration::from_millis(10),
        backoff_max: Duration::from_millis(50),
        ttl: Duration::from_secs(60),
        rate: Quota::new(100, Duration::from_millis(1)),
    }
}

fn notifier(app: &TestApp, outbox: Arc<Mutex<Vec<Email>>>, options: NotifierOptions) -> Notifier {
    Notifier::new(
        app.pool.clone(),
        Mailer::Capture(outbox),
        &app.state.config,
        options,
    )
    .unwrap()
}

fn alert() -> Notification {
    Notification {
        title: "BINANCE:BTCUSDT crossed 100000".into(),
        body: "Price 100012.5 crossed above 100000 on 1m".into(),
        url: Some("/?symbol=BINANCE:BTCUSDT".into()),
        tag: Some("alert-1".into()),
    }
}

async fn register(
    app: &TestApp,
    token: &str,
    kind: &str,
    endpoint: &str,
    device: &Device,
) -> (StatusCode, Value) {
    app.post(
        SUBS,
        token,
        json!({ "kind": kind, "endpoint": endpoint, "keys": device.keys(), "expirationTime": null }),
    )
    .await
}

#[sqlx::test]
async fn settings_topics_and_email_opt_in(pool: PgPool) {
    let mock = MockServer::start().await;
    let app = app_with_mock(pool, &mock);
    let (_, token) = app.user("alice").await;

    let (status, s) = app.get(SETTINGS, &token).await;
    assert_eq!(status, StatusCode::OK, "{s}");
    let topic = s["ntfy"]["topic"].as_str().unwrap().to_owned();
    assert_eq!(topic.len(), 32);
    assert!(
        topic
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    );
    assert_eq!(s["ntfy"]["enabled"], true);
    assert_eq!(s["ntfy"]["available"], true);
    assert_eq!(s["ntfy"]["server_url"], "https://ntfy.example.com");
    assert_eq!(
        s["ntfy"]["subscribe_url"],
        format!("https://ntfy.example.com/{topic}")
    );
    assert_eq!(
        s["web_push"],
        json!({ "enabled": true, "available": true, "subscriptions": 0 })
    );
    assert_eq!(s["unified_push"]["enabled"], true);
    assert_eq!(
        s["email"],
        json!({ "enabled": false, "available": true, "address": "alice@example.com" })
    );
    // Stable across calls.
    let (_, again) = app.get(SETTINGS, &token).await;
    assert_eq!(again["ntfy"]["topic"], topic.as_str());

    let (status, s) = app
        .call(
            "PATCH",
            SETTINGS,
            Some(&token),
            Some(json!({ "email": true, "web_push": false })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{s}");
    assert_eq!(s["email"]["enabled"], true);
    assert_eq!(s["web_push"]["enabled"], false);
    assert_eq!(s["ntfy"]["enabled"], true);

    let (status, p) = app
        .call(
            "PATCH",
            SETTINGS,
            Some(&token),
            Some(json!({ "sms": true })),
        )
        .await;
    assert_eq!(
        (status, p["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("bad_request"))
    );

    let (status, s) = app
        .post("/api/v1/notifications/ntfy/topic", &token, json!({}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(s["ntfy"]["topic"], topic.as_str());
    assert_eq!(
        s["email"]["enabled"], true,
        "rotation keeps the other settings"
    );

    // Email needs a verified address.
    let unverified: Uuid = sqlx::query_scalar(
        "INSERT INTO users (email, username, password_hash) VALUES ('bob@example.com', 'bob', 'x') RETURNING id",
    )
    .fetch_one(&app.pool)
    .await
    .unwrap();
    let bob = common::token_for(unverified);
    let (status, p) = app
        .call(
            "PATCH",
            SETTINGS,
            Some(&bob),
            Some(json!({ "email": true })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{p}");
    assert_eq!(p["errors"][0]["field"], "email");
    let (_, s) = app.get(SETTINGS, &bob).await;
    assert_eq!(
        s["email"],
        json!({ "enabled": false, "available": false, "address": null })
    );

    let (status, _) = app.call("GET", SETTINGS, None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn ntfy_is_unavailable_without_a_server(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let (_, s) = app.get(SETTINGS, &token).await;
    assert_eq!(s["ntfy"]["available"], false);
    assert_eq!(s["ntfy"]["server_url"], Value::Null);
    assert_eq!(s["ntfy"]["subscribe_url"], Value::Null);

    let (status, r) = app
        .post(
            "/api/v1/notifications/test",
            &token,
            json!({ "channels": ["ntfy"] }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{r}");
    assert_eq!(
        r["channels"],
        json!([{ "channel": "ntfy", "status": "skipped", "reason": "not_configured",
                 "delivered": 0, "failed": 0, "removed": 0 }])
    );
}

#[sqlx::test]
async fn vapid_key_is_generated_once_and_survives_restarts(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let (status, k) = app
        .call("GET", "/api/v1/notifications/vapid-public-key", None, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{k}");
    let key = k["public_key"].as_str().unwrap().to_owned();
    assert_eq!(B64URL.decode(&key).unwrap().len(), 65);

    let restarted = TestApp::new(pool.clone());
    let (_, k2) = restarted
        .call("GET", "/api/v1/notifications/vapid-public-key", None, None)
        .await;
    assert_eq!(k2["public_key"], key.as_str());
    let stored: Vec<u8> = sqlx::query_scalar("SELECT private_key_ciphertext FROM push_vapid_keys")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(stored.len() > 32, "the private key is stored encrypted");

    // A key from the environment wins (RFC 8291 appendix A key pair).
    let configured = TestApp::with_env(
        pool.clone(),
        &[(
            "CANDELA_VAPID_PRIVATE_KEY",
            "yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw",
        )],
    );
    let (_, k3) = configured
        .call("GET", "/api/v1/notifications/vapid-public-key", None, None)
        .await;
    assert_eq!(
        k3["public_key"],
        "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8"
    );

    // A changed CANDELA_SECRET_KEY makes the stored key unusable: reported, not replaced.
    let rekeyed = TestApp::with_env(
        pool.clone(),
        &[(
            "CANDELA_SECRET_KEY",
            "HwAeHRwbGhkYFxYVFBMSERAPDg0MCwoJCAcGBQQDAgE=",
        )],
    );
    let (status, p) = rekeyed
        .call("GET", "/api/v1/notifications/vapid-public-key", None, None)
        .await;
    assert_eq!(
        (status, p["code"].as_str()),
        (StatusCode::INTERNAL_SERVER_ERROR, Some("internal"))
    );
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM push_vapid_keys")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 1);
}

#[sqlx::test]
async fn subscriptions_register_update_move_and_delete(pool: PgPool) {
    let app = TestApp::with_env(pool, &[("CANDELA_PUSH_ALLOW_PRIVATE_ENDPOINTS", "true")]);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;
    let phone = Device::new();
    let endpoint = "https://fcm.googleapis.com/fcm/send/secret-device-token";

    let (status, sub) = register(&app, &alice, "web_push", endpoint, &phone).await;
    assert_eq!(status, StatusCode::CREATED, "{sub}");
    let id = sub["id"].as_str().unwrap().to_owned();
    assert_eq!(sub["kind"], "web_push");
    assert_eq!(sub["push_service"], "https://fcm.googleapis.com");
    assert_eq!(sub["last_success_at"], Value::Null);
    assert!(!sub.to_string().contains("secret-device-token"));

    // Same endpoint again: updated in place, with new keys and a label.
    let renewed = Device::new();
    let (status, sub) = app
        .post(
            SUBS,
            &alice,
            json!({ "kind": "web_push", "endpoint": endpoint, "keys": renewed.keys(), "label": " Pixel 9 " }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{sub}");
    assert_eq!(sub["id"], id.as_str());
    assert_eq!(sub["label"], "Pixel 9");

    let (status, up) = register(
        &app,
        &alice,
        "unified_push",
        "https://ntfy.sh/upAbCdEf?up=1",
        &phone,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{up}");
    let (_, list) = app.get(SUBS, &alice).await;
    assert_eq!(list["subscriptions"].as_array().unwrap().len(), 2);
    let (_, s) = app.get(SETTINGS, &alice).await;
    assert_eq!(s["web_push"]["subscriptions"], 1);
    assert_eq!(s["unified_push"]["subscriptions"], 1);

    // Bob cannot delete Alice's subscription...
    let (status, _) = app
        .call("DELETE", &format!("{SUBS}/{id}"), Some(&bob), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // ...but registering the same endpoint (same browser, other account) moves it.
    let (status, moved) = register(&app, &bob, "web_push", endpoint, &phone).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(moved["id"], id.as_str());
    let (_, list) = app.get(SUBS, &alice).await;
    assert_eq!(list["subscriptions"].as_array().unwrap().len(), 1);

    let (status, _) = app
        .call("DELETE", &format!("{SUBS}/{id}"), Some(&bob), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = app
        .call("DELETE", &format!("{SUBS}/{id}"), Some(&bob), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn subscriptions_are_validated(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("alice").await;
    let device = Device::new();

    for endpoint in [
        "http://push.example.com/x",
        "https://127.0.0.1/push",
        "https://169.254.169.254/latest/meta-data",
        "https://localhost/push",
        "https://[::1]/push",
    ] {
        let (status, p) = register(&app, &token, "web_push", endpoint, &device).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{endpoint}: {p}");
        assert_eq!(p["errors"][0]["field"], "endpoint");
    }

    let (status, p) = app
        .post(
            SUBS,
            &token,
            json!({ "kind": "web_push", "endpoint": "https://push.example.com/x",
                    "keys": { "p256dh": "AAAA", "auth": "AAAA" }, "label": "x".repeat(101) }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let fields: Vec<&str> = p["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["field"].as_str().unwrap())
        .collect();
    assert_eq!(fields, ["keys.p256dh", "keys.auth", "label"]);

    let (status, _) = app
        .post(
            SUBS,
            &token,
            json!({ "kind": "fcm", "endpoint": "https://x.example", "keys": device.keys() }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[sqlx::test]
async fn subscription_limit(pool: PgPool) {
    let app = TestApp::new(pool);
    let (user, token) = app.user("alice").await;
    let device = Device::new();
    for i in 0..50 {
        sqlx::query(
            "INSERT INTO push_subscriptions (user_id, kind, endpoint, p256dh, auth)
             VALUES ($1, 'web_push', $2, $3, $4)",
        )
        .bind(user)
        .bind(format!("https://push.example.com/{i}"))
        .bind(ece::public_bytes(&device.private.public_key()).to_vec())
        .bind(device.auth.to_vec())
        .execute(&app.pool)
        .await
        .unwrap();
    }
    let (status, p) = register(
        &app,
        &token,
        "web_push",
        "https://push.example.com/new",
        &device,
    )
    .await;
    assert_eq!(
        (status, p["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("limit_reached"))
    );
    // Re-registering an existing one is still fine.
    let (status, _) = register(
        &app,
        &token,
        "web_push",
        "https://push.example.com/7",
        &device,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[sqlx::test]
async fn delivers_to_ntfy_web_push_unified_push_and_email(pool: PgPool) {
    let mock = MockServer::start().await;
    let app = app_with_mock(pool, &mock);
    let (user, token) = app.user("alice").await;
    let (_, s) = app
        .call(
            "PATCH",
            SETTINGS,
            Some(&token),
            Some(json!({ "email": true })),
        )
        .await;
    let topic = s["ntfy"]["topic"].as_str().unwrap().to_owned();

    Mock::given(method("POST"))
        .and(path("/"))
        .and(header("authorization", "Bearer tk_test"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "x" })))
        .expect(1)
        .mount(&mock)
        .await;
    Mock::given(method("POST"))
        .and(path("/push/browser"))
        .and(header("content-encoding", "aes128gcm"))
        .respond_with(ResponseTemplate::new(201))
        .expect(1)
        .mount(&mock)
        .await;
    Mock::given(method("POST"))
        .and(path("/push/android"))
        .respond_with(ResponseTemplate::new(201))
        .expect(1)
        .mount(&mock)
        .await;

    let browser = Device::new();
    let android = Device::new();
    let browser_endpoint = format!("{}/push/browser", mock.uri());
    let android_endpoint = format!("{}/push/android", mock.uri());
    assert_eq!(
        register(&app, &token, "web_push", &browser_endpoint, &browser)
            .await
            .0,
        StatusCode::CREATED
    );
    assert_eq!(
        register(&app, &token, "unified_push", &android_endpoint, &android)
            .await
            .0,
        StatusCode::CREATED
    );

    let outbox = Arc::new(Mutex::new(Vec::new()));
    let notifier = notifier(&app, outbox.clone(), fast_options());
    let report = notifier.send(user, &alert(), &Channel::ALL).await.unwrap();
    for channel in Channel::ALL {
        let r = report.channel(channel).unwrap();
        assert_eq!(
            (r.status, r.delivered),
            (DeliveryStatus::Sent, 1),
            "{channel:?}: {r:?}"
        );
    }
    assert!(report.delivered());

    let requests = mock.received_requests().await.unwrap();
    let ntfy = requests.iter().find(|r| r.url.path() == "/").unwrap();
    let published: Value = serde_json::from_slice(&ntfy.body).unwrap();
    assert_eq!(published["topic"], topic.as_str());
    assert_eq!(published["title"], "BINANCE:BTCUSDT crossed 100000");
    assert_eq!(
        published["message"],
        "Price 100012.5 crossed above 100000 on 1m"
    );
    assert_eq!(
        published["click"],
        "https://candela.test/?symbol=BINANCE:BTCUSDT"
    );
    assert_eq!(published["priority"], 4);

    let vapid = notifier.vapid().await.unwrap().public_key();
    for (endpoint_path, device) in [("/push/browser", &browser), ("/push/android", &android)] {
        let req = requests
            .iter()
            .find(|r| r.url.path() == endpoint_path)
            .unwrap();
        let h = |name: &str| req.headers.get(name).unwrap().to_str().unwrap().to_owned();
        assert_eq!(h("ttl"), "60");
        assert_eq!(h("urgency"), "high");
        assert_eq!(h("content-type"), "application/octet-stream");
        assert_eq!(h("topic").len(), 32);
        let auth = h("authorization");
        assert!(auth.starts_with("vapid t="), "{auth}");
        assert!(auth.ends_with(&format!(", k={vapid}")), "{auth}");
        let payload = device.decrypt(&req.body);
        assert_eq!(
            payload,
            json!({ "title": "BINANCE:BTCUSDT crossed 100000",
                    "body": "Price 100012.5 crossed above 100000 on 1m",
                    "url": "/?symbol=BINANCE:BTCUSDT", "tag": "alert-1" })
        );
    }

    let sent = outbox.lock().unwrap().clone();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].to, "alice@example.com");
    assert_eq!(sent[0].subject, "BINANCE:BTCUSDT crossed 100000");
    assert!(
        sent[0]
            .body
            .contains("https://candela.test/?symbol=BINANCE:BTCUSDT")
    );

    let (_, list) = app.get(SUBS, &token).await;
    for sub in list["subscriptions"].as_array().unwrap() {
        assert!(sub["last_success_at"].is_i64(), "{sub}");
    }
}

/// With the web app elsewhere (`CANDELA_WEB_URL`), links that leave the app
/// (ntfy click, email) point below it; the Web Push payload keeps the route
/// relative, for the app to resolve against its own base.
#[sqlx::test]
async fn links_point_at_the_web_url(pool: PgPool) {
    let mock = MockServer::start().await;
    let ntfy = format!("{}/", mock.uri());
    let app = TestApp::with_env(
        pool,
        &[
            ("CANDELA_NTFY_URL", ntfy.as_str()),
            ("CANDELA_PUSH_ALLOW_PRIVATE_ENDPOINTS", "true"),
            ("CANDELA_CORS_ORIGINS", "https://lofismusk.github.io"),
            ("CANDELA_WEB_URL", "https://lofismusk.github.io/candela/"),
        ],
    );
    let (user, token) = app.user("bob").await;
    app.call(
        "PATCH",
        SETTINGS,
        Some(&token),
        Some(json!({ "email": true })),
    )
    .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(201))
        .mount(&mock)
        .await;
    let device = Device::new();
    let endpoint = format!("{}/push/browser", mock.uri());
    assert_eq!(
        register(&app, &token, "web_push", &endpoint, &device)
            .await
            .0,
        StatusCode::CREATED
    );

    let outbox = Arc::new(Mutex::new(Vec::new()));
    let report = notifier(&app, outbox.clone(), fast_options())
        .send(user, &alert(), &Channel::ALL)
        .await
        .unwrap();
    assert!(report.delivered());

    let requests = mock.received_requests().await.unwrap();
    let published: Value =
        serde_json::from_slice(&requests.iter().find(|r| r.url.path() == "/").unwrap().body)
            .unwrap();
    assert_eq!(
        published["click"],
        "https://lofismusk.github.io/candela/?symbol=BINANCE:BTCUSDT"
    );
    let push = requests
        .iter()
        .find(|r| r.url.path() == "/push/browser")
        .unwrap();
    assert_eq!(
        device.decrypt(&push.body)["url"],
        "/?symbol=BINANCE:BTCUSDT"
    );
    let sent = outbox.lock().unwrap().clone();
    assert!(
        sent[0]
            .body
            .contains("https://lofismusk.github.io/candela/?symbol=BINANCE:BTCUSDT"),
        "{}",
        sent[0].body
    );
}

#[sqlx::test]
async fn retries_transient_errors_and_drops_gone_subscriptions(pool: PgPool) {
    let mock = MockServer::start().await;
    let app = app_with_mock(pool, &mock);
    let (user, token) = app.user("alice").await;

    // Fails twice with 503, then accepts.
    Mock::given(method("POST"))
        .and(path("/push/flaky"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(2)
        .with_priority(1)
        .mount(&mock)
        .await;
    Mock::given(method("POST"))
        .and(path("/push/flaky"))
        .respond_with(ResponseTemplate::new(201))
        .with_priority(2)
        .mount(&mock)
        .await;
    Mock::given(method("POST"))
        .and(path("/push/gone"))
        .respond_with(ResponseTemplate::new(410))
        .expect(1)
        .mount(&mock)
        .await;
    Mock::given(method("POST"))
        .and(path("/push/rejected"))
        .respond_with(ResponseTemplate::new(400))
        .expect(1)
        .mount(&mock)
        .await;
    Mock::given(method("POST"))
        .and(path("/push/down"))
        .respond_with(ResponseTemplate::new(500))
        .expect(3)
        .mount(&mock)
        .await;

    let device = Device::new();
    for name in ["flaky", "gone", "rejected", "down"] {
        let endpoint = format!("{}/push/{name}", mock.uri());
        assert_eq!(
            register(&app, &token, "web_push", &endpoint, &device)
                .await
                .0,
            StatusCode::CREATED
        );
    }

    let notifier = notifier(&app, Arc::default(), fast_options());
    let report = notifier
        .send(user, &alert(), &[Channel::WebPush])
        .await
        .unwrap();
    let r = report.channel(Channel::WebPush).unwrap();
    assert_eq!(r.status, DeliveryStatus::Partial, "{r:?}");
    assert_eq!((r.delivered, r.failed, r.removed), (1, 2, 1));
    let error = r.error.as_deref().unwrap();
    assert!(error.starts_with("the service answered"), "{error}");
    assert!(
        !error.contains("/push/"),
        "errors never carry endpoints: {error}"
    );
    assert!(
        report.channel(Channel::Ntfy).is_none(),
        "only requested channels are reported"
    );

    let flaky = mock
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/push/flaky")
        .count();
    assert_eq!(flaky, 3);

    let left: Vec<String> =
        sqlx::query_scalar("SELECT endpoint FROM push_subscriptions ORDER BY endpoint")
            .fetch_all(&app.pool)
            .await
            .unwrap();
    let names: Vec<&str> = left.iter().map(|e| e.rsplit('/').next().unwrap()).collect();
    assert_eq!(
        names,
        ["down", "flaky", "rejected"],
        "only the gone subscription is removed"
    );
}

#[sqlx::test]
async fn respects_settings_and_rate_limit(pool: PgPool) {
    let mock = MockServer::start().await;
    let app = app_with_mock(pool, &mock);
    let (user, token) = app.user("alice").await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&mock)
        .await;

    let outbox: Arc<Mutex<Vec<Email>>> = Arc::default();
    let limited = NotifierOptions {
        rate: Quota::new(2, Duration::from_secs(3600)),
        ..fast_options()
    };
    let notifier = notifier(&app, outbox.clone(), limited);

    // No settings row yet: no ntfy topic, email off, no subscriptions.
    let report = notifier.send(user, &alert(), &Channel::ALL).await.unwrap();
    let reasons: Vec<Option<SkipReason>> = report.channels.iter().map(|c| c.reason).collect();
    assert_eq!(
        reasons,
        [
            Some(SkipReason::NoTarget),
            Some(SkipReason::NoTarget),
            Some(SkipReason::NoTarget),
            Some(SkipReason::Disabled),
        ]
    );

    app.call(
        "PATCH",
        SETTINGS,
        Some(&token),
        Some(json!({ "ntfy": false })),
    )
    .await;
    let report = notifier
        .send(user, &alert(), &[Channel::Ntfy, Channel::Ntfy])
        .await
        .unwrap();
    assert_eq!(report.channels.len(), 1, "channels are deduplicated");
    assert_eq!(report.channels[0].reason, Some(SkipReason::Disabled));

    let report = notifier
        .send(user, &alert(), &[Channel::Ntfy, Channel::Email])
        .await
        .unwrap();
    assert!(
        report
            .channels
            .iter()
            .all(|c| c.reason == Some(SkipReason::RateLimited))
    );
    // Another user has their own budget.
    let (bob, _) = app.user("bob").await;
    let report = notifier
        .send(bob, &alert(), &[Channel::Email])
        .await
        .unwrap();
    assert_eq!(report.channels[0].reason, Some(SkipReason::Disabled));

    assert!(mock.received_requests().await.unwrap().is_empty());
    assert!(outbox.lock().unwrap().is_empty());
}

#[sqlx::test]
async fn test_endpoint_sends_and_is_rate_limited(pool: PgPool) {
    let mock = MockServer::start().await;
    let app = app_with_mock(pool, &mock);
    let (_, token) = app.user("alice").await;
    Mock::given(method("POST"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&mock)
        .await;

    // An empty body tests every channel.
    let req = axum::http::Request::builder()
        .method("POST")
        .uri("/api/v1/notifications/test")
        .header("authorization", format!("Bearer {token}"))
        .body(axum::body::Body::empty())
        .unwrap();
    let (status, _, bytes) = app.send(req).await;
    assert_eq!(status, StatusCode::OK);
    let report: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        report["channels"],
        json!([
            { "channel": "ntfy", "status": "sent", "delivered": 1, "failed": 0, "removed": 0 },
            { "channel": "web_push", "status": "skipped", "reason": "no_target", "delivered": 0, "failed": 0, "removed": 0 },
            { "channel": "unified_push", "status": "skipped", "reason": "no_target", "delivered": 0, "failed": 0, "removed": 0 },
            { "channel": "email", "status": "skipped", "reason": "disabled", "delivered": 0, "failed": 0, "removed": 0 },
        ])
    );
    let requests = mock.received_requests().await.unwrap();
    let published: Value = serde_json::from_slice(&requests[0].body).unwrap();
    assert_eq!(published["title"], "Candela test notification");
    assert_eq!(published["click"], "https://candela.test/");

    for _ in 0..4 {
        let (status, _) = app
            .post(
                "/api/v1/notifications/test",
                &token,
                json!({ "channels": ["email"] }),
            )
            .await;
        assert_eq!(status, StatusCode::OK);
    }
    let (status, p) = app
        .post(
            "/api/v1/notifications/test",
            &token,
            json!({ "channels": ["email"] }),
        )
        .await;
    assert_eq!(
        (status, p["code"].as_str()),
        (StatusCode::TOO_MANY_REQUESTS, Some("rate_limited"))
    );
}
