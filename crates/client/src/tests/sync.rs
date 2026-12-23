use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use candela_model::Symbol;
use serde_json::{Value, json};

use super::mock::{Mock, PASSWORD, Peer};
use super::{TestStore, quick, signed_in, soon};
use crate::{
    Client, ClientConfig, DocumentEvent, Error, Script, ScriptEvent, ScriptEvents, Scripts,
    SymbolDrawings, SyncStatus,
};

const BTC: &str = "drawings/BINANCE:BTCUSDT";

fn btc() -> Symbol {
    "BINANCE:BTCUSDT".parse().unwrap()
}

fn line(id: &str, price: f64) -> Value {
    json!({"id": id, "kind": "horizontal_line", "points": [{"time": 1, "price": price}], "style": {}})
}

/// Waits until `check` holds.
pub(super) async fn until(what: &str, check: impl Fn() -> bool) {
    soon(what, async {
        while !check() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
}

async fn status(chart: &SymbolDrawings, wanted: SyncStatus) {
    until(&format!("{wanted:?}"), || chart.status() == wanted).await;
}

async fn changed(chart: &SymbolDrawings) {
    soon("a change", async {
        while chart.next().await.expect("open") != DocumentEvent::Changed {}
    })
    .await;
}

pub(super) fn puts(mock: &Mock, path: &str) -> Vec<(String, Value)> {
    mock.inner()
        .seen
        .iter()
        .filter(|r| r.method != "GET" && r.uri.replace("%3A", ":").ends_with(path))
        .map(|r| {
            let tag = r.headers["if-match"].to_str().unwrap().to_owned();
            (tag, r.body.clone())
        })
        .collect()
}

fn gets(mock: &Mock, path: &str) -> usize {
    let inner = mock.inner();
    let mine =
        |r: &&super::mock::Seen| r.method == "GET" && r.uri.replace("%3A", ":").ends_with(path);
    inner.seen.iter().filter(mine).count()
}

/// A socket that accepted the subscription `op`.
pub(super) async fn subscribed(mock: &Mock, op: &str) -> Peer {
    let mut peer = mock.live_socket().await;
    accept(&mut peer, op).await;
    peer
}

async fn accept(peer: &mut Peer, op: &str) {
    let message = peer.recv().await;
    assert_eq!(message["op"], format!("{op}_subscribe"));
    peer.send(json!({"type": format!("{op}_subscribed"), "id": message["id"]}));
}

/// A folder of the test that is gone afterwards.
pub(super) struct Dir(pub(super) PathBuf);

impl Dir {
    pub(super) fn new() -> Self {
        let name = format!("candela-client-{}", crate::random::id().unwrap());
        Self(std::env::temp_dir().join(name))
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) async fn client_in(mock: &Mock, dir: &Path) -> Client {
    let client = Client::with_timing(
        ClientConfig {
            server: mock.url(),
            user_agent: "Candela/test".into(),
            token_store: Arc::new(TestStore::default()),
            data_dir: Some(dir.to_owned()),
        },
        quick(),
    )
    .unwrap();
    client.sign_in("ada".into(), PASSWORD.into()).await.unwrap();
    client
}

#[tokio::test]
async fn changes_are_sent_with_the_version_they_are_based_on() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let chart = client.drawings().await.unwrap().open(btc());
    assert_eq!(chart.drawings(), Vec::<Value>::new());
    status(&chart, SyncStatus::Saved).await;

    // Two quick changes are one request.
    chart.edit(vec![line("a", 1.0)], false);
    chart.edit(vec![line("a", 2.0)], false);
    assert_eq!(chart.status(), SyncStatus::Unsaved);
    status(&chart, SyncStatus::Saved).await;
    chart.edit(vec![], false);
    status(&chart, SyncStatus::Saved).await;
    let bodies = [
        ("\"0\"".to_owned(), json!({"drawings": [line("a", 2.0)]})),
        ("\"1\"".to_owned(), json!({"drawings": []})),
    ];
    assert_eq!(puts(&mock, BTC), bodies);
}

#[tokio::test]
async fn a_conflict_is_merged_and_shown() {
    let mock = Mock::start().await;
    mock.inner()
        .write(BTC, Some(json!([line("a", 1.0), line("b", 1.0)])));
    // The list keeps the first version: only the `412` tells.
    let list = json!({"symbols": [{"symbol": "BINANCE:BTCUSDT", "version": 1}]});
    mock.answer("/drawings", 200, &list);
    let (client, _) = signed_in(&mock).await;
    let chart = client.drawings().await.unwrap().open(btc());
    changed(&chart).await;
    let mut mine = chart.drawings();
    assert_eq!(mine.len(), 2);

    // Another device is faster, and the notice about it does not come through.
    let theirs = json!([line("a", 5.0), line("b", 1.0), line("c", 5.0)]);
    mock.inner().write(BTC, Some(theirs));
    mine[1] = line("b", 7.0);
    chart.edit(mine, false);
    changed(&chart).await;
    let merged = vec![line("a", 5.0), line("b", 7.0), line("c", 5.0)];
    assert_eq!(chart.drawings(), merged);
    status(&chart, SyncStatus::Saved).await;
    let stored = mock.document(BTC).unwrap();
    assert_eq!(stored.content, Some(merged.into()));
    assert_eq!(stored.version, 3);
    let tags: Vec<_> = puts(&mock, BTC).into_iter().map(|(tag, _)| tag).collect();
    assert_eq!(tags, ["\"1\"", "\"2\""]);
}

#[tokio::test]
async fn a_change_of_an_outdated_view_loses_nothing() {
    let mock = Mock::start().await;
    mock.inner().write(BTC, Some(json!([line("a", 1.0)])));
    let (client, _) = signed_in(&mock).await;
    let drawings = client.drawings().await.unwrap();
    let (first, second) = (drawings.open(btc()), drawings.open(btc()));
    changed(&first).await;
    assert_eq!(first.drawings(), [line("a", 1.0)]);
    assert_eq!(second.drawings(), [line("a", 1.0)]);

    // The other chart hears about it but is in the middle of a drag.
    first.edit(vec![line("a", 1.0), line("b", 1.0)], false);
    second.edit(vec![line("a", 9.0)], false);
    let both = [line("a", 9.0), line("b", 1.0)];
    changed(&second).await;
    assert_eq!(second.drawings(), both);
    changed(&first).await;
    assert_eq!(first.drawings(), both);
}

#[tokio::test]
async fn notices_fetch_what_others_wrote_but_not_the_echo() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let chart = client.drawings().await.unwrap().open(btc());
    let mut peer = subscribed(&mock, "drawings").await;
    status(&chart, SyncStatus::Saved).await;
    chart.edit(vec![line("a", 1.0)], false);
    status(&chart, SyncStatus::Saved).await;
    let notice = |version: i64| json!({"type": "drawings_changed", "symbol": "BINANCE:BTCUSDT", "version": version, "count": 1});
    let before = gets(&mock, BTC);
    peer.send(notice(1));
    let version = mock.inner().write(BTC, Some(json!([line("a", 2.0)])));
    peer.send(notice(version));
    changed(&chart).await;
    assert_eq!(chart.drawings(), [line("a", 2.0)]);
    assert_eq!(gets(&mock, BTC), before + 1);

    // Whatever happens while the socket is down is found afterwards.
    drop(peer);
    mock.inner().write(BTC, Some(json!([line("a", 3.0)])));
    peer = subscribed(&mock, "drawings").await;
    changed(&chart).await;
    assert_eq!(chart.drawings(), [line("a", 3.0)]);
    mock.inner().write(BTC, Some(json!([])));
    peer.send(json!({"type": "drawings_lagged", "dropped": 3}));
    changed(&chart).await;
    assert_eq!(chart.drawings(), Vec::<Value>::new());
}

#[tokio::test]
async fn failures_are_tried_again_and_refusals_are_not() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let drawings = client.drawings().await.unwrap();
    let chart = drawings.open(btc());
    status(&chart, SyncStatus::Saved).await;

    mock.inner().broken = Some((503, "internal"));
    chart.edit(vec![line("a", 1.0)], false);
    until("a retry", || puts(&mock, BTC).len() > 1).await;
    assert!(matches!(chart.status(), SyncStatus::Retrying { .. }));
    assert!(!drawings.flush().await);
    mock.inner().broken = None;
    status(&chart, SyncStatus::Saved).await;

    mock.inner().broken = Some((413, "too_large"));
    chart.edit(vec![line("a", 2.0)], false);
    until("the refusal", || {
        matches!(chart.status(), SyncStatus::Refused { .. })
    })
    .await;
    let sent = puts(&mock, BTC).len();
    mock.inner().broken = None;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(puts(&mock, BTC).len(), sent);
    chart.edit(vec![line("a", 3.0)], false);
    assert!(drawings.flush().await);
    let stored = mock.document(BTC).unwrap().content;
    assert_eq!(stored, Some(json!([line("a", 3.0)])));
}

