//! Auth API integration tests against a real PostgreSQL (`DATABASE_URL`).
//! `sqlx::test` creates a fresh database per test and applies the migrations.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use candela_server::{
    AppState,
    config::Config,
    email::{Email, Mailer},
    rate_limit::{AuthQuotas, Quota},
    router,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

struct TestApp {
    router: Router,
    outbox: Arc<Mutex<Vec<Email>>>,
    pool: PgPool,
}

fn config(extra: &[(&str, &str)]) -> Config {
    let base = [
        ("CANDELA_PUBLIC_URL", "https://candela.test"),
        ("DATABASE_URL", "postgres://unused"),
        ("CANDELA_JWT_SECRET", "integration-test-secret-0123456789"),
        (
            "CANDELA_SECRET_KEY",
            "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=",
        ),
    ];
    // No uploads here; one shared directory keeps `./data` out of the source tree.
    let data_dir = std::env::temp_dir().join("candela-server-tests");
    let data_dir = data_dir.to_string_lossy().into_owned();
    let storage = [("CANDELA_DATA_DIR", data_dir.as_str())];
    Config::from_lookup(|key| {
        extra
            .iter()
            .chain(base.iter())
            .chain(storage.iter())
            .find(|(k, _)| *k == key)
            .map(|(_, v)| (*v).to_owned())
    })
    .unwrap()
}

impl TestApp {
    fn new(pool: PgPool) -> Self {
        Self::with(pool, &[], AuthQuotas::unlimited())
    }

    fn with(pool: PgPool, env: &[(&str, &str)], quotas: AuthQuotas) -> Self {
        let outbox = Arc::new(Mutex::new(Vec::new()));
        let state = AppState::new(
            config(env),
            pool.clone(),
            Mailer::Capture(outbox.clone()),
            quotas,
        )
        .unwrap();
        Self {
            router: router(state),
            outbox,
            pool,
        }
    }

    async fn refresh(&self, token: &str) -> (StatusCode, Value) {
        self.post("/api/v1/auth/refresh", json!({ "refresh_token": token }))
            .await
    }

    /// Lets `seconds` pass for every session.
    async fn age_sessions(&self, seconds: i32) {
        sqlx::query("UPDATE sessions SET last_used_at = last_used_at - make_interval(secs => $1)")
            .bind(f64::from(seconds))
            .execute(&self.pool)
            .await
            .unwrap();
    }

    async fn send(&self, req: Request<Body>) -> (StatusCode, Value, axum::http::HeaderMap) {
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

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let req = Request::post(path)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let (status, body, _) = self.send(req).await;
        (status, body)
    }

    async fn get(&self, path: &str, bearer: Option<&str>) -> (StatusCode, Value) {
        let mut req = Request::get(path);
        if let Some(token) = bearer {
            req = req.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let (status, body, _) = self.send(req.body(Body::empty()).unwrap()).await;
        (status, body)
    }

    /// Waits for the `n`-th (1-based) email sent to `to`; emails are sent in the background.
    async fn email(&self, to: &str, n: usize) -> Email {
        for _ in 0..200 {
            let found = self
                .outbox
                .lock()
                .unwrap()
                .iter()
                .filter(|e| e.to == to)
                .nth(n - 1)
                .cloned();
            if let Some(email) = found {
                return email;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("no email #{n} to {to}");
    }

    async fn emails_to(&self, to: &str) -> usize {
        tokio::time::sleep(Duration::from_millis(100)).await;
        self.outbox
            .lock()
            .unwrap()
            .iter()
            .filter(|e| e.to == to)
            .count()
    }

    async fn register(&self, email: &str, username: &str, password: &str) -> StatusCode {
        self.post(
            "/api/v1/auth/register",
            json!({ "email": email, "username": username, "password": password }),
        )
        .await
        .0
    }

    /// Registers and verifies an account, returns a login response.
    async fn signed_up(&self, email: &str, username: &str, password: &str) -> Value {
        assert_eq!(
            self.register(email, username, password).await,
            StatusCode::ACCEPTED
        );
        let token = link_token(&self.email(email, 1).await);
        let (status, _) = self
            .post("/api/v1/auth/verify-email", json!({ "token": token }))
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        self.login(username, password).await
    }

    async fn login(&self, identifier: &str, password: &str) -> Value {
        let (status, body) = self
            .post(
                "/api/v1/auth/login",
                json!({ "identifier": identifier, "password": password }),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }
}

/// Extracts the token from a `…#token=<token>` link in an email body.
fn link_token(email: &Email) -> String {
    let start = email.body.find("#token=").expect("link in email") + "#token=".len();
    email.body[start..]
        .split_whitespace()
        .next()
        .unwrap()
        .to_owned()
}

fn code(body: &Value) -> &str {
    body["code"].as_str().unwrap_or_default()
}

#[sqlx::test]
async fn register_verify_login_and_me(pool: PgPool) {
    let app = TestApp::new(pool);
    assert_eq!(
        app.register(" Trader@Example.com ", "Trader_1", "correct horse")
            .await,
        StatusCode::ACCEPTED
    );

    // Not verified yet: the right password gives 403, the wrong one 401.
    let (status, body) = app
        .post(
            "/api/v1/auth/login",
            json!({ "identifier": "trader_1", "password": "correct horse" }),
        )
        .await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::FORBIDDEN, "email_not_verified")
    );
    let (status, body) = app
        .post(
            "/api/v1/auth/login",
            json!({ "identifier": "trader_1", "password": "wrong horse" }),
        )
        .await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::UNAUTHORIZED, "invalid_credentials")
    );

