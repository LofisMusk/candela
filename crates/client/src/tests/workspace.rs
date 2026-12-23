use serde_json::{Value, json};

use super::mock::Mock;
use super::sync::{Dir, client_in, puts, subscribed, until};
use super::{signed_in, soon};
use crate::{DocumentEvent, Layout, SyncStatus, Watchlist, WatchlistEntry};

const LIST: &str = "watchlists/default";
const LAYOUT: &str = "layouts/default";

fn symbol(name: &str) -> WatchlistEntry {
    WatchlistEntry::Symbol {
        symbol: name.parse().unwrap(),
    }
}

fn section(title: &str) -> WatchlistEntry {
    WatchlistEntry::Section {
        title: title.into(),
    }
}

fn item(name: &str) -> Value {
    json!({"type": "symbol", "symbol": name})
}

async fn changed(list: &Watchlist) {
    soon("a change", async {
        while list.next().await.expect("open") != DocumentEvent::Changed {}
    })
    .await;
}

async fn layout_changed(layout: &Layout) {
    soon("a change", async {
        while layout.next().await.expect("open") != DocumentEvent::Changed {}
    })
    .await;
}

#[tokio::test]
async fn defaults_are_shown_but_not_stored() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let workspace = client.workspace().await.unwrap();
    let (list, layout) = (workspace.watchlist(), workspace.layout());
    until("the answers", || {
        list.status() == SyncStatus::Saved && layout.status() == SyncStatus::Saved
    })
    .await;
    let mut entries = list.entries();
    assert_eq!((entries.len(), &entries[0]), (11, &section("Crypto")));
    let mut document = layout.layout();
    assert_eq!(document["charts"][0]["timeframe"], "1D");

    // Nothing changed: nothing to store.
    list.edit(entries.clone());
    layout.edit(document.clone());
    assert!(workspace.flush().await);
    assert!(mock.inner().documents.is_empty());

    entries.truncate(2);
    list.edit(entries.clone());
    document["charts"][0]["timeframe"] = "60".into();
    layout.edit(document.clone());
    assert!(workspace.flush().await);
    assert_eq!(list.entries(), entries);
    let stored = mock.document(LIST).unwrap().content;
    let items = json!([{"type": "section", "title": "Crypto"}, item("BINANCE:BTCUSDT")]);
    assert_eq!(stored, Some(items));
    assert_eq!(mock.document(LAYOUT).unwrap().content, Some(document));
    assert_eq!(puts(&mock, LIST)[0].0, "\"0\"");
}

#[tokio::test]
async fn the_first_change_on_two_devices_is_one_change_of_the_default_each() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let workspace = client.workspace().await.unwrap();
    let list = workspace.watchlist();
    until("the answer", || list.status() == SyncStatus::Saved).await;
    // The other device keeps two symbols of the default and adds one.
    let theirs = json!([
        item("BINANCE:BTCUSDT"),
        item("ALPACA:AAPL"),
        item("ALPACA:AMD")
    ]);
    mock.inner().write(LIST, Some(theirs));
    let mut mine = list.entries();
    mine.retain(|entry| *entry != symbol("ALPACA:AAPL"));
    mine.push(symbol("COINBASE:BTC-USD"));
    list.edit(mine);
    assert!(workspace.flush().await);
    let both = [
        symbol("BINANCE:BTCUSDT"),
        symbol("ALPACA:AMD"),
        symbol("COINBASE:BTC-USD"),
    ];
    let mut merged = list.entries();
    merged.sort_by_key(|entry| both.iter().position(|b| b == entry));
    assert_eq!(merged, both);
}

#[tokio::test]
async fn what_a_newer_app_wrote_stays() {
    let mock = Mock::start().await;
    let note = json!({"type": "note", "text": "n"});
    let coloured = json!({"type": "symbol", "symbol": "ALPACA:AAPL", "color": "red"});
    let strange = item("binance:btcusdt?");
    let stored = json!([coloured, note, item("ALPACA:SPY"), strange]);
    mock.inner().write(LIST, Some(stored));
    let (client, _) = signed_in(&mock).await;
    let workspace = client.workspace().await.unwrap();
    let list = workspace.watchlist();
    let peer = subscribed(&mock, "workspace").await;
    changed(&list).await;
    assert_eq!(
        list.entries()[..2],
        [symbol("ALPACA:AAPL"), symbol("ALPACA:SPY")]
    );

    // A change of another device comes while the user edits: both count.
    let theirs = json!([
        coloured,
        note,
        item("ALPACA:SPY"),
        strange,
        item("ALPACA:AMD")
    ]);
    let version = mock.inner().write(LIST, Some(theirs));
    let notice = json!({"type": "workspace_changed", "kind": "watchlist", "id": "default",
                        "version": version, "deleted": false});
    peer.send(notice);
    changed(&list).await;
    let mut mine = vec![section("New\n"), symbol("ALPACA:AAPL")];
    mine.push(symbol("ALPACA:AAPL"));
    // As shown before the notice: SPY was removed, AMD is not on the screen yet.
    list.edit(mine);
    assert!(workspace.flush().await);
    let items = mock.document(LIST).unwrap().content.unwrap();
    let has = |entry: &Value| items.as_array().unwrap().contains(entry);
    assert!(
        has(&note) && has(&coloured) && has(&item("ALPACA:AMD")),
        "{items}"
    );
    assert!(has(&json!({"type": "section", "title": "New "})), "{items}");
    assert!(!has(&item("ALPACA:SPY")), "{items}");
}

