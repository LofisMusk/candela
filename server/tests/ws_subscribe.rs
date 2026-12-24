//! Market subscriptions on the WebSocket while a data provider is slow or
//! dead: nothing else on the connection may wait for it, and every race
//! between requests, results, key changes and the end of the connection must
//! come out right. Real PostgreSQL (`DATABASE_URL`), mock providers whose
//! answers the tests hold up.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use candela_market::Provider;
use candela_model::{Bar, Timeframe};
use candela_server::{
    market::{
        hub::{HubEvent, Owner, Seeder, Subscription},
        live::Seed,
    },
    ws::{MAX_SYMBOLS, MAX_TIMEFRAMES},
};
use common::{ANY, Call, MockProvider, TestApp, eventually, now_ms, token_for};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use tokio::sync::broadcast;
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

const DAY: i64 = 86_400_000;
const D1: Timeframe = Timeframe::Days(1);

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// A signed-in connection.
struct Client(Ws);

impl Client {
    async fn connect(url: &str, token: &str) -> Self {
        let mut client = Self(tokio_tungstenite::connect_async(url).await.unwrap().0);
        client.send(json!({ "op": "auth", "token": token })).await;
        assert_eq!(client.recv().await["type"], "ready");
        client
    }

    async fn send(&mut self, msg: Value) {
        self.0.send(Message::text(msg.to_string())).await.unwrap();
    }

    async fn subscribe(&mut self, id: u64, symbol: &str, timeframe: Option<&str>) {
        let mut msg = json!({ "op": "subscribe", "id": id, "symbol": symbol });
        if let Some(tf) = timeframe {
            msg["timeframe"] = tf.into();
        }
        self.send(msg).await;
    }

    async fn unsubscribe(&mut self, id: u64, symbol: &str, timeframe: Option<&str>) {
        let mut msg = json!({ "op": "unsubscribe", "id": id, "symbol": symbol });
        if let Some(tf) = timeframe {
            msg["timeframe"] = tf.into();
        }
        self.send(msg).await;
    }

    async fn recv(&mut self) -> Value {
        loop {
            let msg = tokio::time::timeout(Duration::from_secs(5), self.0.next())
                .await
                .expect("timed out waiting for a message")
                .expect("socket closed")
                .unwrap();
            if let Message::Text(t) = msg {
                return serde_json::from_str(t.as_str()).unwrap();
            }
        }
    }

    /// The next `n` answers as `(type, id)`, without prices and status.
    async fn answers(&mut self, n: usize) -> Vec<(String, u64)> {
        let mut out = Vec::new();
        while out.len() < n {
            let msg = self.recv().await;
            if let Some(id) = msg["id"].as_u64() {
                out.push((msg["type"].as_str().unwrap().to_owned(), id));
            }
        }
        out
    }

    /// Everything the server sent before it handled a `ping` sent now. What
    /// was sent to it earlier has been handled as well.
    async fn so_far(&mut self) -> Vec<Value> {
        const PING: u64 = 999_999;
        self.send(json!({ "op": "ping", "id": PING })).await;
        let mut out = Vec::new();
        loop {
            let msg = self.recv().await;
            if msg == json!({ "type": "pong", "id": PING }) {
                return out;
            }
            out.push(msg);
        }
    }

    /// Sends a trade and the present minute of `ticker` until a bar arrives;
    /// its open price. No bar comes before the seed, and the first one
    /// contains it.
    async fn first_open(&mut self, provider: &MockProvider, ticker: &str) -> f64 {
        loop {
            provider.minute(ticker, this_minute());
            provider.trade(ticker, 60.0);
            loop {
                let msg = self.recv().await;
                match msg["type"].as_str().unwrap() {
                    "bar" => return msg["bar"]["open"].as_f64().unwrap(),
                    "trade" => break,
                    _ => {}
                }
            }
        }
    }
}

fn answer(kind: &str, id: u64) -> (String, u64) {
    (kind.to_owned(), id)
}

async fn until(what: &str, check: impl Fn() -> bool) {
    eventually(what, || std::future::ready(check().then_some(()))).await;
}

