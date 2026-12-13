//! Native-app passkey sign-in: the server-rendered page, the finish that
//! issues a one-time code, and the PKCE code exchange. Real PostgreSQL
//! (`DATABASE_URL`) and the shared software authenticator.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use base64::Engine as _;
use common::{TestApp, authenticator::Authenticator};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;

/// RFC 7636 appendix B.
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
const REDIRECT: &str = "candela://auth";
const STATE: &str = "st-4f1c";

fn pkce() -> Value {
    json!({
        "redirect_uri": REDIRECT,
        "state": STATE,
        "code_challenge": CHALLENGE,
        "code_challenge_method": "S256",
    })
}

fn page_url(query: &[(&str, &str)]) -> String {
    let mut url = url::Url::parse("https://candela.test/api/v1/auth/native/passkey").unwrap();
    url.query_pairs_mut().extend_pairs(query);
    format!("{}?{}", url.path(), url.query().unwrap_or_default())
}

fn valid_query() -> Vec<(&'static str, &'static str)> {
    vec![
        ("redirect_uri", REDIRECT),
        ("state", STATE),
        ("code_challenge", CHALLENGE),
        ("code_challenge_method", "S256"),
    ]
}

async fn get_page(app: &TestApp, path: &str) -> (StatusCode, axum::http::HeaderMap, String) {
    let req = Request::builder().uri(path).body(Body::empty()).unwrap();
    let (status, headers, bytes) = app.send(req).await;
    (status, headers, String::from_utf8(bytes.to_vec()).unwrap())
}

