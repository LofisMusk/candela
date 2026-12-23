//! The plain REST areas: what is sent, and that the documented answers are read.

use candela_model::Timeframe;
use candela_paper::{AccountConfig, OrderId, OrderModify, OrderRequest};
use rust_decimal::Decimal;
use serde_json::{Value, json};

use super::mock::{Mock, Seen};
use super::signed_in;
use super::topics::summary;
use crate::{
    AlertChange, AlertCondition, AlertExpiry, AlertFrequency, CalendarRequest, CalendarSourceState,
    Channel, EarningsState, ErrorCode, ImportedEntry, JournalEntryInput, JournalFilter, NewAlert,
    PaperImportRequest, PaperImportTarget, PushRegistration, SkipReason,
};

pub(super) fn config() -> AccountConfig {
    AccountConfig::new("USD", Decimal::new(100_000, 0))
}

pub(super) fn alert() -> Value {
    json!({
        "id": "a", "name": "", "symbol": "BINANCE:BTCUSDT", "timeframe": "60",
        "condition": {"type": "crossing", "value": 65000.5}, "frequency": "once_per_bar",
        "message": "", "channels": ["ntfy", "carrier_pigeon"], "state": "active", "error": null,
        "expires_at": null, "trigger_count": 0, "last_triggered_at": null, "libraries": [],
        "created_at": 1, "updated_at": 1,
    })
}

/// The last request, as method, path with query, and body.
fn last(mock: &Mock) -> (String, String, Value) {
    let Seen {
        method, uri, body, ..
    } = mock.inner().seen.last().unwrap().clone();
    let path = uri.strip_prefix("/api/v1").unwrap().to_owned();
    (method, path, body)
}

fn sent(method: &str, path: &str, body: Value) -> (String, String, Value) {
    (method.into(), path.into(), body)
}

#[tokio::test]
async fn paper_accounts_and_orders() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let account = json!({
        "id": "acc", "name": "Main", "created_at": 1, "config": config(),
        "summary": summary("100000.10"), "positions": [], "orders": [],
    });
    mock.answer("/paper/accounts", 201, &account);
    let created = client
        .create_paper_account("Main".into(), config())
        .await
        .unwrap();
    assert_eq!(created.summary.equity, Decimal::new(10_000_010, 2));
    let body = json!({"name": "Main", "config": config()});
    assert_eq!(last(&mock), sent("POST", "/paper/accounts", body));

    // Amounts travel as text, never as floating point numbers.
    mock.answer("/paper/accounts/acc/deposit", 200, &account);
    let amount = Decimal::new(1, 8);
    client.deposit("acc".into(), amount, None).await.unwrap();
    assert_eq!(last(&mock).2["amount"], "0.00000001");

    let request = json!({
        "symbol": "BINANCE:BTCUSDT", "side": "buy", "quantity": "0.5",
        "kind": {"type": "limit", "limit_price": "64000.1"},
    });
    let request: OrderRequest = serde_json::from_value(request).unwrap();
    let mut engine = candela_paper::Engine::new(config(), 1).unwrap();
    let symbol = request.symbol.clone();
    let spec = json!({"tick_size": "0.1"});
    let spec = serde_json::from_value(spec).unwrap();
    engine.register_symbol(symbol.clone(), spec, 2).unwrap();
    let id = engine.place_order(request.clone(), 2).unwrap();
    let order = engine.account().order(id).unwrap().clone();
    let order_json = serde_json::to_value(&order).unwrap();
    mock.answer("/paper/accounts/acc/orders", 201, &order_json);
    let placed = client.place_order("acc".into(), request).await.unwrap();
    assert_eq!(placed, order);
    assert_eq!(last(&mock).2["kind"]["limit_price"], "64000.1");

    mock.answer("/paper/accounts/acc/orders/3", 200, &order_json);
    let change: OrderModify = serde_json::from_value(json!({"limit_price": "1.5"})).unwrap();
    client
        .modify_order("acc".into(), OrderId(3), change)
        .await
        .unwrap();
    let (method, path, body) = last(&mock);
    assert_eq!(
        (method.as_str(), path.as_str()),
        ("PATCH", "/paper/accounts/acc/orders/3")
    );
    assert_eq!(body["limit_price"], "1.5");

    let refused = client.close_position("acc".into(), symbol).await;
    assert_eq!(refused.unwrap_err().code(), Some(ErrorCode::NotFound));
    let (method, path, _) = last(&mock);
    let path = path.replace("%3A", ":");
    assert_eq!(
        (method.as_str(), path.as_str()),
        (
            "POST",
            "/paper/accounts/acc/positions/BINANCE:BTCUSDT/close"
        )
    );

    let page =
        json!({"events": [{"seq": 9, "time": 1, "event": {"type": "new_kind"}}], "next_before": 9});
    mock.answer("/paper/accounts/acc/events", 200, &page);
    let page = client
        .paper_events("acc".into(), Some(20), Some(1))
        .await
        .unwrap();
    assert!(page.events.is_empty() && page.next_before == Some(9));
    assert_eq!(
        last(&mock).1,
        "/paper/accounts/acc/events?before=20&limit=1"
    );
}