async fn waiting(provider: &MockProvider, call: Call, n: usize) {
    until(&format!("{n} held {call:?} requests"), || {
        provider.waiting(call) == n
    })
    .await;
}

/// Today's bar so far; opens at 50.
fn today() -> Bar {
    Bar {
        time: now_ms().div_euclid(DAY) * DAY,
        open: 50.0,
        high: 90.0,
        low: 40.0,
        close: 55.0,
        volume: 7.0,
    }
}

/// The minute under way; opens at 60.
fn this_minute() -> Bar {
    Bar {
        time: now_ms().div_euclid(60_000) * 60_000,
        open: 60.0,
        high: 60.0,
        low: 60.0,
        close: 60.0,
        volume: 1.0,
    }
}

/// A server on the test's database, with a pool of its own that the test must
/// close at its end.
///
/// The pools of `sqlx::test` share 20 connection permits, and a pool gives its
/// permits back when it is dropped, not when it is closed. The server's tasks
/// keep theirs until the runtime ends, which is after `sqlx::test` needs one
/// more permit to drop the database. These tests open many connections at
/// once, so together they ran out and waited for the 30 s timeout.
async fn launch(pool: PgPool) -> TestApp {
    let own = PgPoolOptions::new()
        .max_connections(4)
        .connect_with((*pool.connect_options()).clone())
        .await
        .unwrap();
    TestApp::new(own)
}

async fn start(pool: PgPool) -> (TestApp, String, Client) {
    let app = launch(pool).await;
    let url = app.serve().await;
    let (_, token) = app.user("alice").await;
    let client = Client::connect(&url, &token).await;
    (app, url, client)
}

#[sqlx::test]
async fn a_hanging_provider_holds_up_nothing_else(pool: PgPool) {
    let app = launch(pool).await;
    let url = app.serve().await;
    let (user, token) = app.user("alice").await;
    let mut ws = Client::connect(&url, &token).await;
    let (binance, yahoo) = (app.mocks.binance.clone(), app.mocks.yahoo.clone());
    yahoo.hold(Call::Instrument, "SLOW");

    ws.subscribe(1, "YAHOO:SLOW", Some("5")).await;
    waiting(&yahoo, Call::Instrument, 1).await;

    // Another provider, and another symbol of the same one.
    ws.subscribe(2, "BINANCE:BTC", None).await;
    assert_eq!(ws.answers(1).await, [answer("subscribed", 2)]);
    ws.subscribe(3, "YAHOO:FAST", None).await;
    assert_eq!(ws.answers(1).await, [answer("subscribed", 3)]);
    for (provider, ticker) in [(&binance, "BTC"), (&yahoo, "FAST")] {
        until("the upstream", || provider.streams(ticker)).await;
        provider.trade(ticker, 123.5);
        loop {
            let msg = ws.recv().await;
            if msg["type"] == "trade" {
                assert_eq!(msg["price"], 123.5);
                break;
            }
        }
    }

    // The session goes on.
    ws.send(json!({ "op": "ping", "id": 4 })).await;
    assert_eq!(ws.answers(1).await, [answer("pong", 4)]);
    ws.send(json!({ "op": "auth", "token": token_for(user) }))
        .await;
    loop {
        if ws.recv().await["type"] == "ready" {
            break;
        }
    }

    // And so does everything that is not about prices.
    for (id, op) in [
        (5, "drawings_subscribe"),
        (6, "scripts_subscribe"),
        (7, "workspace_subscribe"),
        (8, "alerts_subscribe"),
    ] {
        ws.send(json!({ "op": op, "id": id })).await;
        assert_eq!(ws.answers(1).await, [(format!("{op}d"), id)]);
    }
    let (_, account) = app
        .post(
            "/api/v1/paper/accounts",
            &token,
            json!({ "name": "Test", "config": { "currency": "USD", "starting_balance": "1000" } }),
        )
        .await;
    assert!(account["id"].is_string(), "{account}");
    ws.send(json!({ "op": "account_subscribe", "id": 9, "account": account["id"] }))
        .await;
    assert_eq!(ws.answers(1).await, [answer("account_subscribed", 9)]);

    // All that time SLOW was pending.
    assert_eq!(yahoo.waiting(Call::Instrument), 1);
    yahoo.release(Call::Instrument, "SLOW");
    assert_eq!(ws.answers(1).await, [answer("subscribed", 1)]);
    app.pool.close().await;
}

