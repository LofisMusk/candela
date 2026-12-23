use std::time::Duration;

use candela_model::{Symbol, Timeframe};
use serde_json::{Value, json};

use super::mock::{Mock, PASSWORD, Peer};
use super::{TestStore, client, quick, signed_in, signed_in_with, soon};
use crate::stream::Timing;
use crate::{ConnectionState, ErrorCode, MarketEvent, MarketSubscription, Realtime, StreamStatus};

const M5: Option<Timeframe> = Some(Timeframe::Minutes(5));
const H1: Option<Timeframe> = Some(Timeframe::Minutes(60));

fn btc() -> Symbol {
    "BINANCE:BTCUSDT".parse().unwrap()
}

async fn next(subscription: &MarketSubscription) -> MarketEvent {
    soon("an event", subscription.next()).await.expect("open")
}

/// The message without its `id`, which it must have.
fn without_id(mut message: Value) -> Value {
    assert!(message.as_object_mut().unwrap().remove("id").is_some());
    message
}

async fn expect(peer: &mut Peer, message: Value) {
    assert_eq!(without_id(peer.recv().await), message);
}

/// Receives a `subscribe` and accepts it.
async fn accept(peer: &mut Peer) -> Value {
    let mut message = peer.recv().await;
    assert_eq!(message["op"], "subscribe");
    let request = without_id(message.clone());
    let answer = message.as_object_mut().unwrap();
    answer.remove("op");
    answer.insert("type".into(), "subscribed".into());
    answer.insert("source".into(), answer["symbol"].clone());
    answer.insert("realtime".into(), json!({"type": "live"}));
    peer.send(message);
    request
}

fn trade(price: f64) -> Value {
    json!({"type": "trade", "symbol": "BINANCE:BTCUSDT", "time": 1, "price": price, "size": 0.5})
}

fn bar(timeframe: &str, close: f64) -> Value {
    json!({
        "type": "bar", "symbol": "BINANCE:BTCUSDT", "timeframe": timeframe, "closed": false,
        "bar": {"time": 300_000, "open": 1, "high": 9, "low": 1, "close": close, "volume": 3},
    })
}

fn price(event: &MarketEvent) -> f64 {
    match event {
        MarketEvent::Trade { tick } => tick.price,
        MarketEvent::Bar { bar, .. } => bar.close,
        other => panic!("{other:?}"),
    }
}

fn is_subscribed(event: &MarketEvent) -> bool {
    matches!(
        event,
        MarketEvent::Subscribed {
            realtime: Realtime::Live,
            ..
        }
    )
}

#[tokio::test]
async fn signs_in_first_and_routes_events() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let stream = client.stream();
    assert_eq!(stream.state(), ConnectionState::Idle);
    let trades = stream.subscribe(btc(), None);
    let bars = stream.subscribe(btc(), M5);

    let mut peer = mock.live_socket().await;
    let mut asked = [accept(&mut peer).await, accept(&mut peer).await];
    asked.sort_by_key(|m| m.get("timeframe").is_some());
    assert_eq!(
        asked[0],
        json!({"op": "subscribe", "symbol": "BINANCE:BTCUSDT"})
    );
    assert_eq!(
        asked[1],
        json!({"op": "subscribe", "symbol": "BINANCE:BTCUSDT", "timeframe": "5"})
    );
    assert!(is_subscribed(&next(&trades).await));
    assert!(is_subscribed(&next(&bars).await));
    assert_eq!(stream.state(), ConnectionState::Live);

    peer.send(json!({"type": "something_new", "x": 1}));
    peer.send(bar("5", 7.0));
    peer.send(bar("60", 8.0));
    peer.send(trade(97_000.5));
    // Trades go to both, bars only to whoever asked for the timeframe.
    assert_eq!(price(&next(&trades).await), 97_000.5);
    assert_eq!(price(&next(&bars).await), 7.0);
    assert_eq!(price(&next(&bars).await), 97_000.5);
}

#[tokio::test]
async fn shares_subscriptions_and_ends_them_with_the_last_listener() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let stream = client.stream();
    let first = stream.subscribe(btc(), M5);
    let mut peer = mock.live_socket().await;
    accept(&mut peer).await;
    assert!(is_subscribed(&next(&first).await));
    peer.send(json!({"type": "status", "symbol": "BINANCE:BTCUSDT", "state": "live"}));
    let live = MarketEvent::Status {
        status: StreamStatus::Live,
    };
    assert_eq!(next(&first).await, live);

    // The second one learns what the server said before.
    let second = stream.subscribe(btc(), M5);
    assert!(is_subscribed(&next(&second).await));
    assert_eq!(next(&second).await, live);
    drop(first);
    assert!(peer.is_quiet().await);

    let hourly = stream.subscribe(btc(), H1);
    accept(&mut peer).await;
    drop(second);
    expect(
        &mut peer,
        json!({"op": "unsubscribe", "symbol": "BINANCE:BTCUSDT", "timeframe": "5"}),
    )
    .await;
    drop(hourly);
    // The whole symbol at once.
    expect(
        &mut peer,
        json!({"op": "unsubscribe", "symbol": "BINANCE:BTCUSDT"}),
    )
    .await;
}