#[tokio::test]
async fn journal_attachments_are_uploaded_again_after_an_expired_token() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let attachment = json!({
        "id": "att", "entry_id": "e", "file_name": "a\"b.png", "content_type": "image/png",
        "size": 6, "sha256": "00", "created_at": 1,
    });
    mock.answer("/journal/entries/e/attachments", 201, &attachment);
    mock.expire_access();
    let bytes = b"\x89PNG\r\n".to_vec();
    let stored = client
        .add_journal_attachment("e".into(), "a\"b.png".into(), bytes.clone())
        .await
        .unwrap();
    assert_eq!(stored.id, "att");
    let uploads = mock.seen("/attachments");
    assert_eq!(uploads.len(), 2);
    assert_eq!(uploads[0].raw, uploads[1].raw);
    let kind = uploads[1].headers["content-type"].to_str().unwrap();
    let boundary = kind.strip_prefix("multipart/form-data; boundary=").unwrap();
    let mut expected = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a%22b.png\"\r\n\
         Content-Type: application/octet-stream\r\n\r\n"
    )
    .into_bytes();
    expected.extend_from_slice(&bytes);
    expected.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    assert_eq!(uploads[1].raw, expected);

    let headers = vec![("content-type", "image/png".to_owned())];
    mock.answer_raw(
        "/journal/entries/e/attachments/att",
        200,
        headers,
        bytes.clone(),
    );
    let read = client.journal_attachment("e".into(), "att".into()).await;
    assert_eq!(read, Ok(bytes));
}

#[tokio::test]
async fn journal_entries() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let entry = json!({
        "id": "e", "account_id": "acc", "fill_ids": [1, 2], "symbol": "BINANCE:BTCUSDT",
        "side": "long", "title": "T", "notes": "", "tags": ["x"], "rating": 4, "setup": null,
        "mistakes": [], "created_at": 1, "updated_at": 2, "attachments": [],
    });
    mock.answer(
        "/journal/entries",
        200,
        &json!({"entries": [entry], "total": 1}),
    );
    let filter = JournalFilter {
        tag: Some("a b&c".into()),
        limit: Some(10),
        ..JournalFilter::default()
    };
    let page = client.journal_entries(filter).await.unwrap();
    assert_eq!(
        (page.total, page.entries[0].fill_ids.as_slice()),
        (1, [1, 2].as_slice())
    );
    assert_eq!(last(&mock).1, "/journal/entries?tag=a+b%26c&limit=10");

    mock.answer("/journal/entries", 201, &entry);
    let input = JournalEntryInput {
        title: "T".into(),
        ..JournalEntryInput::default()
    };
    client.create_journal_entry(input).await.unwrap();
    assert_eq!(last(&mock).2["title"], "T");
}

