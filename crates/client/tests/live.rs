//! Against a real `candela-server`. Needs a server of your own (never a shared
//! one) with a verified test account, and internet access for Binance's data:
//!
//! ```bash
//! CANDELA_TEST_SERVER=http://localhost:8097 CANDELA_TEST_USER=… CANDELA_TEST_PASSWORD=… \
//!     cargo test -p candela-client --test live -- --ignored
//! ```

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use candela_client::candela_paper::{AccountConfig, OrderRequest};
use candela_client::{
    AccountEvent, AlertChange, AlertCondition, AlertEvent, AlertFrequency, BarsRequest,
    CalendarRequest, Client, ClientConfig, CommunityFilter, Error, ErrorCode, JournalEntryInput,
    JournalFilter, LogoRequest, MarketEvent, MarketSubscription, MemoryTokenStore, NewAlert,
    NotificationChange, PaperImportRequest, PasskeyScreen, SyncStatus, TokenStore, WatchlistEntry,
};
use candela_model::{Symbol, Timeframe};
use rust_decimal::Decimal;
use serde_json::{Value, json};

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

fn client(store: &Arc<MemoryTokenStore>) -> Client {
    Client::new(ClientConfig {
        server: env("CANDELA_TEST_SERVER").parse().unwrap(),
        user_agent: "Candela/live-test".into(),
        token_store: store.clone(),
        data_dir: None,
    })
    .unwrap()
}

/// Another device of the test account.
async fn device() -> Client {
    let client = client(&Arc::new(MemoryTokenStore::new()));
    client
        .sign_in(env("CANDELA_TEST_USER"), env("CANDELA_TEST_PASSWORD"))
        .await
        .unwrap();
    client
}

async fn within<T>(what: &str, future: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(20), future)
        .await
        .unwrap_or_else(|_| panic!("no {what}"))
}