#[tokio::test]
async fn a_dropped_socket_comes_back_with_everything() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let stream = client.stream();
    let bars = stream.subscribe(btc(), M5);
    let mut peer = mock.live_socket().await;
    accept(&mut peer).await;
    assert!(is_subscribed(&next(&bars).await));

    drop(peer);
    let mut peer = mock.live_socket().await;
    assert_eq!(accept(&mut peer).await["timeframe"], "5");
    // What was sent meanwhile is lost: load it again.
    assert_eq!(next(&bars).await, MarketEvent::Lagged);
    assert!(is_subscribed(&next(&bars).await));
    peer.send(bar("5", 3.0));
    assert_eq!(price(&next(&bars).await), 3.0);
}

#[tokio::test]
async fn a_socket_that_never_went_live_is_no_gap() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let bars = client.stream().subscribe(btc(), M5);
    drop(mock.socket().await);
    let mut peer = mock.live_socket().await;
    accept(&mut peer).await;
    assert!(is_subscribed(&next(&bars).await));
}

#[tokio::test]
async fn sends_a_fresh_token_before_the_old_one_expires() {
    let mock = Mock::start().await;
    let timing = Timing {
        reauth_margin: Duration::from_millis(1200),
        reauth_min: Duration::from_millis(10),
        ..quick()
    };
    // Long enough for the first `auth`, over soon after.
    mock.inner().expires_in = 3;
    let (client, _) = signed_in_with(&mock, timing).await;
    let bars = client.stream().subscribe(btc(), M5);
    let mut peer = mock.live_socket().await;
    accept(&mut peer).await;
    mock.inner().expires_in = 900;
    assert_eq!(
        peer.recv().await,
        json!({"op": "auth", "token": "access-2"})
    );
    peer.ready();
    // Nothing is subscribed twice, and nobody hears of it.
    assert!(peer.is_quiet().await);
    assert!(is_subscribed(&next(&bars).await));
    peer.send(trade(1.0));
    assert_eq!(price(&next(&bars).await), 1.0);
}

#[tokio::test]
async fn a_refused_token_is_replaced() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let _bars = client.stream().subscribe(btc(), M5);
    let mut peer = mock.socket().await;
    assert_eq!(peer.recv().await["token"], "access-1");
    // The client thinks it is good for 15 minutes (it slept, or its clock is off).
    peer.refuse();
    let mut peer = mock.live_socket().await;
    accept(&mut peer).await;
    assert_eq!(mock.seen("/auth/refresh").len(), 1);
}

#[tokio::test]
async fn reports_refused_subscriptions_to_who_asked() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let stream = client.stream();
    let good = stream.subscribe(btc(), None);
    let mut peer = mock.live_socket().await;
    accept(&mut peer).await;
    assert!(is_subscribed(&next(&good).await));

    let bad = stream.subscribe(btc(), M5);
    let id = peer.recv().await["id"].clone();
    let refusal = json!({
        "type": "error", "id": id, "code": "unsupported", "message": "No such bars",
        "symbol": "BINANCE:BTCUSDT",
    });
    peer.send(refusal);
    assert_eq!(
        next(&bad).await,
        MarketEvent::Error {
            code: ErrorCode::Unsupported,
            message: "No such bars".into()
        }
    );
    // The next listener asks again.
    let again = stream.subscribe(btc(), M5);
    accept(&mut peer).await;
    assert!(is_subscribed(&next(&again).await));

    peer.send(json!({"type": "error", "code": "lagged", "message": "slow"}));
    assert_eq!(next(&good).await, MarketEvent::Lagged);
}

#[tokio::test]
async fn subscribes_again_when_the_server_ends_it() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let bars = client.stream().subscribe(btc(), M5);
    let mut peer = mock.live_socket().await;
    accept(&mut peer).await;
    next(&bars).await;
    peer.send(json!({"type": "status", "symbol": "BINANCE:BTCUSDT", "state": "closed"}));
    accept(&mut peer).await;
    let status = StreamStatus::Closed;
    assert_eq!(next(&bars).await, MarketEvent::Status { status });
    assert!(is_subscribed(&next(&bars).await));
}