    let email = app.email("trader@example.com", 1).await;
    assert!(
        email
            .body
            .contains("https://candela.test/verify-email#token=")
    );
    let token = link_token(&email);
    let (status, _) = app
        .post("/api/v1/auth/verify-email", json!({ "token": token }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = app
        .post("/api/v1/auth/verify-email", json!({ "token": token }))
        .await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::UNAUTHORIZED, "invalid_token")
    );

    // Login by username (any case) and by email (any case).
    app.login("TRADER_1", "correct horse").await;
    let tokens = app.login("TRADER@example.COM", "correct horse").await;
    assert_eq!(tokens["token_type"], "Bearer");
    assert_eq!(tokens["expires_in"], 900);
    assert_eq!(tokens["refresh_expires_in"], 30 * 24 * 3600);
    assert_eq!(tokens["user"]["username"], "Trader_1");

    let access = tokens["access_token"].as_str().unwrap();
    let (status, me) = app.get("/api/v1/auth/me", Some(access)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["email"], "trader@example.com");
    assert_eq!(me["username"], "Trader_1");
    assert_eq!(me["email_verified"], true);
    assert!(me["created_at"].as_i64().unwrap() > 1_700_000_000_000);

    let (status, body) = app.get("/api/v1/auth/me", None).await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::UNAUTHORIZED, "unauthorized")
    );
    let (status, _) = app.get("/api/v1/auth/me", Some("not-a-jwt")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn register_validation_conflicts_and_enumeration_safety(pool: PgPool) {
    let app = TestApp::new(pool);

    let (status, body) = app
        .post(
            "/api/v1/auth/register",
            json!({ "email": "nope", "username": "x", "password": "short" }),
        )
        .await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::UNPROCESSABLE_ENTITY, "validation_failed")
    );
    let fields: Vec<_> = body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["field"].as_str().unwrap())
        .collect();
    assert_eq!(fields, ["email", "username", "password"]);

    let (status, body) = app
        .post("/api/v1/auth/register", json!({ "email": "a@b.co" }))
        .await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::BAD_REQUEST, "bad_request")
    );

    app.signed_up("first@example.com", "first", "password-1")
        .await;

    // Taken username (case-insensitive) is reported, whatever the email.
    let (status, body) = app
        .post(
            "/api/v1/auth/register",
            json!({ "email": "first@example.com", "username": "FIRST", "password": "password-2" }),
        )
        .await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::CONFLICT, "username_taken")
    );

    // Existing email: same 202 as a new account, the owner gets a notice instead.
    assert_eq!(
        app.register("First@Example.com", "second", "password-2")
            .await,
        StatusCode::ACCEPTED
    );
    let notice = app.email("first@example.com", 2).await;
    assert!(notice.body.contains("already have one (username: first)"));
    let users: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(users, 1);

    // Unknown and unverified-free addresses get the same answer from resend.
    let (status, _) = app
        .post(
            "/api/v1/auth/resend-verification",
            json!({ "email": "ghost@example.com" }),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let (status, _) = app
        .post(
            "/api/v1/auth/resend-verification",
            json!({ "email": "first@example.com" }),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(app.emails_to("ghost@example.com").await, 0);
    assert_eq!(
        app.emails_to("first@example.com").await,
        2,
        "verified: nothing resent"
    );
}

#[sqlx::test]
async fn resend_verification_replaces_old_link(pool: PgPool) {
    let app = TestApp::new(pool);
    app.register("late@example.com", "late", "password-1").await;
    let first = link_token(&app.email("late@example.com", 1).await);
    let (status, _) = app
        .post(
            "/api/v1/auth/resend-verification",
            json!({ "email": "LATE@example.com" }),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let second = link_token(&app.email("late@example.com", 2).await);

    let (status, _) = app
        .post("/api/v1/auth/verify-email", json!({ "token": first }))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = app
        .post("/api/v1/auth/verify-email", json!({ "token": second }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[sqlx::test]
async fn closed_registration(pool: PgPool) {
    let app = TestApp::with(
        pool,
        &[("CANDELA_REGISTRATION", "closed")],
        AuthQuotas::unlimited(),
    );
    let (status, body) = app
        .post(
            "/api/v1/auth/register",
            json!({ "email": "a@example.com", "username": "abc", "password": "password-1" }),
        )
        .await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::FORBIDDEN, "registration_closed")
    );
}

#[sqlx::test]
async fn unknown_user_and_wrong_password_look_the_same(pool: PgPool) {
    let app = TestApp::new(pool);
    app.signed_up("real@example.com", "real", "password-1")
        .await;
    for (identifier, password) in [
        ("real", "wrong-pass"),
        ("ghost", "password-1"),
        ("ghost@example.com", "x"),
    ] {
        let (status, body) = app
            .post(
                "/api/v1/auth/login",
                json!({ "identifier": identifier, "password": password }),
            )
            .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(code(&body), "invalid_credentials");
        assert_eq!(body["title"], "Invalid email/username or password");
    }
}

#[sqlx::test]
async fn a_lost_refresh_answer_can_be_asked_for_again(pool: PgPool) {
    let app = TestApp::new(pool);
    let login = app.signed_up("net@example.com", "net", "password-1").await;
    let r1 = login["refresh_token"].as_str().unwrap().to_owned();
    let (status, body) = app.refresh(&r1).await;
    assert_eq!(status, StatusCode::OK);
    let r2 = body["refresh_token"].as_str().unwrap().to_owned();

    // The same token again gives the same successor, as often as needed.
    app.age_sessions(20).await;
    for _ in 0..2 {
        let (status, body) = app.refresh(&r1).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["refresh_token"], r2);
        let (status, _) = app
            .get("/api/v1/auth/me", body["access_token"].as_str())
            .await;
        assert_eq!(status, StatusCode::OK);
    }

    // Repeating did not extend the time: 31 s after the rotation it is theft.
    app.age_sessions(11).await;
    let (status, body) = app.refresh(&r1).await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::UNAUTHORIZED, "invalid_token")
    );
    let (status, _) = app.refresh(&r2).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn a_token_two_rotations_old_is_never_accepted(pool: PgPool) {
    let app = TestApp::new(pool);
    let login = app.signed_up("two@example.com", "two", "password-1").await;
    let r1 = login["refresh_token"].as_str().unwrap().to_owned();
    let (_, body) = app.refresh(&r1).await;
    let r2 = body["refresh_token"].as_str().unwrap().to_owned();
    let (_, body) = app.refresh(&r2).await;
    let r3 = body["refresh_token"].as_str().unwrap().to_owned();

    let (status, _) = app.refresh(&r1).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body) = app.refresh(&r2).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["refresh_token"], r3);
}

