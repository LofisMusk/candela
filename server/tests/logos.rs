//! `GET /api/v1/logos` through the real router, with a wiremock logo service.
//! The service itself is tested without a database in `src/logos/tests.rs`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::{
    body::{Body, Bytes},
    http::{HeaderMap, Request, StatusCode, header},
};
use common::TestApp;
use serde_json::json;
use sqlx::PgPool;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const KEY: &str = "sk_test_0123456789";
const BTC: &str = "/api/v1/logos?symbol=BINANCE:BTCUSDT";
const SVG: &str = r##"var X = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect width="24" height="24" fill="#f7931a"/></svg>\n'

export { X as default }"##;

/// Both services on one fake server: BTC is a coin, AAPL a company.
async fn services() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/tokens/background/BTC.svg.js"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(SVG, "application/javascript"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v2/brands/logo"))
        .and(query_param("ticker", "AAPL"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({ "data": { "url": format!("{}/assets/aapl?sig=s", server.uri()) } }),
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/assets/aapl"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes([0xFF, 0xD8, 0xFF, 0xE0, 1, 2]))
        .mount(&server)
        .await;
    server
}

fn app(pool: PgPool, env: &[(&str, &str)], services: &MockServer) -> TestApp {
    let base: url::Url = services.uri().parse().unwrap();
    TestApp::with_config(pool, env, |config| {
        if let Some(logos) = &mut config.logos {
            logos.web3icons_url = base.clone();
            logos.logo_dev_url = base.clone();
            logos.logo_dev_images_url = base;
        }
    })
}

async fn get(
    app: &TestApp,
    path: &str,
    token: Option<&str>,
    etag: Option<&str>,
) -> (StatusCode, HeaderMap, Bytes) {
    let mut req = Request::get(path);
    if let Some(t) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    if let Some(e) = etag {
        req = req.header(header::IF_NONE_MATCH, e);
    }
    app.send(req.body(Body::empty()).unwrap()).await
}

#[sqlx::test]
async fn logos_are_for_signed_in_users(pool: PgPool) {
    let services = services().await;
    let app = app(pool, &[], &services);
    let (status, headers, _) = get(&app, BTC, None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(headers[header::CONTENT_TYPE], "application/problem+json");
    assert!(services.received_requests().await.unwrap().is_empty());

    let (_, token) = app.user("alice").await;
    let (status, headers, body) = get(&app, BTC, Some(&token), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert!(body.starts_with(b"\x89PNG"));

    // Another user, another pair: the same image, from the cache.
    let (_, other) = app.user("bob").await;
    let etag = headers[header::ETAG].to_str().unwrap();
    let pair = "/api/v1/logos?symbol=COINBASE:BTC-USD";
    let (status, _, body) = get(&app, pair, Some(&other), Some(etag)).await;
    assert_eq!((status, body.len()), (StatusCode::NOT_MODIFIED, 0));
    assert_eq!(services.received_requests().await.unwrap().len(), 1);
}

#[sqlx::test]
async fn company_logos_need_the_key_and_never_show_it(pool: PgPool) {
    let services = services().await;
    let app = app(pool, &[("CANDELA_LOGO_DEV_SECRET_KEY", KEY)], &services);
    let (_, token) = app.user("alice").await;
    let aapl = "/api/v1/logos?symbol=NASDAQ:AAPL";
    let free = format!("{aapl}&free_only=true");
    let (status, _, _) = get(&app, &free, Some(&token), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(services.received_requests().await.unwrap().is_empty());

    let (status, headers, body) = get(&app, aapl, Some(&token), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "image/jpeg");
    let shown = format!("{headers:?} {}", String::from_utf8_lossy(&body));
    assert!(!shown.contains(KEY) && !shown.contains("sig="));
    let (status, _, _) = get(&app, &free, Some(&token), None).await;
    assert_eq!(status, StatusCode::OK, "bought once, free for everyone");
}

#[sqlx::test]
async fn bad_symbols_are_refused(pool: PgPool) {
    let services = services().await;
    let app = app(pool, &[], &services);
    let (_, token) = app.user("alice").await;
    let long = format!("BINANCE:{}", "A".repeat(200));
    for symbol in ["BTCUSDT", ":X", "https://example.com/x.png", &long] {
        let path = format!("/api/v1/logos?symbol={symbol}");
        let (status, _, body) = get(&app, &path, Some(&token), None).await;
        let known = status == StatusCode::NO_CONTENT;
        assert!(
            known || status == StatusCode::UNPROCESSABLE_ENTITY,
            "{symbol}"
        );
        assert_eq!(known, body.is_empty());
    }
    let (status, _, _) = get(&app, "/api/v1/logos", Some(&token), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(services.received_requests().await.unwrap().is_empty());
}

#[sqlx::test]
async fn servers_without_logos_answer_with_nothing(pool: PgPool) {
    let services = services().await;
    let off = app(pool.clone(), &[("CANDELA_LOGOS", "false")], &services);
    let (_, token) = off.user("alice").await;
    let (status, _, body) = get(&off, BTC, Some(&token), None).await;
    assert_eq!((status, body.len()), (StatusCode::NO_CONTENT, 0));
    assert!(!off.data_dir.0.join("logos").exists());
    assert!(services.received_requests().await.unwrap().is_empty());

    // Switched on but offline (the harness default).
    let offline = TestApp::new(pool);
    let (status, headers, _) = get(&offline, BTC, Some(&token), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
}

#[sqlx::test]
async fn stocks_are_named_at_elbstream_unless_switched_off(pool: PgPool) {
    let services = services().await;
    let on = app(pool.clone(), &[], &services);
    let (_, token) = on.user("alice").await;
    let aapl = "/api/v1/logos?symbol=NASDAQ:AAPL";
    let (status, headers, body) = get(&on, aapl, Some(&token), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "application/json");
    assert_eq!(headers[header::CACHE_CONTROL], "private, max-age=3600");
    let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        body,
        json!({
            "url": "https://api.elbstream.com/logos/symbol/AAPL?exchange=NASDAQ&format=webp&size=128",
            "source": "elbstream",
        })
    );
    // A provider's ticker needs the exchange it is listed on.
    let san = "/api/v1/logos?symbol=YAHOO:SAN";
    let (status, _, _) = get(&on, san, Some(&token), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, _, body) = get(&on, &format!("{san}&exchange=NYQ"), Some(&token), None).await;
    assert!(String::from_utf8_lossy(&body).contains("/symbol/SAN?exchange=NYSE&"));

    for switch in ["CANDELA_ELBSTREAM_LOGOS", "CANDELA_LOGOS"] {
        let off = app(pool.clone(), &[(switch, "false")], &services);
        let (status, _, body) = get(&off, aapl, Some(&token), None).await;
        assert_eq!(
            (status, body.len()),
            (StatusCode::NO_CONTENT, 0),
            "{switch}"
        );
    }
    assert!(services.received_requests().await.unwrap().is_empty());
}