#[sqlx::test]
async fn openings_run_side_by_side_within_a_bound(pool: PgPool) {
    let (app, _, mut ws) = start(pool).await;
    let yahoo = app.mocks.yahoo.clone();
    yahoo.hold(Call::Instrument, ANY);
    for id in 1..=20 {
        ws.subscribe(id, &format!("YAHOO:T{id}"), None).await;
    }
    waiting(&yahoo, Call::Instrument, 8).await;
    // Places are per provider: a dead one takes none of another's.
    ws.subscribe(21, "BINANCE:BTC", None).await;
    assert_eq!(ws.answers(1).await, [answer("subscribed", 21)]);
    assert_eq!(yahoo.waiting(Call::Instrument), 8);

    yahoo.release(Call::Instrument, ANY);
    let mut answers = ws.answers(20).await;
    answers.sort_by_key(|(_, id)| *id);
    let all: Vec<_> = (1..=20).map(|id| answer("subscribed", id)).collect();
    assert_eq!(answers, all);
    app.pool.close().await;
}

#[sqlx::test]
async fn unsubscribing_ends_a_pending_subscription(pool: PgPool) {
    let (app, _, mut ws) = start(pool).await;
    let yahoo = app.mocks.yahoo.clone();
    yahoo.hold(Call::Instrument, "SLOW");
    ws.subscribe(1, "YAHOO:SLOW", None).await;
    ws.subscribe(2, "YAHOO:SLOW", Some("5")).await;
    ws.unsubscribe(3, "YAHOO:SLOW", Some("5")).await;
    waiting(&yahoo, Call::Instrument, 1).await;
    ws.unsubscribe(4, "YAHOO:SLOW", None).await;
    // Every request gets its answer, at once and in order.
    assert_eq!(
        ws.so_far().await,
        [
            json!({ "type": "unsubscribed", "id": 1, "symbol": "YAHOO:SLOW" }),
            json!({ "type": "unsubscribed", "id": 2, "symbol": "YAHOO:SLOW", "timeframe": "5" }),
            json!({ "type": "unsubscribed", "id": 3, "symbol": "YAHOO:SLOW", "timeframe": "5" }),
            json!({ "type": "unsubscribed", "id": 4, "symbol": "YAHOO:SLOW" }),
        ]
    );
    // The request to the provider is given up.
    waiting(&yahoo, Call::Instrument, 0).await;
    yahoo.release(Call::Instrument, "SLOW");
    ws.unsubscribe(5, "YAHOO:SLOW", None).await;
    let rest = ws.so_far().await;
    assert_eq!(rest.len(), 1, "{rest:?}");
    assert_eq!(rest[0]["code"], "not_subscribed");
    assert_eq!(app.state.market.hub.counts(), (0, 0));
    app.pool.close().await;
}

#[sqlx::test]
async fn subscribing_again_at_once_starts_afresh(pool: PgPool) {
    let (app, _, mut ws) = start(pool).await;
    let yahoo = app.mocks.yahoo.clone();
    yahoo.hold(Call::Instrument, "SLOW");
    ws.subscribe(1, "YAHOO:SLOW", Some("5")).await;
    waiting(&yahoo, Call::Instrument, 1).await;
    ws.unsubscribe(2, "YAHOO:SLOW", None).await;
    ws.subscribe(3, "YAHOO:SLOW", None).await;
    assert_eq!(
        ws.answers(2).await,
        [answer("unsubscribed", 1), answer("unsubscribed", 2)]
    );
    yahoo.release(Call::Instrument, "SLOW");
    assert_eq!(ws.answers(1).await, [answer("subscribed", 3)]);

    // One subscription, without the timeframe of the first.
    until("the upstream", || yahoo.streams("SLOW")).await;
    yahoo.trade("SLOW", 1.0);
    yahoo.trade("SLOW", 2.0);
    let mut prices = Vec::new();
    while prices.len() < 2 {
        let msg = ws.recv().await;
        match msg["type"].as_str().unwrap() {
            "trade" => prices.push(msg["price"].as_f64().unwrap()),
            "status" => {}
            other => panic!("unexpected {other}"),
        }
    }
    assert_eq!(prices, [1.0, 2.0]);
    assert_eq!(app.state.market.hub.counts(), (1, 1));
    app.pool.close().await;
}