#[tokio::test]
async fn unsaved_changes_survive_a_restart() {
    let (mock, dir) = (Mock::start().await, Dir::new());
    mock.inner().write(BTC, Some(json!([line("a", 0.1)])));
    let client = client_in(&mock, &dir.0).await;
    let chart = client.drawings().await.unwrap().open(btc());
    changed(&chart).await;
    mock.inner().broken = Some((503, "internal"));
    let mut mine = chart.drawings();
    mine.push(line("b", 0.3));
    chart.edit(mine.clone(), false);
    client.shut_down().await;
    assert_eq!(
        soon("the end", async { while chart.next().await.is_some() {} }).await,
        ()
    );

    // Still offline: the next start shows them at once.
    let client = client_in(&mock, &dir.0).await;
    let chart = client.drawings().await.unwrap().open(btc());
    assert_eq!(chart.drawings(), mine);
    mock.inner().write(BTC, Some(json!([line("a", 5.0)])));
    mock.inner().broken = None;
    changed(&chart).await;
    status(&chart, SyncStatus::Saved).await;
    let stored = mock.document(BTC).unwrap().content;
    assert_eq!(stored, Some(json!([line("a", 5.0), line("b", 0.3)])));
}

#[tokio::test]
async fn a_symbol_that_is_not_open_is_sent_after_a_restart() {
    let (mock, dir) = (Mock::start().await, Dir::new());
    let client = client_in(&mock, &dir.0).await;
    mock.inner().broken = Some((503, "internal"));
    let chart = client.drawings().await.unwrap().open(btc());
    chart.edit(vec![line("a", 1.0)], false);
    client.shut_down().await;
    mock.inner().broken = None;
    let client = client_in(&mock, &dir.0).await;
    let _drawings = client.drawings().await.unwrap();
    until("the upload", || mock.document(BTC).is_some()).await;
}