#[tokio::test]
async fn alerts_tell_no_change_from_no_end() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    mock.answer("/alerts", 201, &alert());
    let new = NewAlert {
        symbol: "BINANCE:BTCUSDT".parse().unwrap(),
        timeframe: Timeframe::Minutes(60),
        condition: AlertCondition::MovingUp {
            percent: 2.5,
            bars: 3,
        },
        frequency: AlertFrequency::OncePerBar,
        name: String::new(),
        message: String::new(),
        channels: None,
        expires_at: None,
    };
    let created = client.create_alert(new.clone()).await.unwrap();
    assert_eq!(created.channels, [Channel::Ntfy, Channel::Other]);
    let body = last(&mock).2;
    assert_eq!(
        body["condition"],
        json!({"type": "moving_up", "percent": 2.5, "bars": 3})
    );
    assert_eq!(body["timeframe"], "60");

    mock.answer("/alerts/a", 200, &alert());
    let change = AlertChange {
        name: Some("N".into()),
        ..AlertChange::default()
    };
    client.update_alert("a".into(), change).await.unwrap();
    assert_eq!(
        last(&mock),
        sent("PATCH", "/alerts/a", json!({"name": "N"}))
    );
    for (expiry, wire) in [
        (AlertExpiry::Never, Value::Null),
        (AlertExpiry::At { time: 5 }, json!(5)),
    ] {
        let change = AlertChange {
            expires_at: Some(expiry),
            ..AlertChange::default()
        };
        client.update_alert("a".into(), change).await.unwrap();
        assert_eq!(last(&mock).2, json!({ "expires_at": wire }));
    }

    // What this version does not know is never sent back.
    let requests = mock.inner().seen.len();
    let unknown = NewAlert {
        condition: AlertCondition::Other,
        ..new
    };
    assert!(client.create_alert(unknown).await.is_err());
    let test = client.test_notification(Some(vec![Channel::Other])).await;
    assert!(test.is_err());
    assert_eq!(mock.inner().seen.len(), requests);
}

#[tokio::test]
async fn templates_use_versions() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let template = json!({"id": "t", "name": "N", "version": 4, "updated_at": 1, "indicators": [{"uid": "u"}]});
    mock.answer("/indicator-templates/t", 200, &template);
    let saved = client
        .update_indicator_template("t".into(), 3, "N".into(), None)
        .await
        .unwrap();
    assert_eq!((saved.version, saved.indicators.len()), (4, 1));
    let seen = mock.inner().seen.last().unwrap().clone();
    assert_eq!(seen.headers["if-match"], "\"3\"");
    // Without `indicators` they stay.
    assert_eq!(seen.body, json!({"name": "N"}));

    let list = json!({"templates": [{"id": "d", "kind": "trend_line", "name": "N", "version": 1,
                                     "updated_at": 1, "settings": {"style": {"width": 2}}}]});
    mock.answer("/drawing-templates", 200, &list);
    let list = client
        .drawing_templates(Some("trend_line".into()))
        .await
        .unwrap();
    assert_eq!(list[0].settings["style"]["width"], 2);
    assert_eq!(last(&mock).1, "/drawing-templates?kind=trend_line");
    mock.answer_raw("/drawing-templates/d", 204, vec![], vec![]);
    client.delete_drawing_template("d".into(), 1).await.unwrap();
}

#[tokio::test]
async fn libraries_and_community_scripts() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let resolved = json!({"libraries": [{"path": "a/B/1", "source": "s"}],
                          "errors": [{"path": "a/C/1", "message": "no"}]});
    mock.answer("/libraries/resolve", 200, &resolved);
    let paths = vec!["a/B/1".to_owned(), "a/C/1".to_owned()];
    let resolved = client.resolve_libraries(paths.clone()).await.unwrap();
    assert_eq!(resolved.libraries[0].source, "s");
    assert_eq!(last(&mock).2, json!({ "imports": paths }));

    let script = json!({"id": "c", "title": "T", "description": "", "author": "a", "kind": "strategy",
                        "version": 2, "created_at": 1, "updated_at": 1, "mine": false,
                        "published": true, "source": "x"});
    mock.answer("/community/scripts/c", 200, &script);
    let script = client.community_script("c".into()).await.unwrap();
    assert_eq!(
        (script.summary.title.as_str(), script.source.as_str()),
        ("T", "x")
    );
    assert_eq!(client.script_publication("never".into()).await, Ok(None));
}