#[sqlx::test]
async fn requests_about_a_pending_symbol_keep_their_order(pool: PgPool) {
    let (app, _, mut ws) = start(pool).await;
    let yahoo = app.mocks.yahoo.clone();
    yahoo.set_history("SLOW", vec![today()]);
    yahoo.hold(Call::Instrument, "SLOW");
    ws.subscribe(1, "YAHOO:SLOW", Some("5")).await;
    ws.subscribe(2, "YAHOO:SLOW", None).await;
    ws.subscribe(3, "YAHOO:SLOW", Some("1D")).await;
    ws.subscribe(4, "YAHOO:SLOW", Some("5")).await;
    ws.unsubscribe(5, "YAHOO:SLOW", Some("5")).await;
    ws.unsubscribe(6, "YAHOO:SLOW", Some("15")).await;
    assert!(ws.so_far().await.is_empty());
    // One request to the provider for all of them.
    waiting(&yahoo, Call::Instrument, 1).await;

    yahoo.release(Call::Instrument, "SLOW");
    let mut answers = Vec::new();
    while answers.len() < 6 {
        let msg = ws.recv().await;
        // Nothing about the symbol before its first `subscribed`.
        assert!(!answers.is_empty() || msg["id"] == 1, "{msg}");
        if msg["id"].is_u64() {
            answers.push(msg);
        }
    }
    let seen: Vec<_> = answers
        .iter()
        .map(|m| (m["type"].as_str().unwrap(), m["timeframe"].as_str()))
        .collect();
    assert_eq!(
        seen,
        [
            ("subscribed", Some("5")),
            ("subscribed", None),
            ("subscribed", Some("1D")),
            ("subscribed", Some("5")),
            ("unsubscribed", Some("5")),
            ("error", None),
        ]
    );
    assert_eq!(answers[5]["code"], "not_subscribed");
    let ids: Vec<_> = answers.iter().map(|m| m["id"].as_u64().unwrap()).collect();
    assert_eq!(ids, [1, 2, 3, 4, 5, 6]);

    // What is left: trades and daily bars.
    until("the upstream", || yahoo.streams("SLOW")).await;
    assert_eq!(ws.first_open(&yahoo, "SLOW").await, 50.0);
    for msg in ws.so_far().await {
        assert_ne!(msg["timeframe"], "5", "{msg}");
    }
    app.pool.close().await;
}

#[sqlx::test]
async fn a_failure_answers_everybody_who_waited(pool: PgPool) {
    let (app, _, mut ws) = start(pool).await;
    let yahoo = app.mocks.yahoo.clone();
    yahoo.hold(Call::Instrument, "MISSING");
    ws.subscribe(1, "yahoo:MISSING", None).await;
    ws.subscribe(2, "YAHOO:MISSING", Some("5")).await;
    ws.unsubscribe(3, "YAHOO:MISSING", Some("5")).await;
    waiting(&yahoo, Call::Instrument, 1).await;
    yahoo.release(Call::Instrument, "MISSING");
    let mut answers = Vec::new();
    for _ in 0..3 {
        let msg = ws.recv().await;
        answers.push((
            msg["id"].as_u64().unwrap(),
            msg["code"].as_str().unwrap().to_owned(),
            msg["symbol"].as_str().unwrap().to_owned(),
        ));
    }
    let expected = [
        (1, "unknown_symbol", "yahoo:MISSING"), // as sent
        (2, "unknown_symbol", "YAHOO:MISSING"),
        (3, "not_subscribed", "YAHOO:MISSING"),
    ]
    .map(|(id, code, symbol)| (id, code.to_owned(), symbol.to_owned()));
    assert_eq!(answers, expected);

    // The next request asks the provider again; a crash is an answer too.
    ws.subscribe(4, "YAHOO:MISSING", None).await;
    assert_eq!(ws.recv().await["code"], "unknown_symbol");
    ws.subscribe(5, "YAHOO:PANIC", None).await;
    let msg = ws.recv().await;
    assert_eq!((&msg["id"], &msg["code"]), (&json!(5), &json!("internal")));
    assert!(ws.so_far().await.is_empty());
    app.pool.close().await;
}