#[tokio::test]
async fn signing_out_ends_every_subscription() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let stream = client.stream();
    let old = stream.subscribe(btc(), M5);
    let mut peer = mock.live_socket().await;
    accept(&mut peer).await;
    next(&old).await;

    client.sign_out().await.unwrap();
    assert_eq!(soon("the end", old.next()).await, None);
    peer.closed().await;

    // A subscription made while signed out waits for the sign-in.
    let new = stream.subscribe(btc(), H1);
    assert!(mock.no_socket().await);
    client.sign_in("ada".into(), PASSWORD.into()).await.unwrap();
    let mut peer = mock.live_socket().await;
    assert_eq!(accept(&mut peer).await["timeframe"], "60");
    assert!(is_subscribed(&next(&new).await));
}

#[tokio::test]
async fn a_subscription_before_the_first_sign_in_waits_too() {
    let mock = Mock::start().await;
    let client = client(&mock, &std::sync::Arc::new(TestStore::default()));
    let early = client.stream().subscribe(btc(), None);
    assert!(mock.no_socket().await);
    client.sign_in("ada".into(), PASSWORD.into()).await.unwrap();
    accept(&mut mock.live_socket().await).await;
    assert!(is_subscribed(&next(&early).await));
}

#[tokio::test]
async fn a_silent_socket_is_dead() {
    let mock = Mock::start().await;
    let timing = Timing {
        silence: Duration::from_millis(100),
        ..quick()
    };
    let (client, _) = signed_in_with(&mock, timing).await;
    let _bars = client.stream().subscribe(btc(), M5);
    // Kept open, but it says nothing (a laptop that slept, a dead NAT entry).
    let _silent = mock.live_socket().await;
    mock.live_socket().await;
}

#[tokio::test]
async fn waking_up_reconnects_without_waiting() {
    let mock = Mock::start().await;
    let timing = Timing {
        backoff_min: Duration::from_secs(3600),
        ..quick()
    };
    let (client, _) = signed_in_with(&mock, timing).await;
    let stream = client.stream();
    let states = stream.state_events();
    let _bars = stream.subscribe(btc(), M5);
    drop(mock.live_socket().await);
    soon("offline", async {
        while states.next().await != Some(ConnectionState::Offline) {}
    })
    .await;
    assert!(mock.no_socket().await);
    stream.wake();
    let mut peer = mock.live_socket().await;
    accept(&mut peer).await;
    // On a healthy socket it only asks whether the server is still there.
    stream.wake();
    assert!(mock.no_socket().await);
    assert_eq!(stream.state(), ConnectionState::Live);
}

#[tokio::test]
async fn an_unused_socket_closes() {
    let mock = Mock::start().await;
    let timing = Timing {
        linger: Duration::from_millis(50),
        ..quick()
    };
    let (client, _) = signed_in_with(&mock, timing).await;
    let stream = client.stream();
    let bars = stream.subscribe(btc(), M5);
    let mut peer = mock.live_socket().await;
    accept(&mut peer).await;
    drop(bars);
    peer.closed().await;
    let states = stream.state_events();
    soon("idle", async {
        while states.next().await != Some(ConnectionState::Idle) {}
    })
    .await;
}

#[tokio::test]
async fn shuts_down_cleanly() {
    let mock = Mock::start().await;
    let (client, store) = signed_in(&mock).await;
    let stream = client.stream();
    let states = stream.state_events();
    let bars = stream.subscribe(btc(), M5);
    let mut peer = mock.live_socket().await;
    accept(&mut peer).await;
    next(&bars).await;

    soon("shutdown", client.shut_down()).await;
    peer.closed().await;
    assert_eq!(soon("the end", bars.next()).await, None);
    soon("the last state", async {
        while states.next().await.is_some() {}
    })
    .await;
    let late = stream.subscribe(btc(), None);
    assert_eq!(soon("the end", late.next()).await, None);
    assert_eq!(client.me().await, Err(crate::Error::ShutDown));
    // The next start can resume.
    assert_eq!(store.token().as_deref(), Some("refresh-1"));
    soon("a second shutdown", client.shut_down()).await;
}

#[tokio::test]
async fn dropping_every_handle_closes_the_socket() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let bars = client.stream().subscribe(btc(), M5);
    let mut peer = mock.live_socket().await;
    accept(&mut peer).await;
    drop(client);
    // The subscription alone keeps it alive.
    peer.send(trade(2.0));
    next(&bars).await;
    assert_eq!(price(&next(&bars).await), 2.0);
    drop(bars);
    peer.closed().await;
}
