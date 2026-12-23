//! `GET /api/v1/calendar` and Finnhub keys through the real router, with fake
//! sources. Formats and caches are tested in `src/calendar/tests.rs`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use common::TestApp;
use serde_json::{Value, json};
use sqlx::PgPool;
use wiremock::matchers::{header as has_header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const WEEK: &str = "/api/v1/calendar?from=2027-01-11&to=2027-01-17";
const EARNINGS: &str = "/api/v1/calendar?from=2027-01-25&to=2027-01-31&kinds=earnings";
const KEYS: &str = "/api/v1/providers/FINNHUB/credentials";
const ALICE_KEY: &str = "alice-key-0123456789";
const BOB_KEY: &str = "bob-key-0123456789ab";

/// BEA answers, the Fed and Eurostat do not; Finnhub knows two keys, each with
/// a company of its own.
async fn sources() -> MockServer {
    let server = MockServer::start().await;
    let bea =
        json!({ "Gross Domestic Product": { "release_dates": ["2027-01-14T13:30:00+00:00"] } });
    Mock::given(path("/bea"))
        .respond_with(ResponseTemplate::new(200).set_body_json(bea))
        .mount(&server)
        .await;
    for (key, symbol) in [(ALICE_KEY, "AAPL"), (BOB_KEY, "MSFT")] {
        let row = json!({ "symbol": symbol, "date": "2027-01-28", "hour": "amc", "year": 2027,
            "quarter": 1, "epsEstimate": 2.71, "epsActual": null });
        Mock::given(method("GET"))
            .and(path("/finnhub/calendar/earnings"))
            .and(has_header("x-finnhub-token", key))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "earningsCalendar": [row] })),
            )
            .mount(&server)
            .await;
    }
    Mock::given(path("/finnhub/calendar/earnings"))
        .respond_with(ResponseTemplate::new(401))
        .with_priority(9)
        .mount(&server)
        .await;
    server
}

fn app(pool: PgPool, env: &[(&str, &str)], sources: &MockServer) -> TestApp {
    let base: url::Url = sources.uri().parse().unwrap();
    TestApp::with_config(pool, env, |config| {
        config.calendar.fed_url = base.join("fed").unwrap();
        config.calendar.bea_url = base.join("bea").unwrap();
        config.calendar.eurostat_url = base.join("eurostat").unwrap();
        config.calendar.finnhub_url = base.join("finnhub/").unwrap();
    })
}

