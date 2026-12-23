use candela_paper::Event;
use serde_json::{Value, json};

use super::mock::{Mock, Peer};
use super::{signed_in, soon};
use crate::{AccountEvent, AccountSubscription, AlertEvent, AlertState, ErrorCode};

fn account(equity: &str) -> Value {
    json!({
        "id": "acc", "name": "Main", "created_at": 1,
        "config": super::rest::config(),
        "summary": summary(equity), "positions": [], "orders": [],
    })
}

/// The state of an empty account with another equity.
pub(super) fn summary(equity: &str) -> Value {
    let engine = candela_paper::Engine::new(super::rest::config(), 1).unwrap();
    let mut summary = serde_json::to_value(engine.summary()).unwrap();
    summary["equity"] = equity.into();
    summary
}

async fn next(subscription: &AccountSubscription) -> AccountEvent {
    soon("an event", subscription.next()).await.expect("open")
}

async fn accept(peer: &mut Peer, op: &str) {
    let message = peer.recv().await;
    assert_eq!(message["op"], format!("{op}_subscribe"));
    let mut answer = json!({"type": format!("{op}_subscribed"), "id": message["id"]});
    if op == "account" {
        assert_eq!(message["account"], "acc");
        answer["account"] = "acc".into();
    }
    peer.send(answer);
}

fn equity(event: AccountEvent) -> String {
    match event {
        AccountEvent::State { account } => account.summary.equity.to_string(),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn an_account_is_followed_across_connections() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let live = client.stream().account("acc".into());
    let mut peer = mock.live_socket().await;
    accept(&mut peer, "account").await;
    peer.send(json!({"type": "account", "account": account("100000.10")}));
    assert_eq!(next(&live).await, AccountEvent::Reload);
    assert_eq!(equity(next(&live).await), "100000.10");

    // An event of a newer server does not hide the others.
    peer.send(json!({"type": "account_events", "account": "acc", "events": [
        {"seq": 4, "time": 9, "event": {"type": "from_the_future", "x": 1}},
        {"seq": 5, "time": 9, "event": {"type": "order_cancelled", "order_id": 3, "reason": "user"}},
    ]}));
    match next(&live).await {
        AccountEvent::Events { events } => {
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].seq, 5);
            assert!(matches!(events[0].event, Event::OrderCancelled { .. }));
        }
        other => panic!("{other:?}"),
    }

    drop(peer);
    let mut peer = mock.live_socket().await;
    accept(&mut peer, "account").await;
    assert_eq!(next(&live).await, AccountEvent::Reload);
    peer.send(json!({"type": "error", "code": "lagged", "message": "slow"}));
    assert_eq!(next(&live).await, AccountEvent::Reload);

    // A second window needs the state too.
    let second = client.stream().account("acc".into());
    accept(&mut peer, "account").await;
    peer.send(json!({"type": "account", "account": account("7")}));
    assert_eq!(next(&second).await, AccountEvent::Reload);
    assert_eq!(equity(next(&second).await), "7");
    drop(second);
    assert!(peer.is_quiet().await);

    peer.send(json!({"type": "account_deleted", "account": "acc"}));
    soon("the end", async {
        while next(&live).await != AccountEvent::Deleted {}
        assert_eq!(live.next().await, None);
    })
    .await;
}

#[tokio::test]
async fn an_unknown_account_is_refused() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let live = client.stream().account("nope".into());
    let mut peer = mock.live_socket().await;
    let id = peer.recv().await["id"].clone();
    peer.send(
        json!({"type": "error", "id": id, "code": "not_found", "message": "no", "account": "nope"}),
    );
    match next(&live).await {
        AccountEvent::Error { code, .. } => assert_eq!(code, ErrorCode::NotFound),
        other => panic!("{other:?}"),
    }
    drop(live);
    assert_eq!(peer.recv().await["op"], "account_unsubscribe");
}

#[tokio::test]
async fn alerts_are_followed() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let live = client.stream().alerts();
    let mut peer = mock.live_socket().await;
    accept(&mut peer, "alerts").await;
    let trigger = json!({"id": 7, "alert_id": "a", "fired_at": 2, "bar_time": 1, "price": 5.5,
                         "message": "up", "delivery": null});
    peer.send(json!({"type": "alert_triggered", "alert_id": "a", "trigger": trigger}));
    let mut alert = super::rest::alert();
    alert["state"] = "triggered".into();
    // A condition of a newer server.
    alert["condition"] = json!({"type": "divergence", "with": "RSI"});
    peer.send(json!({"type": "alert_state", "alert": alert}));
    peer.send(json!({"type": "alert_deleted", "alert_id": "a"}));
    peer.send(json!({"type": "alerts_lagged", "dropped": 2}));

    let next = || soon("an alert event", live.next());
    assert_eq!(next().await, Some(AlertEvent::Reload));
    match next().await {
        Some(AlertEvent::Triggered { trigger }) => assert_eq!(trigger.id, 7),
        other => panic!("{other:?}"),
    }
    match next().await {
        Some(AlertEvent::Changed { alert }) => {
            assert_eq!(alert.state, AlertState::Triggered);
            assert_eq!(alert.condition, crate::AlertCondition::Other);
        }
        other => panic!("{other:?}"),
    }
    let deleted = AlertEvent::Deleted { alert: "a".into() };
    assert_eq!(next().await, Some(deleted));
    assert_eq!(next().await, Some(AlertEvent::Reload));
    client.sign_out().await.unwrap();
    assert_eq!(next().await, None);
}
