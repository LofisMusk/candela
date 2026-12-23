use candela_model::{InstrumentKind, Symbol, Timeframe};
use serde_json::json;

use super::mock::Mock;
use super::signed_in;
use crate::{
    BarsRequest, Error, ErrorCode, KeyEnvironment, Logo, LogoRequest, ProviderKey, ProviderKeyKind,
    ProviderPurpose, Realtime,
};

fn symbol(s: &str) -> Symbol {
    s.parse().unwrap()
}

#[tokio::test]
async fn loads_bars() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    mock.answer(
        "/bars",
        200,
        &json!({
            "symbol": "ALPACA:AAPL", "source": "YAHOO:AAPL", "timeframe": "60",
            "bars": [{"time": 1_765_200_600_000_i64, "open": 1.0, "high": 2.5, "low": 0.5, "close": 2, "volume": 10}],
        }),
    );
    let request = BarsRequest {
        symbol: symbol("ALPACA:AAPL"),
        timeframe: Timeframe::Minutes(60),
        from: None,
        to: Some(1_765_300_000_000),
        limit: Some(500),
    };
    let bars = client.bars(request.clone()).await.unwrap();
    assert_eq!(bars.source, symbol("YAHOO:AAPL"));
    assert_eq!(bars.timeframe, Timeframe::Minutes(60));
    assert_eq!(
        (bars.bars[0].time, bars.bars[0].close),
        (1_765_200_600_000, 2.0)
    );
    assert_eq!(
        mock.seen("/bars")[0].uri,
        "/api/v1/bars?symbol=ALPACA%3AAAPL&timeframe=60&to=1765300000000&limit=500"
    );

    mock.answer(
        "/bars",
        402,
        &json!({"code": "databento_budget_exceeded", "title": "Budget used up", "detail": "0.10 USD left"}),
    );
    let err = client.bars(request).await.unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::DatabentoBudgetExceeded));
    assert_eq!(err.user_message(), "0.10 USD left");
    assert!(!err.is_transient());
}

#[tokio::test]
async fn searches_and_resolves_symbols() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let instrument = json!({
        "symbol": "CME:NQ1!", "name": "E-mini Nasdaq-100", "kind": "futures", "exchange": "CME",
        "currency": "USD", "tick_size": 0.25, "timezone": "America/Chicago", "session": "1700-1600:23456",
    });
    mock.answer("/symbols", 200, &json!([instrument]));
    let hits = client.search_symbols("nq & co".into(), None).await.unwrap();
    assert_eq!(hits[0].kind, InstrumentKind::Futures);
    assert_eq!(mock.seen("/symbols")[0].uri, "/api/v1/symbols?q=nq+%26+co");

    mock.answer(
        "/symbols/resolve",
        200,
        &json!({
            "symbol": "CME:NQ1!", "source": "YAHOO:NQ=F",
            "realtime": {"type": "delayed", "minutes": 10}, "instrument": instrument,
        }),
    );
    let info = client.resolve_symbol(symbol("CME:NQ1!")).await.unwrap();
    assert_eq!(info.realtime, Realtime::Delayed { minutes: 10 });
    assert_eq!(info.source, symbol("YAHOO:NQ=F"));
    assert_eq!(info.instrument.tick_size, 0.25);
}

#[tokio::test]
async fn an_unreadable_answer_is_an_error() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    mock.answer("/symbols", 200, &json!({"unexpected": true}));
    let err = client.search_symbols("x".into(), None).await.unwrap_err();
    assert!(matches!(err, Error::InvalidResponse { .. }));
}

#[tokio::test]
async fn loads_logos() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let request = LogoRequest {
        symbol: symbol("YAHOO:SAN"),
        free_only: true,
        exchange: Some("NYSE".into()),
    };

    let headers = |ty: &str, cache: &str| {
        vec![
            ("content-type", ty.to_owned()),
            ("cache-control", cache.to_owned()),
        ]
    };
    mock.answer_raw(
        "/logos",
        200,
        headers("image/png", "private, max-age=604800"),
        vec![1, 2],
    );
    assert_eq!(
        client.logo(request.clone()).await.unwrap(),
        Logo::Image {
            content_type: "image/png".into(),
            bytes: vec![1, 2],
            max_age_secs: 604_800
        }
    );
    assert_eq!(
        mock.seen("/logos")[0].uri,
        "/api/v1/logos?symbol=YAHOO%3ASAN&exchange=NYSE&free_only=true"
    );

    let url = "https://api.elbstream.com/logos/symbol/SAN.NYSE?format=png&size=128";
    let external = json!({"url": url, "source": "elbstream"});
    mock.answer("/logos", 200, &external);
    assert_eq!(
        client.logo(request.clone()).await.unwrap(),
        Logo::External { url: url.into() }
    );
    mock.answer("/logos", 200, &json!({"url": "https://evil.example/x.png"}));
    assert_eq!(
        client.logo(request.clone()).await.unwrap(),
        Logo::Missing { max_age_secs: 0 }
    );
    let cache = vec![("cache-control", "private, max-age=21600".to_owned())];
    mock.answer_raw("/logos", 204, cache, vec![]);
    assert_eq!(
        client.logo(request).await.unwrap(),
        Logo::Missing {
            max_age_secs: 21_600
        }
    );
}

#[tokio::test]
async fn manages_provider_keys() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let stored = json!({
        "provider": "ALPACA", "key_hint": "PKAB…7Q2X", "environment": "paper", "updated_at": 5,
    });
    mock.answer(
        "/providers",
        200,
        &json!([
            {"id": "ALPACA", "name": "Alpaca", "purpose": "market_data", "available": true,
             "accepts_keys": true, "requires_keys": true, "key_kind": "pair",
             "key_url": "https://alpaca.markets", "credentials": stored},
            {"id": "NEW", "name": "New", "purpose": "news", "available": false,
             "accepts_keys": false, "requires_keys": false, "key_kind": "oauth",
             "key_url": null, "credentials": null},
        ]),
    );
    let providers = client.providers().await.unwrap();
    assert_eq!(providers[0].key_kind, ProviderKeyKind::Pair);
    let credentials = providers[0].credentials.as_ref().unwrap();
    assert_eq!(credentials.environment, KeyEnvironment::Paper);
    assert_eq!(providers[1].purpose, ProviderPurpose::Other);
    assert_eq!(providers[1].key_kind, ProviderKeyKind::Other);

    let alpaca = || "ALPACA".to_owned();
    assert_eq!(client.provider_credentials(alpaca()).await, Ok(None));
    mock.answer("/providers/ALPACA/credentials", 200, &stored);
    let key = ProviderKey {
        key_id: Some("PKAB".into()),
        secret: "s".into(),
        environment: Some(KeyEnvironment::Paper),
    };
    let saved = client.save_provider_key(alpaca(), key).await.unwrap();
    assert_eq!(saved.key_hint, "PKAB…7Q2X");
    client.delete_provider_key(alpaca()).await.unwrap();
    let sent = mock.seen("/providers/ALPACA/credentials");
    assert_eq!(
        sent[1].body,
        json!({"key_id": "PKAB", "secret": "s", "environment": "paper"})
    );
    assert_eq!(sent[2].method, "DELETE");
}