async fn get(app: &TestApp, path: &str, token: &str) -> Value {
    let (status, body) = app.call("GET", path, Some(token), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

async fn save(app: &TestApp, token: &str, body: Value) -> (StatusCode, Value) {
    app.call("PUT", KEYS, Some(token), Some(body)).await
}

fn symbols(body: &Value) -> Vec<&str> {
    let items = body["earnings"]["items"].as_array().unwrap();
    items
        .iter()
        .map(|i| i["symbol"].as_str().unwrap())
        .collect()
}

#[sqlx::test]
async fn the_calendar_names_missing_sources(pool: PgPool) {
    let sources = sources().await;
    let app = app(pool, &[], &sources);
    let (status, _) = app.call("GET", WEEK, None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(sources.received_requests().await.unwrap().is_empty());

    let (_, token) = app.user("alice").await;
    let request = Request::get("/api/v1/calendar?from=2027-01-11&to=2027-01-11")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let (_, headers, _) = app.send(request).await;
    assert_eq!(headers[header::CACHE_CONTROL], "private, no-store");
    let body = get(&app, WEEK, &token).await;
    let ids: Vec<_> = body["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"bls:cpi:2027-01-13"), "{ids:?}");
    assert!(ids.contains(&"bea:gdp:2027-01-14"), "{ids:?}");
    let state = |id: &str| {
        let all = body["sources"].as_array().unwrap();
        all.iter().find(|s| s["id"] == id).unwrap().clone()
    };
    assert_eq!(state("bea")["state"], "ok");
    assert_eq!(state("fed")["state"], "unavailable");
    assert!(state("fed")["failing_since"].is_i64());
    assert_eq!(state("bls")["name"], "U.S. Bureau of Labor Statistics");
    assert_eq!(body["earnings"]["state"], "no_key");
    // Nothing went to Finnhub without a key.
    assert_eq!(sources.received_requests().await.unwrap().len(), 3);

    for query in [
        "from=2027-01-01&to=2027-06-01",
        "from=2027-01-01&to=2026-12-01",
        "from=monday&to=2027-01-01",
        "from=2027-01-01&to=2027-01-02&kinds=dividends",
    ] {
        let path = format!("/api/v1/calendar?{query}");
        let (status, body) = app.call("GET", &path, Some(&token), None).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{query}: {body}");
    }
}

#[sqlx::test]
async fn finnhub_keys_are_checked_and_earnings_stay_private(pool: PgPool) {
    let sources = sources().await;
    let app = app(pool, &[], &sources);
    let (_, alice) = app.user("alice").await;
    let (_, bob) = app.user("bob").await;

    // Refused by Finnhub, or by us: not stored.
    let (status, body) = save(&app, &alice, json!({ "secret": "wrong-key-0123456789" })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["errors"][0]["field"], "secret");
    assert!(!body.to_string().contains("wrong-key"));
    let pair = json!({ "key_id": "x", "secret": ALICE_KEY });
    let (status, _) = save(&app, &alice, pair).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        get(&app, EARNINGS, &alice).await["earnings"]["state"],
        "no_key"
    );

    let (status, saved) = save(&app, &alice, json!({ "secret": ALICE_KEY })).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["key_hint"], "…6789");
    let (status, _) = save(&app, &bob, json!({ "secret": BOB_KEY })).await;
    assert_eq!(status, StatusCode::OK);

    // Each sees what their own key fetched.
    let body = get(&app, EARNINGS, &alice).await;
    assert_eq!(body["earnings"]["state"], "ok");
    assert_eq!(symbols(&body), ["AAPL"]);
    assert_eq!(body["sources"], json!([]));
    assert!(!body.to_string().contains(ALICE_KEY));
    assert_eq!(symbols(&get(&app, EARNINGS, &bob).await), ["MSFT"]);

    // Listed like the others, masked, and no source of prices.
    let list = get(&app, "/api/v1/providers", &alice).await;
    let entry = list
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "FINNHUB");
    let entry = entry.unwrap();
    assert_eq!(entry["purpose"], "earnings");
    assert_eq!(entry["key_kind"], "single");
    assert_eq!(entry["credentials"]["key_hint"], "…6789");
    assert!(!list.to_string().contains(ALICE_KEY));
    let search = "/api/v1/symbols?q=AAPL&provider=FINNHUB";
    let (status, _) = app.call("GET", search, Some(&alice), None).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Removing the key removes its data at once.
    let (status, _) = app.call("DELETE", KEYS, Some(&alice), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let body = get(&app, EARNINGS, &alice).await;
    assert_eq!(body["earnings"]["state"], "no_key");
    assert!(symbols(&body).is_empty());
    assert_eq!(symbols(&get(&app, EARNINGS, &bob).await), ["MSFT"]);
}

#[sqlx::test]
async fn keys_are_not_stored_unchecked(pool: PgPool) {
    // Finnhub is unreachable: `TestApp` points it at a closed port.
    let app = TestApp::with_env(pool, &[("CANDELA_CALENDAR_SOURCES", "false")]);
    let (_, token) = app.user("alice").await;
    let (status, body) = save(&app, &token, json!({ "secret": ALICE_KEY })).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{body}");
    assert_eq!(body["code"], "provider_error");
    let (status, _) = app.call("GET", KEYS, Some(&token), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let body = get(&app, WEEK, &token).await;
    let off = body["sources"].as_array().unwrap().iter();
    let off: Vec<_> = off.filter(|s| s["state"] == "off").collect();
    assert_eq!(off.len(), 3);
}