#[tokio::test]
async fn notification_settings_keep_the_topic_secret() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let settings = json!({
        "ntfy": {"enabled": true, "available": true, "server_url": "https://ntfy.example",
                 "topic": "s3cret", "subscribe_url": "https://ntfy.example/s3cret"},
        "web_push": {"enabled": true, "available": true, "subscriptions": 1},
        "unified_push": {"enabled": false, "available": true, "subscriptions": 0},
        "email": {"enabled": false, "available": true, "address": "ada@example.org"},
    });
    mock.answer("/notifications/settings", 200, &settings);
    let settings = client.notification_settings().await.unwrap();
    assert_eq!(settings.ntfy.topic, "s3cret");
    assert!(!format!("{settings:?}").contains("s3cret"));
    let device = PushRegistration {
        kind: Channel::UnifiedPush,
        endpoint: "https://push.example/s3cret".into(),
        p256dh: "key".into(),
        auth: "s3cret".into(),
        label: None,
    };
    assert!(!format!("{device:?}").contains("s3cret"));
    let stored = json!({"id": "p", "kind": "unified_push", "push_service": "https://push.example",
                        "label": null, "created_at": 1, "last_success_at": null});
    mock.answer("/notifications/subscriptions", 201, &stored);
    client.register_push(device).await.unwrap();
    let body = json!({"kind": "unified_push", "endpoint": "https://push.example/s3cret",
                      "keys": {"p256dh": "key", "auth": "s3cret"}, "label": null});
    assert_eq!(last(&mock).2, body);
    let report =
        json!({"channels": [{"channel": "email", "status": "skipped", "reason": "disabled"}]});
    mock.answer("/notifications/test", 200, &report);
    let report = client.test_notification(None).await.unwrap();
    assert_eq!(report.channels[0].reason, Some(SkipReason::Disabled));
}

#[tokio::test]
async fn the_calendar_says_what_is_missing() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let calendar = json!({
        "from": "2026-12-21", "to": "2026-12-27",
        "events": [{"id": "x", "kind": "release", "title": "CPI", "detail": null, "region": "us",
                    "importance": "high", "time": null, "date": "2026-12-22", "source": "bls"}],
        "sources": [{"id": "bls", "name": "BLS", "url": "https://bls.gov", "state": "paused",
                     "updated_at": null, "failing_since": null, "covers_until": null, "ends_soon": false}],
        "earnings": {"state": "no_key", "source_name": "Finnhub", "source_url": "https://finnhub.io",
                     "updated_at": null, "items": []},
    });
    mock.answer("/calendar", 200, &calendar);
    let request = CalendarRequest {
        from: "2026-12-21".into(),
        to: "2026-12-27".into(),
        releases: true,
        speeches: false,
        earnings: true,
    };
    let calendar = client.calendar(request).await.unwrap();
    assert_eq!(calendar.sources[0].state, CalendarSourceState::Other);
    assert_eq!(calendar.earnings.unwrap().state, EarningsState::NoKey);
    let path = last(&mock).1.replace("%2C", ",");
    assert_eq!(
        path,
        "/calendar?from=2026-12-21&to=2026-12-27&kinds=macro,earnings"
    );
}

#[tokio::test]
async fn imports() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let list = json!({
        "entries": [{"type": "section", "title": "Crypto"},
                    {"type": "symbol", "line": 2, "source": "BITSTAMP:BTCUSD",
                     "symbol": "COINBASE:BTC-USD", "substitute": true}],
        "skipped": [{"line": 3, "text": "X", "reason": "unknown"}], "duplicates": 0,
    });
    mock.answer("/imports/watchlist", 200, &list);
    let list = client.read_watchlist_file("…".into()).await.unwrap();
    assert!(matches!(
        &list.entries[1],
        ImportedEntry::Symbol {
            substitute: true,
            ..
        }
    ));

    let report = json!({
        "target": "new_account", "account": null, "conflict": null, "orders": 2,
        "already_imported": 0, "not_executed": 0, "skipped_total": 0, "skipped": [], "warnings": [],
        "currency": "USD", "leverage": "1", "balance_before": "100000", "balance_after": "100010.25",
        "realized_pnl": "10.25", "commission": "0", "first_at": 1, "last_at": 2,
        "symbols": [], "positions": [],
    });
    mock.answer("/imports/paper/preview", 200, &report);
    let request = PaperImportRequest {
        content: "csv".into(),
        timezone: "Europe/Warsaw".into(),
        name: None,
        starting_balance: Some(Decimal::new(100_000, 0)),
    };
    let report = client.preview_paper_import(request).await.unwrap();
    assert_eq!(report.target, PaperImportTarget::NewAccount);
    assert_eq!(report.realized_pnl, Decimal::new(1025, 2));
    assert_eq!(last(&mock).2["starting_balance"], "100000");
}