#[tokio::test]
async fn copies_belong_to_one_user_and_one_session() {
    let (mock, dir) = (Mock::start().await, Dir::new());
    let client = client_in(&mock, &dir.0).await;
    let drawings = client.drawings().await.unwrap();
    let chart = drawings.open(btc());
    chart.edit(vec![line("secret", 1.0)], false);
    assert!(drawings.flush().await);
    client.sign_out().await.unwrap();
    soon("the end", async { while chart.next().await.is_some() {} }).await;
    assert!(matches!(client.drawings().await, Err(Error::NotSignedIn)));

    mock.inner().user_id = "user-2".into();
    mock.inner().documents.clear();
    client.sign_in("bob".into(), PASSWORD.into()).await.unwrap();
    let chart = client.drawings().await.unwrap().open(btc());
    assert_eq!(chart.drawings(), Vec::<Value>::new());
    status(&chart, SyncStatus::Saved).await;
    assert_eq!(mock.document(BTC), None);
}

/// Requests that carry ada's drawing with a token other than her first one.
fn sent_as_another(mock: &Mock) -> usize {
    let inner = mock.inner();
    let leaks = inner
        .seen
        .iter()
        .filter(|r| r.token() != Some("access-1") && r.body.to_string().contains("adas-secret"));
    leaks.count()
}