#[tokio::test]
async fn layouts_merge_by_chart_and_indicator() {
    let mock = Mock::start().await;
    let chart = |timeframe: &str, length: i64| {
        json!({"version": 1, "grid": {"kind": "single", "charts": ["default"]}, "charts": [
            {"id": "default", "symbol": "BINANCE:BTCUSDT", "timeframe": timeframe, "later": true,
             "indicators": [{"uid": "u", "ref": {"kind": "builtin", "id": "rsi"}, "inputs": {"0": length}}]}
        ]})
    };
    mock.inner().write(LAYOUT, Some(chart("60", 14)));
    let (client, _) = signed_in(&mock).await;
    let workspace = client.workspace().await.unwrap();
    let layout = workspace.layout();
    layout_changed(&layout).await;
    let mut mine = layout.layout();
    mock.inner().write(LAYOUT, Some(chart("60", 21)));
    mine["charts"][0]["timeframe"] = "5".into();
    layout.edit(mine);
    assert!(workspace.flush().await);
    assert_eq!(layout.layout(), chart("5", 21));
    assert_eq!(mock.document(LAYOUT).unwrap().content, Some(chart("5", 21)));
}

#[tokio::test]
async fn a_newer_layout_format_is_neither_shown_nor_overwritten() {
    let (mock, dir) = (Mock::start().await, Dir::new());
    let old =
        json!({"version": 1, "grid": {}, "charts": [{"id": "default", "symbol": "ALPACA:SPY"}]});
    mock.inner().write(LAYOUT, Some(old.clone()));
    let client = client_in(&mock, &dir.0).await;
    let layout = client.workspace().await.unwrap().layout();
    layout_changed(&layout).await;
    client.shut_down().await;

    let new = json!({"version": 2, "surprise": true});
    mock.inner().write(LAYOUT, Some(new.clone()));
    let client = client_in(&mock, &dir.0).await;
    let workspace = client.workspace().await.unwrap();
    let layout = workspace.layout();
    until("the status", || layout.status() == SyncStatus::Newer).await;
    assert_eq!(layout.layout(), old);
    let mut mine = old;
    mine["charts"][0]["symbol"] = "ALPACA:AMD".into();
    layout.edit(mine);
    assert!(!workspace.flush().await);
    assert_eq!(mock.document(LAYOUT).unwrap().content, Some(new));
    assert_eq!(puts(&mock, LAYOUT), []);
}

/// A layout with these indicators on its one chart.
fn with_indicators(indicators: &Value) -> Value {
    json!({"version": 1, "grid": {"kind": "single", "charts": ["default"]}, "charts": [
        {"id": "default", "symbol": "BINANCE:BTCUSDT", "timeframe": "1D", "indicators": indicators}
    ]})
}

#[tokio::test]
async fn an_indicator_without_optional_fields_can_be_removed() {
    let mock = Mock::start().await;
    let rsi = json!({"uid": "u", "ref": {"kind": "builtin", "id": "rsi"}, "later": 1});
    let strange = json!({"uid": "s", "ref": {"kind": "from_the_future"}});
    let stored = with_indicators(&json!([rsi, strange]));
    mock.inner().write(LAYOUT, Some(stored));
    let (client, _) = signed_in(&mock).await;
    let workspace = client.workspace().await.unwrap();
    let layout = workspace.layout();
    layout_changed(&layout).await;

    // Another app writes the default of a field down and adds an indicator: that
    // is no change of the one that is removed here.
    let mut written = rsi.clone();
    written["visible"] = true.into();
    let ema = json!({"uid": "e", "ref": {"kind": "builtin", "id": "ema"}});
    let theirs = with_indicators(&json!([written, strange, ema]));
    let mut mine = layout.layout();
    mock.inner().write(LAYOUT, Some(theirs));
    mine["charts"][0]["indicators"] = json!([strange]);
    layout.edit(mine);
    assert!(workspace.flush().await);
    let kept = with_indicators(&json!([strange, ema]));
    assert_eq!(mock.document(LAYOUT).unwrap().content, Some(kept));
}

#[tokio::test]
async fn the_volume_can_be_removed_before_the_layout_has_come() {
    let mock = Mock::start().await;
    mock.inner().broken = Some((503, "internal"));
    let (client, _) = signed_in(&mock).await;
    let workspace = client.workspace().await.unwrap();
    let layout = workspace.layout();
    // The default is on the screen, and the user removes its volume.
    let mut mine = layout.layout();
    mine["charts"][0]["indicators"] = json!([]);
    layout.edit(mine);
    let rsi = json!({"uid": "u", "ref": {"kind": "builtin", "id": "rsi"}});
    let volume = json!({"uid": "$volume", "ref": {"kind": "volume"}});
    let stored = with_indicators(&json!([volume, rsi]));
    mock.inner().write(LAYOUT, Some(stored));
    mock.inner().broken = None;
    assert!(workspace.flush().await);
    let merged = mock.document(LAYOUT).unwrap().content.unwrap();
    assert_eq!(merged["charts"][0]["indicators"], json!([rsi]));
}
