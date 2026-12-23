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

use candela_client::{
    BarsRequest, Client, ClientConfig, Error, ErrorCode, LogoRequest, MarketEvent,
    MarketSubscription, MemoryTokenStore, PasskeyScreen, TokenStore,
};
use candela_model::{Symbol, Timeframe};

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

fn client(store: &Arc<MemoryTokenStore>) -> Client {
    Client::new(ClientConfig {
        server: env("CANDELA_TEST_SERVER").parse().unwrap(),
        user_agent: "Candela/live-test".into(),
        token_store: store.clone(),
    })
    .unwrap()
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
