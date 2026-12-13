//! Passkey integration tests: real PostgreSQL (`DATABASE_URL`) and
//! webauthn-authenticator-rs's software authenticator (`SoftPasskey`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use axum::http::StatusCode;
use candela_server::email::{Email, Mailer};
use common::TestApp;
use serde_json::{Value, json};
use sqlx::PgPool;
use url::Url;
use webauthn_authenticator_rs::{WebauthnAuthenticator, softpasskey::SoftPasskey};
use webauthn_rs::prelude::{CreationChallengeResponse, RequestChallengeResponse};

const ORIGIN: &str = "https://candela.test";

/// A software authenticator that behaves like a platform passkey provider.
///
/// `SoftPasskey` cannot store discoverable credentials, so this wrapper does
/// what the browser and the provider would: it remembers the user handle of
/// each credential it created, offers its own credentials whatever
/// `allowCredentials` says, and returns the user handle with the assertion.
struct Authenticator {
    soft: SoftPasskey,
    /// (credential id, user handle)
    creds: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Authenticator {
    fn new() -> Self {
        Self {
            soft: SoftPasskey::new(true),
            creds: Vec::new(),
        }
    }

    /// Answers `navigator.credentials.create()`; returns the credential JSON.
    fn create(&mut self, options: &Value) -> Value {
        let ccr: CreationChallengeResponse = serde_json::from_value(options.clone()).unwrap();
        let user_handle = ccr.public_key.user.id.to_vec();
        let reg = self
            .soft
            .do_registration(Url::parse(ORIGIN).unwrap(), ccr)
            .unwrap();
        self.creds.push((reg.raw_id.to_vec(), user_handle));
        serde_json::to_value(reg).unwrap()
    }

    /// Answers `navigator.credentials.get()` with this authenticator's credentials.
    fn get(&mut self, options: &Value) -> Value {
        let mut options = options.clone();
        options["publicKey"]["allowCredentials"] = Value::Array(
            self.creds
                .iter()
                .map(|(id, _)| json!({ "type": "public-key", "id": b64(id) }))
                .collect(),
        );
        let rcr: RequestChallengeResponse = serde_json::from_value(options).unwrap();
        let mut cred = self
            .soft
            .do_authentication(Url::parse(ORIGIN).unwrap(), rcr)
            .unwrap();
        let handle = self
            .creds
            .iter()
            .find(|(id, _)| id[..] == cred.raw_id[..])
            .map(|(_, h)| h.clone())
            .unwrap();
        cred.response.user_handle = Some(handle);
        serde_json::to_value(cred).unwrap()
    }
}

fn b64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Adds a passkey to the signed-in account; returns the created passkey.
async fn add_passkey(app: &TestApp, token: &str, auth: &mut Authenticator, name: &str) -> Value {
    let (status, start) = app
        .post("/api/v1/auth/passkeys/register/options", token, json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{start}");
    let credential = auth.create(&start["options"]);
    let (status, body) = app
        .post(
            "/api/v1/auth/passkeys/register",
            token,
            json!({ "challenge_id": start["challenge_id"], "name": name, "credential": credential }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body
}

/// Runs a passkey sign-in; returns the finish response.
async fn login(
    app: &TestApp,
    auth: &mut Authenticator,
    identifier: Option<&str>,
) -> (StatusCode, Value) {
    let body = identifier.map_or_else(|| json!({}), |i| json!({ "identifier": i }));
    let (status, start) = app
        .call(
            "POST",
            "/api/v1/auth/passkeys/login/options",
            None,
            Some(body),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{start}");
    let credential = auth.get(&start["options"]);
    finish_login(app, &start["challenge_id"], credential).await
}

async fn finish_login(
    app: &TestApp,
    challenge_id: &Value,
    credential: Value,
) -> (StatusCode, Value) {
    app.call(
        "POST",
        "/api/v1/auth/passkeys/login",
        None,
        Some(json!({ "challenge_id": challenge_id, "credential": credential })),
    )
    .await
}

/// Waits for the `n`-th (1-based) email to `to` (emails go out in the background).
async fn email(app: &TestApp, to: &str, n: usize) -> Email {
    let Mailer::Capture(outbox) = &app.state.mailer else {
        panic!("tests capture emails");
    };
    for _ in 0..200 {
        let found = outbox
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

fn link_token(email: &Email) -> String {
    let start = email.body.find("#token=").expect("link with token") + "#token=".len();
    email.body[start..]
        .split_whitespace()
        .next()
        .unwrap()
        .to_owned()
}

async fn signup(
    app: &TestApp,
    auth: &mut Authenticator,
    email: &str,
    username: &str,
) -> StatusCode {
    let (status, start) = app
        .call(
            "POST",
            "/api/v1/auth/passkeys/signup/options",
            None,
            Some(json!({ "email": email, "username": username })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{start}");
    let credential = auth.create(&start["options"]);
    let (status, body) = app
        .call(
            "POST",
            "/api/v1/auth/passkeys/signup",
            None,
            Some(json!({ "challenge_id": start["challenge_id"], "credential": credential })),
        )
        .await;
    assert!(
        status.is_client_error() || status == StatusCode::ACCEPTED,
        "{body}"
    );
    status
}

#[sqlx::test]
async fn add_list_rename_and_sign_in_by_username(pool: PgPool) {
    let app = TestApp::new(pool);
    let (user_id, token) = app.user("alice").await;
    let mut auth = Authenticator::new();

    let (status, start) = app
        .post("/api/v1/auth/passkeys/register/options", &token, json!({}))
        .await;
    assert_eq!(status, StatusCode::OK);
    let pk = &start["options"]["publicKey"];
    assert_eq!(pk["rp"]["id"], "candela.test");
    assert_eq!(pk["user"]["name"], "alice");
    assert_eq!(pk["authenticatorSelection"]["residentKey"], "preferred");
    assert_eq!(pk["authenticatorSelection"]["userVerification"], "required");

    let created = add_passkey(&app, &token, &mut auth, "Laptop").await;
    assert_eq!(created["name"], "Laptop");
    assert!(created["last_used_at"].is_null());

    let (_, list) = app.get("/api/v1/auth/passkeys", &token).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    let id = list[0]["id"].as_str().unwrap().to_owned();

    let (status, renamed) = app
        .call(
            "PATCH",
            &format!("/api/v1/auth/passkeys/{id}"),
            Some(&token),
            Some(json!({ "name": "Work laptop" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(renamed["name"], "Work laptop");
    let (status, _) = app
        .call(
            "PATCH",
            &format!("/api/v1/auth/passkeys/{id}"),
            Some(&token),
            Some(json!({ "name": "" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // By username: the options list the account's credential.
    let (_, start) = app
        .call(
            "POST",
            "/api/v1/auth/passkeys/login/options",
            None,
            Some(json!({ "identifier": "ALICE" })),
        )
        .await;
    let allowed = start["options"]["publicKey"]["allowCredentials"]
        .as_array()
        .unwrap();
    assert_eq!(allowed.len(), 1);
    assert_eq!(allowed[0]["id"], b64(&auth.creds[0].0));
    assert!(start["options"].get("mediation").is_none());
    let credential = auth.get(&start["options"]);
    let (status, tokens) = finish_login(&app, &start["challenge_id"], credential).await;
    assert_eq!(status, StatusCode::OK, "{tokens}");
    assert_eq!(tokens["token_type"], "Bearer");
    assert_eq!(tokens["user"]["id"], user_id.to_string());
    let (status, me) = app
        .get("/api/v1/auth/me", tokens["access_token"].as_str().unwrap())
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["has_password"], true);

    // The refresh token works like one from password login.
    let (status, _) = app
        .call(
            "POST",
            "/api/v1/auth/refresh",
            None,
            Some(json!({ "refresh_token": tokens["refresh_token"] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // By email.
    let (status, _) = login(&app, &mut auth, Some("alice@example.com")).await;
    assert_eq!(status, StatusCode::OK);

    let (_, list) = app.get("/api/v1/auth/passkeys", &token).await;
    assert!(list[0]["last_used_at"].is_i64());

    // A second registration of the same authenticator is excluded.
    let (_, start) = app
        .post("/api/v1/auth/passkeys/register/options", &token, json!({}))
        .await;
    assert_eq!(
        start["options"]["publicKey"]["excludeCredentials"][0]["id"],
        b64(&auth.creds[0].0)
    );

    // Another user cannot see, rename or delete it.
    let (_, bob) = app.user("bob").await;
    let (_, list) = app.get("/api/v1/auth/passkeys", &bob).await;
    assert_eq!(list, json!([]));
    let (status, _) = app
        .call(
            "DELETE",
            &format!("/api/v1/auth/passkeys/{id}"),
            Some(&bob),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Alice has a password, so she may delete her only passkey.
    let (status, _) = app
        .call(
            "DELETE",
            &format!("/api/v1/auth/passkeys/{id}"),
            Some(&token),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = login(&app, &mut auth, Some("alice")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["code"], "invalid_credentials");
}

#[sqlx::test]
async fn usernameless_sign_in(pool: PgPool) {
    let app = TestApp::new(pool);
    let (user_id, token) = app.user("carol").await;
    let mut auth = Authenticator::new();
    add_passkey(&app, &token, &mut auth, "Phone").await;

    let (status, start) = app
        .call(
            "POST",
            "/api/v1/auth/passkeys/login/options",
            None,
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(start["options"]["mediation"], "conditional");
    assert_eq!(start["options"]["publicKey"]["allowCredentials"], json!([]));
    let credential = auth.get(&start["options"]);

    // A user handle that does not own the credential is refused.
    let mut forged = credential.clone();
    forged["response"]["userHandle"] = json!(b64(uuid::Uuid::new_v4().as_bytes()));
    let (status, _) = finish_login(&app, &start["challenge_id"], forged).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // That attempt used up the challenge.
    let (status, body) = finish_login(&app, &start["challenge_id"], credential).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "challenge_expired");

    let (status, tokens) = login(&app, &mut auth, None).await;
    assert_eq!(status, StatusCode::OK, "{tokens}");
    assert_eq!(tokens["user"]["id"], user_id.to_string());
}

#[sqlx::test]
async fn passwordless_signup_and_last_passkey(pool: PgPool) {
    let app = TestApp::new(pool);
    let mut auth = Authenticator::new();
    let status = signup(&app, &mut auth, "Dave@Example.com", "dave").await;
    assert_eq!(status, StatusCode::ACCEPTED);

    // Unverified: the passkey is checked, then sign-in is refused.
    let (status, body) = login(&app, &mut auth, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["code"], "email_not_verified");
    // There is no password to guess.
    let (status, _) = app
        .call(
            "POST",
            "/api/v1/auth/login",
            None,
            Some(json!({ "identifier": "dave", "password": "" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let token = link_token(&email(&app, "dave@example.com", 1).await);
    let (status, _) = app
        .call(
            "POST",
            "/api/v1/auth/verify-email",
            None,
            Some(json!({ "token": token })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let (status, tokens) = login(&app, &mut auth, Some("dave")).await;
    assert_eq!(status, StatusCode::OK, "{tokens}");
    let access = tokens["access_token"].as_str().unwrap().to_owned();
    assert_eq!(tokens["user"]["has_password"], false);
    assert_eq!(tokens["user"]["email"], "dave@example.com");

    // The only passkey of a passwordless account cannot be deleted.
    let (_, list) = app.get("/api/v1/auth/passkeys", &access).await;
    let first = list[0]["id"].as_str().unwrap().to_owned();
    assert_eq!(list[0]["name"], "Passkey");
    let (status, body) = app
        .call(
            "DELETE",
            &format!("/api/v1/auth/passkeys/{first}"),
            Some(&access),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "last_credential");

    // With a second passkey the first can go, then the second is the last.
    let mut other = Authenticator::new();
    let second = add_passkey(&app, &access, &mut other, "Security key").await;
    let (status, _) = app
        .call(
            "DELETE",
            &format!("/api/v1/auth/passkeys/{first}"),
            Some(&access),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let second = second["id"].as_str().unwrap();
    let (status, _) = app
        .call(
            "DELETE",
            &format!("/api/v1/auth/passkeys/{second}"),
            Some(&access),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Setting a password through the reset email makes it deletable.
    let (status, _) = app
        .call(
            "POST",
            "/api/v1/auth/forgot-password",
            None,
            Some(json!({ "email": "dave@example.com" })),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let reset = link_token(&email(&app, "dave@example.com", 2).await);
    let (status, _) = app
        .call(
            "POST",
            "/api/v1/auth/reset-password",
            None,
            Some(json!({ "token": reset, "password": "a new password" })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, tokens) = app
        .call(
            "POST",
            "/api/v1/auth/login",
            None,
            Some(json!({ "identifier": "dave", "password": "a new password" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(tokens["user"]["has_password"], true);
    let access = tokens["access_token"].as_str().unwrap();
    let (status, _) = app
        .call(
            "DELETE",
            &format!("/api/v1/auth/passkeys/{second}"),
            Some(access),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[sqlx::test]
async fn signup_is_enumeration_safe(pool: PgPool) {
    let app = TestApp::new(pool);
    app.user("erin").await;

    // Taken username: reported before any passkey is created.
    let (status, body) = app
        .call(
            "POST",
            "/api/v1/auth/passkeys/signup/options",
            None,
            Some(json!({ "email": "new@example.com", "username": "ERIN" })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "username_taken");
    let (status, body) = app
        .call(
            "POST",
            "/api/v1/auth/passkeys/signup/options",
            None,
            Some(json!({ "email": "nope", "username": "x" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");

    // Existing email: same answer, the owner gets a notice, nothing is stored.
    let mut auth = Authenticator::new();
    let status = signup(&app, &mut auth, "erin@example.com", "erin2").await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let notice = email(&app, "erin@example.com", 1).await;
    assert!(notice.subject.contains("sign-up attempt"));
    let users: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(users, 1);
    let passkeys: i64 = sqlx::query_scalar("SELECT count(*) FROM passkeys")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(passkeys, 0);
}

#[sqlx::test]
async fn unknown_accounts_get_decoy_credentials(pool: PgPool) {
    let app = TestApp::new(pool);
    let options = |identifier: &'static str| {
        let app = &app;
        async move {
            let (status, start) = app
                .call(
                    "POST",
                    "/api/v1/auth/passkeys/login/options",
                    None,
                    Some(json!({ "identifier": identifier })),
                )
                .await;
            assert_eq!(status, StatusCode::OK);
            start
        }
    };
    let a = options("ghost@example.com").await;
    let b = options("Ghost@example.com").await;
    let c = options("someone-else@example.com").await;
    let ids = |v: &Value| v["options"]["publicKey"]["allowCredentials"].clone();
    assert_eq!(ids(&a).as_array().unwrap().len(), 1);
    assert_eq!(ids(&a), ids(&b), "decoys are stable");
    assert_ne!(ids(&a), ids(&c));
    assert!(a["options"].get("mediation").is_none());

    // A real credential of another account cannot finish a decoy ceremony.
    let (_, token) = app.user("frank").await;
    let mut auth = Authenticator::new();
    add_passkey(&app, &token, &mut auth, "Key").await;
    let credential = auth.get(&a["options"]);
    let (status, body) = finish_login(&app, &a["challenge_id"], credential).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["code"], "invalid_credentials");

    // An account without passkeys looks the same.
    let d = options("frank@example.com").await;
    assert_eq!(ids(&d).as_array().unwrap().len(), 1);
}

#[sqlx::test]
async fn ceremonies_are_bound_and_single_use(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;
    let mut auth = Authenticator::new();

    // Alice's registration challenge cannot be finished by Bob.
    let (_, start) = app
        .post("/api/v1/auth/passkeys/register/options", &alice, json!({}))
        .await;
    let credential = auth.create(&start["options"]);
    let body = json!({ "challenge_id": start["challenge_id"], "credential": credential });
    let (status, res) = app
        .post("/api/v1/auth/passkeys/register", &bob, body.clone())
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(res["code"], "challenge_expired");
    // …and the attempt consumed it.
    let (status, _) = app
        .post("/api/v1/auth/passkeys/register", &alice, body)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // A response to a different challenge is rejected.
    let (_, first) = app
        .post("/api/v1/auth/passkeys/register/options", &alice, json!({}))
        .await;
    let (_, second) = app
        .post("/api/v1/auth/passkeys/register/options", &alice, json!({}))
        .await;
    let credential = auth.create(&first["options"]);
    let (status, res) = app
        .post(
            "/api/v1/auth/passkeys/register",
            &alice,
            json!({ "challenge_id": second["challenge_id"], "credential": credential }),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(res["code"], "passkey_rejected");

    // Signed out: registration needs an access token.
    let (status, _) = app
        .call(
            "POST",
            "/api/v1/auth/passkeys/register/options",
            None,
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test]
async fn counter_regression_is_refused(pool: PgPool) {
    let app = TestApp::new(pool);
    let (_, token) = app.user("grace").await;
    let mut auth = Authenticator::new();
    add_passkey(&app, &token, &mut auth, "Key").await;
    let (status, _) = login(&app, &mut auth, Some("grace")).await;
    assert_eq!(status, StatusCode::OK);

    // Pretend the server has seen a much higher counter: the authenticator's
    // next signature looks like it comes from a clone.
    sqlx::query("UPDATE passkeys SET passkey = jsonb_set(passkey, '{cred,counter}', '1000000')")
        .execute(&app.pool)
        .await
        .unwrap();
    let (status, body) = login(&app, &mut auth, Some("grace")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["code"], "invalid_credentials");
}

#[sqlx::test]
async fn passkeys_need_a_domain(pool: PgPool) {
    let app = TestApp::with_env(pool, &[("CANDELA_PUBLIC_URL", "http://192.168.1.20:8080")]);
    let (status, body) = app
        .call(
            "POST",
            "/api/v1/auth/passkeys/login/options",
            None,
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["code"], "passkeys_unavailable");
}