#[sqlx::test]
async fn a_repeated_refresh_does_not_bring_a_session_back(pool: PgPool) {
    let app = TestApp::new(pool);
    let login = app.signed_up("out@example.com", "out", "password-1").await;
    let r1 = login["refresh_token"].as_str().unwrap().to_owned();
    let (_, body) = app.refresh(&r1).await;
    let (status, _) = app
        .post(
            "/api/v1/auth/logout",
            json!({ "refresh_token": body["refresh_token"] }),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = app.refresh(&r1).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn two_refreshes_at_once_get_the_same_token(pool: PgPool) {
    let app = TestApp::new(pool);
    let login = app
        .signed_up("tabs@example.com", "tabs", "password-1")
        .await;
    let r1 = login["refresh_token"].as_str().unwrap().to_owned();
    let ((s1, a), (s2, b)) = tokio::join!(app.refresh(&r1), app.refresh(&r1));
    assert_eq!((s1, s2), (StatusCode::OK, StatusCode::OK));
    assert_eq!(a["refresh_token"], b["refresh_token"]);
}

#[sqlx::test]
async fn refresh_rotates_and_detects_reuse(pool: PgPool) {
    let app = TestApp::new(pool);
    let login = app.signed_up("rot@example.com", "rot", "password-1").await;
    let r1 = login["refresh_token"].as_str().unwrap().to_owned();

    let (status, body) = app
        .post("/api/v1/auth/refresh", json!({ "refresh_token": r1 }))
        .await;
    assert_eq!(status, StatusCode::OK);
    let r2 = body["refresh_token"].as_str().unwrap().to_owned();
    assert_ne!(r1, r2);
    let (status, _) = app
        .get("/api/v1/auth/me", body["access_token"].as_str())
        .await;
    assert_eq!(status, StatusCode::OK);

    // Replaying the rotated token later revokes the session, so r2 dies too.
    app.age_sessions(31).await;
    let (status, body) = app
        .post("/api/v1/auth/refresh", json!({ "refresh_token": r1 }))
        .await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::UNAUTHORIZED, "invalid_token")
    );
    let (status, _) = app
        .post("/api/v1/auth/refresh", json!({ "refresh_token": r2 }))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Other sessions are unaffected.
    let other = app.login("rot", "password-1").await;
    let (status, _) = app
        .post(
            "/api/v1/auth/refresh",
            json!({ "refresh_token": other["refresh_token"] }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = app
        .post(
            "/api/v1/auth/refresh",
            json!({ "refresh_token": "garbage" }),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn logout_revokes_the_session(pool: PgPool) {
    let app = TestApp::new(pool);
    let login = app.signed_up("out@example.com", "out", "password-1").await;
    let refresh = login["refresh_token"].clone();

    let (status, _) = app
        .post("/api/v1/auth/logout", json!({ "refresh_token": refresh }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = app
        .post("/api/v1/auth/refresh", json!({ "refresh_token": refresh }))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Idempotent and silent for unknown tokens.
    for token in [refresh, json!("garbage")] {
        let (status, _) = app
            .post("/api/v1/auth/logout", json!({ "refresh_token": token }))
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
}

#[sqlx::test]
async fn forgot_and_reset_password(pool: PgPool) {
    let app = TestApp::new(pool);
    let login = app
        .signed_up("pw@example.com", "pwuser", "old-password")
        .await;

    let (status, _) = app
        .post(
            "/api/v1/auth/forgot-password",
            json!({ "email": "nobody@example.com" }),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(app.emails_to("nobody@example.com").await, 0);

    let (status, _) = app
        .post(
            "/api/v1/auth/forgot-password",
            json!({ "email": "PW@example.com" }),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let email = app.email("pw@example.com", 2).await;
    assert!(
        email
            .body
            .contains("https://candela.test/reset-password#token=")
    );
    let token = link_token(&email);

    let (status, body) = app
        .post(
            "/api/v1/auth/reset-password",
            json!({ "token": token, "password": "short" }),
        )
        .await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::UNPROCESSABLE_ENTITY, "validation_failed")
    );

    let (status, _) = app
        .post(
            "/api/v1/auth/reset-password",
            json!({ "token": token, "password": "new-password" }),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // Token is single-use, old sessions are revoked, only the new password works.
    let (status, _) = app
        .post(
            "/api/v1/auth/reset-password",
            json!({ "token": token, "password": "newer-password" }),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = app
        .post(
            "/api/v1/auth/refresh",
            json!({ "refresh_token": login["refresh_token"] }),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = app
        .post(
            "/api/v1/auth/login",
            json!({ "identifier": "pwuser", "password": "old-password" }),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    app.login("pw@example.com", "new-password").await;
}

#[sqlx::test]
async fn email_links_use_the_web_url(pool: PgPool) {
    let app = TestApp::with(
        pool,
        &[
            ("CANDELA_CORS_ORIGINS", "https://lofismusk.github.io"),
            ("CANDELA_WEB_URL", "https://lofismusk.github.io/candela/"),
        ],
        AuthQuotas::unlimited(),
    );
    app.signed_up("web@example.com", "webuser", "a-long-password")
        .await;
    let verify = app.email("web@example.com", 1).await;
    assert!(
        verify
            .body
            .contains("https://lofismusk.github.io/candela/verify-email#token="),
        "{}",
        verify.body
    );

    let (status, _) = app
        .post(
            "/api/v1/auth/forgot-password",
            json!({ "email": "web@example.com" }),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let reset = app.email("web@example.com", 2).await;
    assert!(
        reset
            .body
            .contains("https://lofismusk.github.io/candela/reset-password#token="),
        "{}",
        reset.body
    );

    // Signing up again with the address: the "you already have an account" email.
    assert_eq!(
        app.register("web@example.com", "webuser2", "a-long-password")
            .await,
        StatusCode::ACCEPTED
    );
    let exists = app.email("web@example.com", 3).await;
    assert!(
        exists
            .body
            .contains("https://lofismusk.github.io/candela/forgot-password"),
        "{}",
        exists.body
    );
    assert!(!exists.body.contains("candela.test"), "{}", exists.body);
}

#[sqlx::test]
async fn reset_password_verifies_the_email(pool: PgPool) {
    let app = TestApp::new(pool);
    app.register("unv@example.com", "unv", "password-1").await;
    app.email("unv@example.com", 1).await;
    app.post(
        "/api/v1/auth/forgot-password",
        json!({ "email": "unv@example.com" }),
    )
    .await;
    let token = link_token(&app.email("unv@example.com", 2).await);
    let (status, _) = app
        .post(
            "/api/v1/auth/reset-password",
            json!({ "token": token, "password": "password-2" }),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    app.login("unv", "password-2").await;
}

#[sqlx::test]
async fn login_is_rate_limited(pool: PgPool) {
    let quotas = AuthQuotas {
        login_ip: Quota::new(2, Duration::from_secs(60)),
        ..AuthQuotas::unlimited()
    };
    let app = TestApp::with(pool, &[], quotas);
    let body = json!({ "identifier": "someone", "password": "password-1" });
    for _ in 0..2 {
        let (status, _) = app.post("/api/v1/auth/login", body.clone()).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let req = Request::post("/api/v1/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let (status, body, headers) = app.send(req).await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::TOO_MANY_REQUESTS, "rate_limited")
    );
    // Up to the full refill period, minus the time the two earlier requests took.
    let retry_after: u64 = headers[header::RETRY_AFTER]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((50..=60).contains(&retry_after), "{retry_after}");
    assert_eq!(headers[header::CONTENT_TYPE], "application/problem+json");
}

#[sqlx::test]
async fn openapi_and_healthz(pool: PgPool) {
    let app = TestApp::new(pool);
    let (status, doc) = app.get("/api/v1/openapi.json", None).await;
    assert_eq!(status, StatusCode::OK);
    for path in [
        "/healthz",
        "/api/v1/openapi.json",
        "/api/v1/auth/register",
        "/api/v1/auth/verify-email",
        "/api/v1/auth/resend-verification",
        "/api/v1/auth/login",
        "/api/v1/auth/refresh",
        "/api/v1/auth/logout",
        "/api/v1/auth/forgot-password",
        "/api/v1/auth/reset-password",
        "/api/v1/auth/me",
    ] {
        assert!(
            doc["paths"][path].is_object(),
            "{path} missing from OpenAPI"
        );
    }
    assert!(doc["components"]["securitySchemes"]["bearer"].is_object());

    let (status, health) = app.get("/healthz", None).await;
    assert_eq!(
        (status, health["status"].as_str()),
        (StatusCode::OK, Some("ok"))
    );
    // No CANDELA_COMMIT: the field is left out, as on servers before it existed.
    assert_eq!(
        health,
        json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION") })
    );
}

#[sqlx::test]
async fn healthz_reports_the_commit(pool: PgPool) {
    const SHA: &str = "b759b95d0c1f4a3e8d2b6c7f9a0e1d2c3b4a5f60";
    let with_commit = |value: &str| {
        let env = [("CANDELA_COMMIT", value)];
        TestApp::with(pool.clone(), &env, AuthQuotas::unlimited())
    };
    let (status, health) = with_commit(SHA).get("/healthz", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        health,
        json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION"), "commit": SHA })
    );

    // Not a hash: the server runs, the commit is unknown.
    let (status, health) = with_commit("main").get("/healthz", None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(health.get("commit").is_none(), "{health}");
}

// ---- Pending sign-ups (pre-registration takeover) ----

async fn login_status(app: &TestApp, identifier: &str, password: &str) -> (StatusCode, String) {
    let (status, body) = app
        .post(
            "/api/v1/auth/login",
            json!({ "identifier": identifier, "password": password }),
        )
        .await;
    (status, code(&body).to_owned())
}

async fn user_count(app: &TestApp) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&app.pool)
        .await
        .unwrap()
}

#[sqlx::test]
async fn stranger_signup_first_is_dropped_when_the_owner_verifies(pool: PgPool) {
    let app = TestApp::new(pool);
    // A stranger signs up first with the owner's address and a password of theirs.
    assert_eq!(
        app.register("owner@example.com", "mallory", "stranger-pw")
            .await,
        StatusCode::ACCEPTED
    );
    // The owner signs up later: a pending sign-up of their own, not a resend
    // of the stranger's link.
    assert_eq!(
        app.register("owner@example.com", "owner", "owner-password")
            .await,
        StatusCode::ACCEPTED
    );
    let strangers = app.email("owner@example.com", 1).await;
    let owners = app.email("owner@example.com", 2).await;
    assert!(strangers.body.starts_with("Hi mallory,"));
    assert!(owners.body.starts_with("Hi owner,"));
    assert_eq!(user_count(&app).await, 2);

    let (status, _) = app
        .post(
            "/api/v1/auth/verify-email",
            json!({ "token": link_token(&owners) }),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // The stranger's account, password and link are gone.
    assert_eq!(user_count(&app).await, 1);
    for identifier in ["mallory", "owner@example.com", "owner"] {
        assert_eq!(
            login_status(&app, identifier, "stranger-pw").await,
            (StatusCode::UNAUTHORIZED, "invalid_credentials".into()),
            "{identifier}"
        );
    }
    let (status, body) = app
        .post(
            "/api/v1/auth/verify-email",
            json!({ "token": link_token(&strangers) }),
        )
        .await;
    assert_eq!(
        (status, code(&body)),
        (StatusCode::UNAUTHORIZED, "invalid_token")
    );
    let tokens = app.login("owner@example.com", "owner-password").await;
    assert_eq!(tokens["user"]["username"], "owner");
    // The stranger's username is free again.
    assert_eq!(
        app.register("other@example.com", "mallory", "password-3")
            .await,
        StatusCode::ACCEPTED
    );
}

#[sqlx::test]
async fn owner_signup_first_survives_a_later_stranger(pool: PgPool) {
    let app = TestApp::new(pool);
    app.register("first@example.com", "owner", "owner-password")
        .await;
    app.register("first@example.com", "mallory", "stranger-pw")
        .await;
    let owners = link_token(&app.email("first@example.com", 1).await);
    let strangers = link_token(&app.email("first@example.com", 2).await);

    // Before verification each sign-up answers for its own password; by
    // email the newest pending sign-up is checked.
    assert_eq!(
        login_status(&app, "owner", "owner-password").await,
        (StatusCode::FORBIDDEN, "email_not_verified".into())
    );
    assert_eq!(
        login_status(&app, "first@example.com", "stranger-pw").await,
        (StatusCode::FORBIDDEN, "email_not_verified".into())
    );

    // The stranger's sign-up did not replace the owner's link.
    let (status, _) = app
        .post("/api/v1/auth/verify-email", json!({ "token": owners }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = app
        .post("/api/v1/auth/verify-email", json!({ "token": strangers }))
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        login_status(&app, "mallory", "stranger-pw").await.0,
        StatusCode::UNAUTHORIZED
    );
    app.login("first@example.com", "owner-password").await;

    // Once verified, the address takes no more pending sign-ups.
    app.register("first@example.com", "late", "password-3")
        .await;
    let notice = app.email("first@example.com", 3).await;
    assert!(notice.body.contains("already have one (username: owner)"));
    assert_eq!(user_count(&app).await, 1);
}

#[sqlx::test]
async fn resend_and_forgot_cover_every_pending_signup(pool: PgPool) {
    let app = TestApp::new(pool);
    app.register("both@example.com", "owner", "owner-password")
        .await;
    app.register("both@example.com", "mallory", "stranger-pw")
        .await;
    app.email("both@example.com", 2).await;

    // One fresh link per pending sign-up, each naming its username.
    let (status, _) = app
        .post(
            "/api/v1/auth/resend-verification",
            json!({ "email": "both@example.com" }),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let a = app.email("both@example.com", 3).await;
    let b = app.email("both@example.com", 4).await;
    let mut greetings = [a.body.lines().next(), b.body.lines().next()];
    greetings.sort_unstable();
    assert_eq!(greetings, [Some("Hi mallory,"), Some("Hi owner,")]);

    // Forgot-password before verifying: a reset link per pending sign-up.
    app.post(
        "/api/v1/auth/forgot-password",
        json!({ "email": "both@example.com" }),
    )
    .await;
    let resets = [
        app.email("both@example.com", 5).await,
        app.email("both@example.com", 6).await,
    ];
    let owners = resets
        .iter()
        .find(|e| e.body.starts_with("Hi owner,"))
        .unwrap();
    assert!(owners.body.contains("/reset-password#token="));
    let (status, _) = app
        .post(
            "/api/v1/auth/reset-password",
            json!({ "token": link_token(owners), "password": "brand-new-pw" }),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(user_count(&app).await, 1);
    app.login("both@example.com", "brand-new-pw").await;

    // Verified: forgot-password goes to the one account only.
    app.post(
        "/api/v1/auth/forgot-password",
        json!({ "email": "both@example.com" }),
    )
    .await;
    let last = app.email("both@example.com", 7).await;
    assert!(last.body.starts_with("Hi owner,"));
    assert_eq!(app.emails_to("both@example.com").await, 7);
}

#[sqlx::test]
async fn concurrent_verifications_of_one_address_leave_one_account(pool: PgPool) {
    let app = TestApp::new(pool);
    app.register("race@example.com", "one", "password-1").await;
    app.register("race@example.com", "two", "password-2").await;
    let first = link_token(&app.email("race@example.com", 1).await);
    let second = link_token(&app.email("race@example.com", 2).await);

    let (a, b) = tokio::join!(
        app.post("/api/v1/auth/verify-email", json!({ "token": first })),
        app.post("/api/v1/auth/verify-email", json!({ "token": second })),
    );
    let mut statuses = [a.0, b.0];
    statuses.sort_unstable();
    assert_eq!(
        statuses,
        [StatusCode::NO_CONTENT, StatusCode::UNAUTHORIZED],
        "{a:?} {b:?}"
    );
    let verified: Vec<String> =
        sqlx::query_scalar("SELECT username FROM users WHERE email_verified_at IS NOT NULL")
            .fetch_all(&app.pool)
            .await
            .unwrap();
    assert_eq!(verified.len(), 1);
    assert_eq!(user_count(&app).await, 1);
}