/// Ada has an unsaved drawing when bob signs in; how often it went out as his.
async fn sent_as_the_next_user(sign_out: bool) -> usize {
    let rounds = (0..20).map(|_| async move {
        let mock = Mock::start().await;
        let (client, _) = signed_in(&mock).await;
        let chart = client.drawings().await.unwrap().open(btc());
        status(&chart, SyncStatus::Saved).await;
        chart.edit(vec![line("adas-secret", 1.0)], false);
        if sign_out {
            client.sign_out().await.unwrap();
        }
        mock.inner().user_id = "user-2".into();
        client.sign_in("bob".into(), PASSWORD.into()).await.unwrap();
        soon("the end", async { while chart.next().await.is_some() {} }).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        sent_as_another(&mock)
    });
    futures_util::future::join_all(rounds)
        .await
        .into_iter()
        .sum()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unsaved_change_is_not_sent_as_the_next_user() {
    assert_eq!(
        tokio::join!(sent_as_the_next_user(false), sent_as_the_next_user(true)),
        (0, 0)
    );
}

#[tokio::test]
async fn an_unsaved_change_waits_for_its_owner() {
    for sign_out in [false, true] {
        let (mock, dir) = (Mock::start().await, Dir::new());
        let client = client_in(&mock, &dir.0).await;
        let chart = client.drawings().await.unwrap().open(btc());
        status(&chart, SyncStatus::Saved).await;
        // Her `PUT` was refused with a `401`, and that is still on its way when
        // bob signs in: the second try must not be his.
        mock.inner().answer_delay = Duration::from_millis(100);
        mock.expire_access();
        chart.edit(vec![line("adas-secret", 1.0)], false);
        until("the request", || !puts(&mock, BTC).is_empty()).await;
        if sign_out {
            client.sign_out().await.unwrap();
        }
        mock.inner().user_id = "user-2".into();
        client.sign_in("bob".into(), PASSWORD.into()).await.unwrap();
        soon("the end", async { while chart.next().await.is_some() {} }).await;
        let bobs = client.drawings().await.unwrap().open(btc());
        status(&bobs, SyncStatus::Saved).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert_eq!(bobs.drawings(), Vec::<Value>::new());
        assert_eq!(sent_as_another(&mock), 0);
        assert_eq!(mock.document(BTC), None);

        // Ada again: it is still there and goes out.
        mock.inner().user_id = "user-1".into();
        client.sign_in("ada".into(), PASSWORD.into()).await.unwrap();
        let drawings = client.drawings().await.unwrap();
        let chart = drawings.open(btc());
        assert_eq!(chart.drawings(), [line("adas-secret", 1.0)]);
        assert!(drawings.flush().await);
        assert_eq!(mock.document(BTC).unwrap().version, 1);
        let last = mock
            .inner()
            .seen
            .iter()
            .rfind(|r| r.method == "PUT")
            .cloned();
        assert_eq!(last.unwrap().token(), Some("access-3"));
    }
}

// ---- Scripts ----

fn text(name: &str, source: &str) -> Option<Value> {
    Some(json!({"name": name, "source": source}))
}

fn names(scripts: &Scripts) -> Vec<(String, String)> {
    let list = scripts.list().into_iter();
    list.map(|s: Script| (s.name, s.source)).collect()
}

fn pair(name: &str, source: &str) -> (String, String) {
    (name.into(), source.into())
}

async fn event(events: &ScriptEvents, wanted: ScriptEvent) {
    soon(&format!("{wanted:?}"), async {
        while events.next().await.expect("open") != wanted {}
    })
    .await;
}

#[tokio::test]
async fn all_scripts_come_to_the_device() {
    let mock = Mock::start().await;
    mock.inner().write("scripts/one", text("One", "1"));
    mock.inner().write("scripts/two", text("two", "2"));
    mock.inner().write("scripts/gone", None);
    let (client, _) = signed_in(&mock).await;
    let scripts = client.scripts().await.unwrap();
    let events = scripts.events();
    let peer = subscribed(&mock, "scripts").await;
    until("both", || scripts.list().len() == 2).await;
    assert_eq!(names(&scripts), [pair("One", "1"), pair("two", "2")]);
    assert_eq!(gets(&mock, "scripts/gone"), 0);

    let notice = |id: &str, version: i64, deleted: bool| json!({"type": "scripts_changed", "id": id, "version": version, "deleted": deleted});
    mock.inner().write("scripts/new", text("New", "3"));
    peer.send(notice("new", 1, false));
    event(&events, ScriptEvent::Changed { id: "new".into() }).await;
    mock.inner().write("scripts/one", None);
    peer.send(notice("one", 2, true));
    event(&events, ScriptEvent::Removed { id: "one".into() }).await;
    assert_eq!(names(&scripts), [pair("New", "3"), pair("two", "2")]);
}

#[tokio::test]
async fn scripts_are_created_changed_and_deleted() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let scripts = client.scripts().await.unwrap();
    let id = scripts.create("A".into(), "1".into()).unwrap();
    assert_eq!(scripts.status(id.clone()), Some(SyncStatus::Unsaved));
    assert!(scripts.flush().await);
    scripts.update(id.clone(), None, Some("2".into()));
    assert!(scripts.flush().await);
    let saved = scripts.get(id.clone()).unwrap();
    assert_eq!((saved.version, saved.source.as_str()), (2, "2"));
    assert!(saved.kind.is_some());
    scripts.delete(id.clone());
    assert_eq!(scripts.list(), []);
    assert!(scripts.flush().await);
    let path = format!("scripts/{id}");
    assert_eq!(mock.document(&path).unwrap().content, None);
    let tags: Vec<_> = puts(&mock, &path).into_iter().map(|(tag, _)| tag).collect();
    assert_eq!(tags, ["\"0\"", "\"1\"", "\"2\""]);
    until("no trace", || scripts.status(id.clone()).is_none()).await;
}