#[sqlx::test]
async fn limits_count_what_is_pending(pool: PgPool) {
    let (app, _, mut ws) = start(pool).await;
    let yahoo = app.mocks.yahoo.clone();
    yahoo.hold(Call::Instrument, ANY);
    let symbols = u64::try_from(MAX_SYMBOLS).unwrap();
    for id in 1..=symbols {
        ws.subscribe(id, &format!("YAHOO:T{id}"), None).await;
    }
    assert!(ws.so_far().await.is_empty());
    ws.subscribe(500, "YAHOO:ONE-MORE", None).await;
    let refused = ws.recv().await;
    assert_eq!(refused["id"], 500);
    assert_eq!(refused["code"], "too_many_subscriptions");
    // More about a symbol that is on the list is fine.
    ws.subscribe(501, "YAHOO:T2", Some("5")).await;
    // A place is free at once.
    ws.unsubscribe(502, "YAHOO:T1", None).await;
    ws.subscribe(503, "YAHOO:ONE-MORE", None).await;
    let answers: Vec<_> = ws
        .so_far()
        .await
        .iter()
        .map(|m| (m["type"].clone(), m["id"].clone()))
        .collect();
    assert_eq!(
        answers,
        [
            (json!("unsubscribed"), json!(1)),
            (json!("unsubscribed"), json!(502)),
        ]
    );
    app.pool.close().await;
}

#[sqlx::test]
async fn timeframe_and_queue_limits_count_what_is_pending(pool: PgPool) {
    let (app, _, mut ws) = start(pool).await;
    let yahoo = app.mocks.yahoo.clone();
    yahoo.hold(Call::Instrument, ANY);
    let timeframes = ["1", "3", "5", "15", "30", "60", "240", "1D", "1W"];
    assert_eq!(timeframes.len(), MAX_TIMEFRAMES + 1);
    for (id, tf) in (1..).zip(timeframes) {
        ws.subscribe(id, "YAHOO:SLOW", Some(tf)).await;
    }
    // Requests that wait take memory, so there is an end to them.
    for id in 10..=1000 {
        ws.subscribe(id, "YAHOO:OTHER", None).await;
    }
    assert!(ws.so_far().await.is_empty());
    ws.subscribe(1001, "YAHOO:OTHER", None).await;
    ws.unsubscribe(1002, "YAHOO:SLOW", Some("5")).await;
    for id in [1001, 1002] {
        let refused = ws.recv().await;
        assert_eq!(refused["id"], id);
        assert_eq!(refused["code"], "too_many_subscriptions");
    }
    ws.unsubscribe(1003, "YAHOO:OTHER", None).await;
    assert_eq!(ws.answers(992).await.last().unwrap().1, 1003);

    yahoo.release(Call::Instrument, ANY);
    let mut expected: Vec<_> = (1..=8).map(|id| answer("subscribed", id)).collect();
    expected.push(answer("error", 9));
    assert_eq!(ws.answers(9).await, expected);
    app.pool.close().await;
}

async fn save_alpaca_key(app: &TestApp, token: &str, key_id: &str) {
    let (status, body) = app
        .call(
            "PUT",
            "/api/v1/providers/ALPACA/credentials",
            Some(token),
            Some(json!({ "key_id": key_id, "secret": "s" })),
        )
        .await;
    assert!(status.is_success(), "{body}");
}