async fn until(what: &str, check: impl Fn() -> bool) {
    within(what, async {
        while !check() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
}

/// The first event that `pick` accepts.
async fn wait_for<T>(live: &MarketSubscription, pick: impl Fn(MarketEvent) -> Option<T>) -> T {
    tokio::time::timeout(Duration::from_secs(40), async {
        loop {
            if let Some(found) = pick(live.next().await.expect("the stream ended")) {
                return found;
            }
        }
    })
    .await
    .expect("no such event")
}

#[tokio::test]
#[ignore = "needs a local candela-server and internet access"]
async fn the_whole_way() {
    let store = Arc::new(MemoryTokenStore::new());
    let first = client(&store);
    assert!(!first.server_info().await.unwrap().version.is_empty());
    assert_eq!(first.resume().await, Ok(None));
    let refused = first
        .sign_in(env("CANDELA_TEST_USER"), "not the password".into())
        .await;
    assert_eq!(
        refused.unwrap_err().code(),
        Some(ErrorCode::InvalidCredentials)
    );
    let user = first
        .sign_in(env("CANDELA_TEST_USER"), env("CANDELA_TEST_PASSWORD"))
        .await
        .unwrap();
    assert_eq!(first.me().await.unwrap(), user);

    // The next start: the token rotates, and the old one is gone from the store.
    let before = store.load(first.server().clone()).unwrap();
    first.shut_down().await;
    let client = client(&store);
    assert_eq!(client.resume().await.unwrap(), Some(user));
    let after = store.load(client.server().clone()).unwrap();
    assert!(before.is_some() && after.is_some() && before != after);

    let symbol: Symbol = "BINANCE:BTCUSDT".parse().unwrap();
    let minute = Timeframe::Minutes(1);
    let info = client.resolve_symbol(symbol.clone()).await.unwrap();
    assert_eq!(info.instrument.symbol, symbol);
    let hits = client.search_symbols("BTCUSDT".into(), None).await.unwrap();
    assert!(hits.iter().any(|i| i.symbol == symbol));
    let request = BarsRequest {
        symbol: symbol.clone(),
        timeframe: minute,
        from: None,
        to: None,
        limit: Some(50),
    };
    let bars = client.bars(request).await.unwrap().bars;
    assert_eq!(bars.len(), 50);
    assert!(bars.is_sorted_by_key(|b| b.time));
    let unknown = client
        .resolve_symbol("BINANCE:NOSUCHCOIN".parse().unwrap())
        .await
        .unwrap_err();
    assert_eq!(unknown.code(), Some(ErrorCode::UnknownSymbol));

    let providers = client.providers().await.unwrap();
    assert!(providers.iter().any(|p| p.id == "ALPACA"));
    let alpaca = client.provider_credentials("ALPACA".into()).await;
    assert_eq!(alpaca, Ok(None));
    client
        .logo(LogoRequest {
            symbol: symbol.clone(),
            free_only: true,
            exchange: None,
        })
        .await
        .unwrap();

    // The page for passkeys accepts what the client asks for.
    let attempt = client.begin_passkey_sign_in(PasskeyScreen::SignIn).unwrap();
    let page = reqwest::get(attempt.url()).await.unwrap();
    assert!(page.status() == 200 || page.status() == 503);
    let url = reqwest::Url::parse(&attempt.url()).unwrap();
    let state = url.query_pairs().find(|(k, _)| k == "state").unwrap().1;
    let callback = format!("candela://auth?code=wrong&state={state}");
    let exchanged = client.finish_passkey_sign_in(attempt, callback).await;
    assert_eq!(exchanged.unwrap_err().code(), Some(ErrorCode::InvalidGrant));

    let stream = client.stream();
    let live = stream.subscribe(symbol.clone(), Some(minute));
    let source = wait_for(&live, |e| match e {
        MarketEvent::Subscribed { source, .. } => Some(source),
        _ => None,
    })
    .await;
    assert_eq!(source, symbol);
    let price = wait_for(&live, |e| match e {
        MarketEvent::Trade { tick } => Some(tick.price),
        _ => None,
    })
    .await;
    assert!(price > 0.0);
    let bar = wait_for(&live, |e| match e {
        MarketEvent::Bar { bar, .. } => Some(bar),
        _ => None,
    })
    .await;
    assert_eq!(bar.time % 60_000, 0);
    let nobody = stream.subscribe("BINANCE:NOSUCHCOIN".parse().unwrap(), None);
    let code = wait_for(&nobody, |e| match e {
        MarketEvent::Error { code, .. } => Some(code),
        _ => None,
    })
    .await;
    assert_eq!(code, ErrorCode::UnknownSymbol);

    client.sign_out().await.unwrap();
    while live.next().await.is_some() {}
    assert_eq!(client.me().await, Err(Error::NotSignedIn));
    assert_eq!(store.load(client.server().clone()).unwrap(), None);
    client.shut_down().await;
}

/// Together, since the server allows few sign-ins per minute.
#[tokio::test]
#[ignore = "needs a local candela-server and internet access"]
async fn everything_on_one_device() {
    let client = device().await;
    tokio::join!(
        paper_trading_and_journal(&client),
        alerts_imports_and_the_rest(&client)
    );
    client.sign_out().await.unwrap();
}

async fn paper_trading_and_journal(client: &Client) {
    let config = AccountConfig::new("USD", Decimal::from(100_000));
    let account = client
        .create_paper_account("Live test".into(), config)
        .await
        .unwrap();
    let id = account.id.clone();
    let live = client.stream().account(id.clone());
    within("account state", async {
        while !matches!(live.next().await.unwrap(), AccountEvent::State { .. }) {}
    })
    .await;

    let limit = json!({"symbol": "BINANCE:BTCUSDT", "side": "buy", "quantity": "0.01",
                       "kind": {"type": "limit", "limit_price": "1000.5"}});
    let limit: OrderRequest = serde_json::from_value(limit).unwrap();
    let order = client.place_order(id.clone(), limit.clone()).await.unwrap();
    within("order event", async {
        while !matches!(live.next().await.unwrap(), AccountEvent::Events { .. }) {}
    })
    .await;
    let change = serde_json::from_value(json!({"limit_price": "1001.5"})).unwrap();
    let changed = client.modify_order(id.clone(), order.id, change).await;
    assert!(json!(changed.unwrap()).to_string().contains("1001.5"));
    client.cancel_order(id.clone(), order.id).await.unwrap();
    let gone = client.cancel_order(id.clone(), order.id).await;
    assert!(matches!(gone, Err(Error::Api(_))));

    let market = json!({"symbol": "BINANCE:BTCUSDT", "side": "buy", "quantity": "0.01",
                        "kind": {"type": "market"}});
    let market: OrderRequest = serde_json::from_value(market).unwrap();
    client.place_order(id.clone(), market).await.unwrap();
    within("position", async {
        loop {
            if let AccountEvent::State { account } = live.next().await.unwrap()
                && !account.positions.is_empty()
            {
                break;
            }
        }
    })
    .await;
    let symbol: Symbol = "BINANCE:BTCUSDT".parse().unwrap();
    client.close_position(id.clone(), symbol).await.unwrap();
    within("flat account", async {
        while !client
            .paper_account(id.clone())
            .await
            .unwrap()
            .positions
            .is_empty()
        {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await;
    let fills = client.paper_fills(id.clone(), None, None).await.unwrap();
    assert_eq!(fills.fills.len(), 2);
    let events = client
        .paper_events(id.clone(), None, Some(3))
        .await
        .unwrap();
    assert!(events.events.len() == 3 && events.next_before.is_some());
    let amount = Decimal::new(1, 8);
    let before = client.deposit(id.clone(), amount, None).await.unwrap();
    let after = client.withdraw(id.clone(), amount, None).await.unwrap();
    assert_eq!(before.summary.balance - after.summary.balance, amount);

    let input = JournalEntryInput {
        account_id: Some(id.clone()),
        title: "Live".into(),
        tags: vec!["a b&c".into()],
        ..JournalEntryInput::default()
    };
    let entry = client.create_journal_entry(input).await.unwrap();
    let filter = JournalFilter {
        tag: Some("a b&c".into()),
        ..JournalFilter::default()
    };
    assert_eq!(client.journal_entries(filter).await.unwrap().total, 1);
    // The smallest PNG there is.
    let png =
        b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89".to_vec();
    let file = client
        .add_journal_attachment(entry.id.clone(), "wykres ł.png".into(), png.clone())
        .await
        .unwrap();
    assert_eq!(file.file_name, "wykres ł.png");
    let read = client
        .journal_attachment(entry.id.clone(), file.id.clone())
        .await;
    assert_eq!(read, Ok(png));
    client
        .delete_journal_attachment(entry.id.clone(), file.id)
        .await
        .unwrap();
    client.delete_journal_entry(entry.id).await.unwrap();

    client.delete_paper_account(id).await.unwrap();
    within("deletion", async {
        while live.next().await.unwrap() != AccountEvent::Deleted {}
    })
    .await;
}

async fn alerts_imports_and_the_rest(client: &Client) {
    let live = client.stream().alerts();
    let new = NewAlert {
        symbol: "BINANCE:BTCUSDT".parse().unwrap(),
        timeframe: Timeframe::Minutes(1),
        condition: AlertCondition::GreaterThan { value: 1.0 },
        frequency: AlertFrequency::Once,
        name: "Live".into(),
        message: String::new(),
        channels: None,
        expires_at: None,
    };
    let alert = client.create_alert(new).await.unwrap().id;
    within("trigger", async {
        while !matches!(live.next().await.unwrap(), AlertEvent::Triggered { .. }) {}
    })
    .await;
    let log = client.alert_triggers(alert.clone(), None, None).await;
    assert_eq!(log.unwrap().triggers.len(), 1);
    let change = AlertChange {
        name: Some("Other".into()),
        ..AlertChange::default()
    };
    let changed = client.update_alert(alert.clone(), change).await.unwrap();
    assert_eq!(changed.name, "Other");
    client.resume_alert(alert.clone()).await.unwrap();
    client.pause_alert(alert.clone()).await.unwrap();
    client.delete_alert(alert.clone()).await.unwrap();
    within("deletion", async {
        let deleted = AlertEvent::Deleted { alert };
        while live.next().await.unwrap() != deleted {}
    })
    .await;

    let list = client
        .read_watchlist_file("###Mine,BINANCE:BTCUSDT,NASDAQ:AAPL".into())
        .await
        .unwrap();
    assert_eq!(list.entries.len(), 3);
    let csv = "Symbol,Side,Type,Quantity,Limit price,Stop price,Fill price,Status,Commission,\
               Placing time,Closing time,Order ID,Level ID,Leverage,Margin\n\
               BINANCE:BTCUSDT,Buy,Market,1,,,50000,Filled,1,2026-03-02 13:00:00,\
               2026-03-02 13:00:00,1,,10:1,\n";
    let request = PaperImportRequest {
        content: csv.into(),
        timezone: "Europe/Warsaw".into(),
        name: Some("Imported".into()),
        starting_balance: Some(Decimal::from(100_000)),
    };
    let preview = client.preview_paper_import(request.clone()).await.unwrap();
    let imported = client.import_paper_history(request).await.unwrap();
    assert_eq!((preview.orders, imported.report.orders), (1, 1));
    let account = imported.account.unwrap().id;
    client.delete_paper_account(account).await.unwrap();

    let request = CalendarRequest {
        from: "2026-12-21".into(),
        to: "2026-12-27".into(),
        releases: true,
        speeches: true,
        earnings: true,
    };
    assert!(client.calendar(request).await.unwrap().earnings.is_some());
    let change = NotificationChange {
        email: Some(true),
        ..NotificationChange::default()
    };
    let settings = client.update_notification_settings(change).await.unwrap();
    assert!(settings.email.enabled);
    assert!(!client.push_public_key().await.unwrap().is_empty());
    assert!(client.push_subscriptions().await.unwrap().is_empty());
    client.test_notification(None).await.unwrap();

    let rsi = json!({"uid": "u", "ref": {"kind": "builtin", "id": "rsi"}});
    let template = client
        .create_indicator_template("T".into(), vec![rsi])
        .await
        .unwrap();
    let old = client
        .update_indicator_template(template.id.clone(), 9, "U".into(), None)
        .await;
    assert_eq!(old.unwrap_err().code(), Some(ErrorCode::VersionConflict));
    client
        .delete_indicator_template(template.id, template.version)
        .await
        .unwrap();
    let style = json!({"style": {"width": 2}});
    let template = client
        .create_drawing_template("trend_line".into(), "T".into(), style)
        .await
        .unwrap();
    client
        .delete_drawing_template(template.id, template.version)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "needs a local candela-server and internet access"]
async fn documents_on_two_devices() {
    let (one, two) = tokio::join!(device(), device());
    let line = |id: &str, price: f64| json!({"id": id, "kind": "horizontal_line", "points": [{"time": 1_700_000_000_000_i64, "price": price}]});
    let symbol: Symbol = "BINANCE:ETHUSDT".parse().unwrap();
    let (first, second) = tokio::join!(one.drawings(), two.drawings());
    let (first, second) = (first.unwrap(), second.unwrap());
    let (a, b) = (first.open(symbol.clone()), second.open(symbol));
    let ready = || a.status() == SyncStatus::Saved && b.status() == SyncStatus::Saved;
    until("answers", ready).await;
    // Both at once: one of them gets a `412` and merges.
    a.edit(vec![line("a", 0.1)], false);
    b.edit(vec![line("b", 100.0)], false);
    assert_eq!(tokio::join!(first.flush(), second.flush()), (true, true));
    until("both lines", || {
        a.drawings().len() == 2 && a.drawings() == b.drawings()
    })
    .await;

    let (mine, theirs) = tokio::join!(one.scripts(), two.scripts());
    let (mine, theirs) = (mine.unwrap(), theirs.unwrap());
    let source = "//@version=6\nindicator(\"Live\")\nplot(close)";
    let id = mine.create("Live".into(), source.into()).unwrap();
    assert!(mine.flush().await);
    until("the script", || theirs.get(id.clone()).is_some()).await;
    let version = mine.get(id.clone()).unwrap().version;
    let published = one
        .publish_script(id.clone(), version, "Live".into(), String::new())
        .await
        .unwrap();
    let page = two.community_scripts(CommunityFilter::default()).await;
    let found = page.unwrap().scripts;
    assert!(found.iter().any(|s| s.id == published.summary.id));
    one.unpublish_script(id.clone()).await.unwrap();
    theirs.delete(id.clone());
    assert!(theirs.flush().await);
    until("the deletion", || mine.get(id.clone()).is_none()).await;

    let source = "//@version=6\nlibrary(\"LiveLib\")\nexport f(float x) => x";
    let id = mine.create("LiveLib".into(), source.into()).unwrap();
    assert!(mine.flush().await);
    let version = mine.get(id.clone()).unwrap().version;
    let library = one.publish_library(id, version).await.unwrap();
    let path = format!("{}/LiveLib/{}", env("CANDELA_TEST_USER"), library.version);
    let resolved = one.resolve_libraries(vec![path]).await.unwrap();
    assert_eq!((resolved.libraries.len(), resolved.errors.len()), (1, 0));

    let (w1, w2) = tokio::join!(one.workspace(), two.workspace());
    let (w1, w2) = (w1.unwrap(), w2.unwrap());
    let (l1, l2) = (w1.watchlist(), w2.watchlist());
    until("the watchlist", || {
        l1.status() == SyncStatus::Saved && l2.status() == SyncStatus::Saved
    })
    .await;
    let entry = |name: &str| WatchlistEntry::Symbol {
        symbol: name.parse().unwrap(),
    };
    let with = |mut list: Vec<WatchlistEntry>, name: &str| {
        list.push(entry(name));
        list
    };
    l1.edit(with(l1.entries(), "ALPACA:AMD"));
    l2.edit(with(l2.entries(), "ALPACA:INTC"));
    assert_eq!(tokio::join!(w1.flush(), w2.flush()), (true, true));
    until("both symbols", || {
        l1.entries().len() == 13 && l1.entries() == l2.entries()
    })
    .await;
    let (c1, c2) = (w1.layout(), w2.layout());
    until("the layout", || c1.status() == SyncStatus::Saved).await;
    let mut layout: Value = c1.layout();
    layout["charts"][0]["timeframe"] = "60".into();
    c1.edit(layout.clone());
    assert!(w1.flush().await);
    until("the layout there", || c2.layout() == layout).await;
    tokio::join!(one.shut_down(), two.shut_down());
}