/// A verified account `name` with one passkey on `auth`.
async fn user_with_passkey(app: &TestApp, name: &str, auth: &mut Authenticator) -> String {
    let (user_id, token) = app.user(name).await;
    let (status, start) = app
        .post("/api/v1/auth/passkeys/register/options", &token, json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{start}");
    let credential = auth.create(&start["options"]);
    let (status, body) = app
        .post(
            "/api/v1/auth/passkeys/register",
            &token,
            json!({ "challenge_id": start["challenge_id"], "credential": credential }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    user_id.to_string()
}

/// Starts a passkey sign-in as the page does; returns (challenge id, credential).
async fn ceremony(
    app: &TestApp,
    auth: &mut Authenticator,
    identifier: Option<&str>,
) -> (Value, Value) {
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
    (start["challenge_id"].clone(), credential)
}

async fn finish(
    app: &TestApp,
    challenge_id: &Value,
    credential: &Value,
    pkce: Value,
) -> (StatusCode, Value) {
    let mut body = pkce;
    body["challenge_id"] = challenge_id.clone();
    body["credential"] = credential.clone();
    app.call(
        "POST",
        "/api/v1/auth/native/passkey/login",
        None,
        Some(body),
    )
    .await
}

/// Runs the page's sign-in and returns the code from the redirect.
async fn sign_in(app: &TestApp, auth: &mut Authenticator, identifier: Option<&str>) -> String {
    let (challenge_id, credential) = ceremony(app, auth, identifier).await;
    let (status, body) = finish(app, &challenge_id, &credential, pkce()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let redirect = url::Url::parse(body["redirect_url"].as_str().unwrap()).unwrap();
    assert_eq!(redirect.scheme(), "candela");
    assert_eq!(redirect.host_str(), Some("auth"));
    let params: Vec<(String, String)> = redirect.query_pairs().into_owned().collect();
    assert_eq!(params.len(), 2, "{redirect}");
    assert_eq!(params[1], ("state".into(), STATE.into()));
    assert_eq!(params[0].0, "code");
    params[0].1.clone()
}

async fn exchange(app: &TestApp, code: &str, verifier: &str) -> (StatusCode, Value) {
    app.call(
        "POST",
        "/api/v1/auth/native/token",
        None,
        Some(json!({ "code": code, "code_verifier": verifier })),
    )
    .await
}

fn sha256_b64(text: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(Sha256::digest(text.as_bytes()))
}

/// The content of the first `<tag>…</tag>` element in `html`.
fn element<'a>(html: &'a str, tag: &str) -> &'a str {
    let open = format!("<{tag}>");
    let start = html.find(&open).expect("element") + open.len();
    let end = html[start..].find(&format!("</{tag}>")).unwrap() + start;
    &html[start..end]
}

#[sqlx::test]
async fn page_renders_with_a_strict_csp(pool: PgPool) {
    let app = TestApp::new(pool);
    let (status, headers, html) = get_page(&app, &page_url(&valid_query())).await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert!(
        headers[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    let csp = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
    for directive in [
        "default-src 'none'",
        "connect-src 'self'",
        "base-uri 'none'",
        "form-action 'none'",
        "frame-ancestors 'none'",
    ] {
        assert!(csp.contains(directive), "{directive} missing in {csp}");
    }
    assert!(!csp.contains("unsafe"), "{csp}");
    // The hashes allow exactly the inline script and stylesheet served.
    let script = element(&html, "script");
    let style = element(&html, "style");
    assert!(script.contains("navigator.credentials"));
    assert!(
        csp.contains(&format!("script-src 'sha256-{}'", sha256_b64(script))),
        "{csp}"
    );
    assert!(
        csp.contains(&format!("style-src 'sha256-{}'", sha256_b64(style))),
        "{csp}"
    );
    assert_eq!(html.matches("<script").count(), 1, "no other scripts");
    assert!(!html.contains("src="), "no external assets");

    assert_eq!(headers[header::X_FRAME_OPTIONS], "DENY");
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(headers[header::REFERRER_POLICY], "no-referrer");
    assert!(html.contains(r#"data-redirect-uri="candela://auth""#));
    assert!(html.contains(&format!(r#"data-state="{STATE}""#)));
    assert!(html.contains(&format!(r#"data-code-challenge="{CHALLENGE}""#)));
    assert!(html.contains(r#"data-screen="signin""#));
    assert!(html.contains("candela.test"), "shows the server's host");

    let mut query = valid_query();
    query.push(("screen", "signup"));
    let (status, _, html) = get_page(&app, &page_url(&query)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains(r#"data-screen="signup""#));
}

#[sqlx::test]
async fn page_escapes_the_state(pool: PgPool) {
    let app = TestApp::new(pool);
    let mut query = valid_query();
    query[1] = ("state", r#""><img/onerror=x>"#);
    let (status, _, html) = get_page(&app, &page_url(&query)).await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert!(
        html.contains(r#"data-state="&quot;&gt;&lt;img/onerror=x&gt;""#),
        "{html}"
    );
    assert!(!html.contains("<img"));
}

#[sqlx::test]
async fn page_refuses_bad_requests_without_redirecting(pool: PgPool) {
    let app = TestApp::new(pool);
    let cases: Vec<(&str, &str)> = vec![
        ("redirect_uri", "https://evil.example/cb"),
        ("redirect_uri", "candela://auth/../evil"),
        ("code_challenge_method", "plain"),
        ("code_challenge", "too-short"),
        ("state", ""),
        ("screen", "admin"),
    ];
    for (key, value) in cases {
        let mut query = valid_query();
        query.retain(|(k, _)| *k != key);
        query.push((key, value));
        let (status, headers, html) = get_page(&app, &page_url(&query)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{key}={value}");
        assert!(headers.get(header::LOCATION).is_none());
        assert!(
            headers[header::CONTENT_SECURITY_POLICY]
                .to_str()
                .unwrap()
                .contains("frame-ancestors 'none'")
        );
        assert!(
            !html.contains("<script"),
            "{key}: error pages run no script"
        );
        assert!(
            !html.contains("evil"),
            "{key}: the rejected URI is not echoed"
        );
    }
    let (status, _, _) = get_page(&app, "/api/v1/auth/native/passkey").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[sqlx::test]
async fn sign_in_and_exchange(pool: PgPool) {
    let app = TestApp::new(pool);
    let mut auth = Authenticator::new();
    let user_id = user_with_passkey(&app, "alice", &mut auth).await;

    // By username, as typed on the page.
    let code = sign_in(&app, &mut auth, Some("Alice")).await;
    let (status, tokens) = exchange(&app, &code, VERIFIER).await;
    assert_eq!(status, StatusCode::OK, "{tokens}");
    assert_eq!(tokens["token_type"], "Bearer");
    assert_eq!(tokens["user"]["id"], user_id);
    let (status, me) = app
        .get("/api/v1/auth/me", tokens["access_token"].as_str().unwrap())
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["username"], "alice");
    // The refresh token is a normal one.
    let (status, _) = app
        .call(
            "POST",
            "/api/v1/auth/refresh",
            None,
            Some(json!({ "refresh_token": tokens["refresh_token"] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);

    // Usernameless.
    let code = sign_in(&app, &mut auth, None).await;
    let (status, tokens) = exchange(&app, &code, VERIFIER).await;
    assert_eq!(status, StatusCode::OK, "{tokens}");
    assert_eq!(tokens["user"]["id"], user_id);
}

#[sqlx::test]
async fn codes_are_single_use(pool: PgPool) {
    let app = TestApp::new(pool);
    let mut auth = Authenticator::new();
    user_with_passkey(&app, "bob", &mut auth).await;

    let code = sign_in(&app, &mut auth, None).await;
    let (status, _) = exchange(&app, &code, VERIFIER).await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = exchange(&app, &code, VERIFIER).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "invalid_grant");

    let (status, body) = exchange(&app, "not-a-code", VERIFIER).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "invalid_grant");
}

#[sqlx::test]
async fn wrong_verifier_uses_up_the_code(pool: PgPool) {
    let app = TestApp::new(pool);
    let mut auth = Authenticator::new();
    user_with_passkey(&app, "carol", &mut auth).await;

    let code = sign_in(&app, &mut auth, None).await;
    let wrong = format!("{}A", &VERIFIER[..VERIFIER.len() - 1]);
    let (status, body) = exchange(&app, &code, &wrong).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "invalid_grant");
    // An intercepted code cannot be retried with other guesses, nor used by its owner.
    let (status, body) = exchange(&app, &code, VERIFIER).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "invalid_grant");

    // A malformed verifier (the challenge itself, plain-style) fails the same way.
    let code = sign_in(&app, &mut auth, None).await;
    let (status, body) = exchange(&app, &code, CHALLENGE).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "invalid_grant");

    let sessions: i64 = sqlx::query_scalar("SELECT count(*) FROM sessions")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(sessions, 0, "no session was created");
}

#[sqlx::test]
async fn expired_codes_are_refused(pool: PgPool) {
    let app = TestApp::new(pool);
    let mut auth = Authenticator::new();
    user_with_passkey(&app, "dave", &mut auth).await;

    let code = sign_in(&app, &mut auth, None).await;
    app.state.native_codes.expire_all();
    let (status, body) = exchange(&app, &code, VERIFIER).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "invalid_grant");
}

#[sqlx::test]
async fn finish_refuses_bad_redirect_uri_and_pkce(pool: PgPool) {
    let app = TestApp::new(pool);
    let mut auth = Authenticator::new();
    user_with_passkey(&app, "erin", &mut auth).await;
    let (challenge_id, credential) = ceremony(&app, &mut auth, None).await;

    let mut evil = pkce();
    evil["redirect_uri"] = json!("https://evil.example/cb");
    let (status, body) = finish(&app, &challenge_id, &credential, evil).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["code"], "validation_failed");
    assert_eq!(body["errors"][0]["field"], "redirect_uri");

    let mut plain = pkce();
    plain["code_challenge_method"] = json!("plain");
    plain["code_challenge"] = json!(VERIFIER);
    let (status, body) = finish(&app, &challenge_id, &credential, plain).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["errors"][0]["field"], "code_challenge_method");

    // Rejected parameters are checked before the ceremony, so it is still usable.
    let (status, body) = finish(&app, &challenge_id, &credential, pkce()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // ...and single-use as always.
    let (status, body) = finish(&app, &challenge_id, &credential, pkce()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["code"], "challenge_expired");
}

#[sqlx::test]
async fn failed_passkey_issues_no_code(pool: PgPool) {
    let app = TestApp::new(pool);
    let mut auth = Authenticator::new();
    user_with_passkey(&app, "frank", &mut auth).await;
    let (challenge_id, mut credential) = ceremony(&app, &mut auth, None).await;
    credential["response"]["signature"] = json!("AAAA");
    let (status, body) = finish(&app, &challenge_id, &credential, pkce()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
    assert_eq!(body["code"], "invalid_credentials");
    assert!(body.get("redirect_url").is_none());
}

#[sqlx::test]
async fn redirect_uris_come_from_the_configuration(pool: PgPool) {
    const LOOPBACK: &str = "http://127.0.0.1:47123/callback";
    let app = TestApp::with_env(pool, &[("CANDELA_NATIVE_REDIRECT_URIS", LOOPBACK)]);
    let mut auth = Authenticator::new();
    user_with_passkey(&app, "grace", &mut auth).await;

    let mut query = valid_query();
    query[0] = ("redirect_uri", LOOPBACK);
    let (status, _, _) = get_page(&app, &page_url(&query)).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = get_page(&app, &page_url(&valid_query())).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "the default is replaced");

    let (challenge_id, credential) = ceremony(&app, &mut auth, None).await;
    let mut params = pkce();
    params["redirect_uri"] = json!(LOOPBACK);
    let (status, body) = finish(&app, &challenge_id, &credential, params).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let redirect = body["redirect_url"].as_str().unwrap();
    assert!(
        redirect.starts_with(&format!("{LOOPBACK}?code=")),
        "{redirect}"
    );
    assert!(redirect.ends_with(&format!("&state={STATE}")), "{redirect}");
}