#[sqlx::test]
async fn new_keys_reach_a_pending_subscription(pool: PgPool) {
    let app = launch(pool).await;
    let url = app.serve().await;
    let (_, token) = app.user("alice").await;
    let old = app.mocks.accept_alpaca_key("PKOLD");
    let new = app.mocks.accept_alpaca_key("PKNEW");
    save_alpaca_key(&app, &token, "PKOLD").await;
    let mut ws = Client::connect(&url, &token).await;

    // Whether the old keys worked or not, nobody cares any more.
    old.refuse("MSFT");
    old.hold(Call::Instrument, ANY);
    ws.subscribe(1, "ALPACA:AAPL", None).await;
    ws.subscribe(2, "ALPACA:MSFT", None).await;
    waiting(&old, Call::Instrument, 2).await;
    save_alpaca_key(&app, &token, "PKNEW").await;
    old.release(Call::Instrument, ANY);

    let mut answers = ws.answers(2).await;
    answers.sort_by_key(|(_, id)| *id);
    assert_eq!(answers, [answer("subscribed", 1), answer("subscribed", 2)]);
    until("the upstream with the new key", || {
        new.streams("AAPL") && new.streams("MSFT")
    })
    .await;
    assert!(!old.streams("AAPL") && !old.streams("MSFT"));
    assert_eq!(app.state.market.hub.counts(), (1, 2));
    app.pool.close().await;
}

#[sqlx::test]
async fn a_closed_socket_leaves_nothing_behind(pool: PgPool) {
    let (app, _, mut ws) = start(pool).await;
    let yahoo = app.mocks.yahoo.clone();
    yahoo.hold(Call::Instrument, "SLOW");
    yahoo.hold(Call::History, "SEEDING");
    ws.subscribe(1, "YAHOO:SEEDING", Some("1D")).await;
    assert_eq!(ws.answers(1).await, [answer("subscribed", 1)]);
    ws.subscribe(2, "YAHOO:SLOW", None).await;
    waiting(&yahoo, Call::Instrument, 1).await;
    waiting(&yahoo, Call::History, 1).await;
    assert_eq!(app.state.market.hub.counts(), (1, 1));

    drop(ws);
    waiting(&yahoo, Call::Instrument, 0).await;
    waiting(&yahoo, Call::History, 0).await;
    until("the hub to be empty", || {
        app.state.market.hub.counts() == (0, 0)
    })
    .await;
    until("the upstream to end", || !yahoo.streams("SEEDING")).await;
    app.pool.close().await;
}

#[sqlx::test]
async fn prices_do_not_wait_for_the_seed(pool: PgPool) {
    let (app, _, mut ws) = start(pool).await;
    let yahoo = app.mocks.yahoo.clone();
    yahoo.set_history("ETH", vec![today()]);
    yahoo.hold(Call::History, "ETH");
    ws.subscribe(1, "YAHOO:ETH", Some("1D")).await;
    assert_eq!(ws.answers(1).await, [answer("subscribed", 1)]);
    waiting(&yahoo, Call::History, 1).await;
    until("the upstream", || yahoo.streams("ETH")).await;
    yahoo.trade("ETH", 60.0);
    loop {
        let msg = ws.recv().await;
        assert_ne!(msg["type"], "bar", "a bar without its history");
        if msg["type"] == "trade" {
            break;
        }
    }
    // Bars that need no history do not queue behind the ones that do.
    ws.subscribe(2, "YAHOO:ETH", Some("1S")).await;
    assert_eq!(ws.answers(1).await, [answer("subscribed", 2)]);
    ws.first_open(&yahoo, "ETH").await;
    ws.unsubscribe(3, "YAHOO:ETH", Some("1S")).await;
    ws.answers(1).await;

    // The first bar is a whole one.
    yahoo.release(Call::History, "ETH");
    assert_eq!(ws.first_open(&yahoo, "ETH").await, 50.0);
    app.pool.close().await;
}

#[sqlx::test]
async fn others_get_the_seed_of_a_client_that_left(pool: PgPool) {
    let (app, url, mut alice) = start(pool).await;
    let (_, token) = app.user("bob").await;
    let mut bob = Client::connect(&url, &token).await;
    let yahoo = app.mocks.yahoo.clone();
    yahoo.set_history("ETH", vec![today()]);
    yahoo.hold(Call::History, "ETH");
    alice.subscribe(1, "YAHOO:ETH", Some("1D")).await;
    alice.answers(1).await;
    waiting(&yahoo, Call::History, 1).await;
    bob.subscribe(1, "YAHOO:ETH", Some("1D")).await;
    bob.answers(1).await;

    // Alice's subscription started the request; Bob needs it.
    alice.unsubscribe(2, "YAHOO:ETH", None).await;
    alice.answers(1).await;
    drop(alice);
    assert_eq!(yahoo.waiting(Call::History), 1);
    yahoo.release(Call::History, "ETH");
    until("the upstream", || yahoo.streams("ETH")).await;
    assert_eq!(bob.first_open(&yahoo, "ETH").await, 50.0);
    app.pool.close().await;
}