#[tokio::test]
async fn conflicting_texts_are_both_kept() {
    let mock = Mock::start().await;
    mock.inner().write("scripts/a", text("A", "old"));
    let (client, _) = signed_in(&mock).await;
    let scripts = client.scripts().await.unwrap();
    until("the script", || scripts.list().len() == 1).await;
    mock.inner().write("scripts/a", text("A", "theirs"));
    scripts.update("a".into(), None, Some("ours".into()));
    assert!(scripts.flush().await);
    until("the copy", || mock.inner().documents.len() == 2).await;
    assert_eq!(
        names(&scripts),
        [pair("A", "theirs"), pair("A (conflict copy)", "ours")]
    );
}

#[tokio::test]
async fn a_change_beats_a_delete() {
    let mock = Mock::start().await;
    for id in ["kept-here", "kept-there"] {
        mock.inner()
            .write(&format!("scripts/{id}"), text(id, "old"));
    }
    let (client, _) = signed_in(&mock).await;
    let scripts = client.scripts().await.unwrap();
    until("the scripts", || scripts.list().len() == 2).await;
    mock.inner().write("scripts/kept-here", None);
    scripts.update("kept-here".into(), None, Some("new".into()));
    mock.inner()
        .write("scripts/kept-there", text("kept-there", "new"));
    scripts.delete("kept-there".into());
    assert!(scripts.flush().await);
    let both = [pair("kept-here", "new"), pair("kept-there", "new")];
    assert_eq!(names(&scripts), both);
    let stored = mock.document("scripts/kept-here").unwrap();
    assert_eq!(
        (stored.version, stored.content),
        (3, text("kept-here", "new"))
    );
}

#[tokio::test]
async fn a_server_from_a_backup_gets_the_scripts_again() {
    let (mock, dir) = (Mock::start().await, Dir::new());
    let client = client_in(&mock, &dir.0).await;
    let scripts = client.scripts().await.unwrap();
    let id = scripts.create("A".into(), "1".into()).unwrap();
    assert!(scripts.flush().await);
    client.shut_down().await;
    mock.inner().documents.clear();
    let client = client_in(&mock, &dir.0).await;
    let scripts = client.scripts().await.unwrap();
    assert_eq!(names(&scripts), [pair("A", "1")]);
    until("the upload", || {
        mock.document(&format!("scripts/{id}")).is_some()
    })
    .await;
}