// ---- The hub's side of seeding ----

async fn join(app: &TestApp) -> (Subscription, broadcast::Receiver<HubEvent>) {
    let yahoo = app.mocks.yahoo.clone();
    let instrument = yahoo.instrument("ETH").await.unwrap();
    app.state
        .market
        .hub
        .subscribe(Owner::Shared, yahoo, instrument)
}

/// The open price of the first daily bar after a minute that opens at 60.
async fn hub_open(app: &TestApp, rx: &mut broadcast::Receiver<HubEvent>) -> f64 {
    until("the upstream", || app.mocks.yahoo.streams("ETH")).await;
    loop {
        // The trade says that the minute has been handled.
        app.mocks.yahoo.minute("ETH", this_minute());
        app.mocks.yahoo.trade("ETH", 60.0);
        loop {
            let event = tokio::time::timeout(Duration::from_secs(5), rx.recv())
                .await
                .expect("the hub is silent")
                .unwrap();
            match event {
                HubEvent::Bar { bar, .. } => return bar.open,
                HubEvent::Trade(_) => break,
                _ => {}
            }
        }
    }
}

fn forming(open: f64) -> Seed {
    Seed::Forming(Bar { open, ..today() })
}

#[sqlx::test]
async fn a_dropped_seeder_starts_the_bars_of_others(pool: PgPool) {
    let app = launch(pool).await;
    let (mut first, _) = join(&app).await;
    let (mut second, mut rx) = join(&app).await;
    let seeder: Seeder = first.add_timeframe(D1).expect("the first one seeds");
    assert!(second.add_timeframe(D1).is_none());
    drop(first);
    drop(seeder);
    // Without history, but not without bars.
    assert_eq!(hub_open(&app, &mut rx).await, 60.0);
    app.pool.close().await;
}

#[sqlx::test]
async fn an_outdated_seed_is_ignored(pool: PgPool) {
    let app = launch(pool).await;
    let (mut sub, mut rx) = join(&app).await;
    let outdated = sub.add_timeframe(D1).unwrap();
    sub.remove_timeframe(D1);
    let current = sub.add_timeframe(D1).unwrap();
    outdated.seed(forming(10.0));
    current.seed(forming(50.0));
    assert_eq!(hub_open(&app, &mut rx).await, 50.0);

    // Loading ends when nobody is left.
    sub.remove_timeframe(D1);
    let seeder = sub.add_timeframe(D1).unwrap();
    let loading = tokio::spawn(seeder.seed_with(std::future::pending()));
    drop(sub);
    tokio::time::timeout(Duration::from_secs(5), loading)
        .await
        .expect("still loading")
        .unwrap();
    app.pool.close().await;
}

#[sqlx::test]
async fn a_pending_subscription_belongs_to_its_connection(pool: PgPool) {
    let (app, url, mut alice) = start(pool).await;
    let (_, token) = app.user(&format!("bob{}", Uuid::new_v4().simple())).await;
    let mut bob = Client::connect(&url, &token).await;
    let yahoo = app.mocks.yahoo.clone();
    yahoo.hold(Call::Instrument, "SLOW");
    alice.subscribe(1, "YAHOO:SLOW", None).await;
    bob.subscribe(1, "YAHOO:SLOW", None).await;
    waiting(&yahoo, Call::Instrument, 2).await;
    alice.unsubscribe(2, "YAHOO:SLOW", None).await;
    alice.answers(2).await;
    waiting(&yahoo, Call::Instrument, 1).await;
    yahoo.release(Call::Instrument, "SLOW");
    assert_eq!(bob.answers(1).await, [answer("subscribed", 1)]);
    assert!(alice.so_far().await.is_empty());
    app.pool.close().await;
}
