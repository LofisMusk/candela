use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use futures_util::future::join_all;
use serde_json::json;

use super::mock::{Mock, PASSWORD, Travel, issue};
use super::{TestStore, client, client_with, quick, signed_in, soon};
use crate::stream::Timing;
use crate::{Client, ClientConfig, Error, ErrorCode, PasskeyScreen, SessionEvent, TokenStore};

#[tokio::test]
async fn signs_in_and_keeps_only_the_refresh_token() {
    let mock = Mock::start().await;
    let store = Arc::new(TestStore::default());
    let client = client(&mock, &store);
    let events = client.session_events();

    let err = client
        .sign_in("ada".into(), "wrong".into())
        .await
        .unwrap_err();
    assert_eq!(err.code(), Some(ErrorCode::InvalidCredentials));
    assert_eq!(store.token(), None);

    let user = client.sign_in("ada".into(), PASSWORD.into()).await.unwrap();
    assert_eq!(user.username, "ada");
    assert_eq!(client.current_user(), Some(user.clone()));
    assert_eq!(store.token().as_deref(), Some("refresh-1"));
    assert_eq!(
        soon("event", events.next()).await,
        Some(SessionEvent::SignedIn { user })
    );

    client.me().await.unwrap();
    let me = &mock.seen("/auth/me")[0];
    assert_eq!(me.token(), Some("access-1"));
    assert_eq!(me.headers["user-agent"], "Candela/test");
    let login = &mock.seen("/auth/login")[1];
    assert_eq!(login.token(), None);
    assert_eq!(
        login.body,
        json!({"identifier": "ada", "password": PASSWORD})
    );
}

#[tokio::test]
async fn resumes_the_stored_session_once_for_everybody() {
    let mock = Mock::start().await;
    mock.accept_refresh("refresh-0");
    mock.inner().refresh_delay = Duration::from_millis(50);
    let store = TestStore::with("refresh-0");
    let client = client(&mock, &store);

    let (resumed, a, b) = tokio::join!(client.resume(), client.me(), client.me());
    assert_eq!(resumed.unwrap().unwrap().id, "user-1");
    a.unwrap();
    b.unwrap();
    assert_eq!(mock.seen("/auth/refresh").len(), 1);
    assert_eq!(store.token().as_deref(), Some("refresh-1"));
}

#[tokio::test]
async fn resuming_nothing_shows_the_sign_in_screen() {
    let mock = Mock::start().await;
    let store = Arc::new(TestStore::default());
    let client = client(&mock, &store);
    assert_eq!(client.resume().await, Ok(None));
    assert_eq!(client.me().await, Err(Error::NotSignedIn));
    assert!(mock.seen("/auth/refresh").is_empty());
}

#[tokio::test]
async fn concurrent_401s_rotate_the_token_once() {
    let mock = Mock::start().await;
    let (client, store) = signed_in(&mock).await;
    mock.inner().refresh_delay = Duration::from_millis(50);

    // Several rounds: each time the token is refused for everybody at once.
    for round in 2..=4 {
        mock.expire_access();
        let calls = (0..20).map(|_| client.me());
        for user in join_all(calls).await {
            user.unwrap();
        }
        assert_eq!(mock.seen("/auth/refresh").len(), round - 1);
        assert_eq!(store.token(), Some(format!("refresh-{round}")));
    }
    assert_eq!(mock.inner().replays, 0);
}

#[tokio::test]
async fn the_new_token_is_stored_before_it_is_used() {
    let mock = Mock::start().await;
    let (client, store) = signed_in(&mock).await;
    mock.expire_access();
    client.me().await.unwrap();
    // `save` takes 30 ms: a request that did not wait would have come before.
    assert_eq!(*store.saves.lock().unwrap(), ["refresh-1", "refresh-2"]);
    assert_eq!(
        mock.seen("/auth/me").last().unwrap().token(),
        Some("access-2")
    );
}

#[tokio::test]
async fn refreshes_before_the_token_expires() {
    let mock = Mock::start().await;
    // Shorter than the safety margin: too old from the start.
    mock.inner().expires_in = 20;
    let (client, _) = signed_in(&mock).await;
    client.me().await.unwrap();
    let me = mock.seen("/auth/me");
    assert_eq!(me.len(), 1);
    assert_eq!(me[0].token(), Some("access-2"));
}

#[tokio::test]
async fn a_caller_that_gives_up_does_not_lose_the_rotated_token() {
    let mock = Mock::start().await;
    let (client, store) = signed_in(&mock).await;
    mock.inner().refresh_delay = Duration::from_millis(100);
    mock.expire_access();

    let gave_up = tokio::time::timeout(Duration::from_millis(50), client.me()).await;
    assert!(gave_up.is_err());
    soon("the refresh to finish", async {
        while store.token().as_deref() != Some("refresh-2") {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    client.me().await.unwrap();
    assert_eq!(mock.inner().replays, 0);
}

#[tokio::test]
async fn an_ended_session_signs_out() {
    let mock = Mock::start().await;
    let (client, store) = signed_in(&mock).await;
    let events = client.session_events();
    mock.expire_access();
    mock.accept_refresh("someone else's");

    let calls = join_all((0..5).map(|_| client.me())).await;
    assert!(calls.iter().all(|r| *r == Err(Error::NotSignedIn)));
    assert_eq!(store.token(), None);
    assert_eq!(client.current_user(), None);
    assert_eq!(mock.seen("/auth/refresh").len(), 1);
    assert_eq!(
        soon("event", events.next()).await,
        Some(SessionEvent::SignedOut { expired: true })
    );
}

#[tokio::test]
async fn a_failing_server_or_a_hotel_network_does_not_sign_out() {
    let mock = Mock::start().await;
    let (client, store) = signed_in(&mock).await;
    mock.expire_access();
    let html = |status: StatusCode| Some((status, vec![], b"<html>Please log in</html>".to_vec()));

    mock.inner().refresh_answer = html(StatusCode::BAD_GATEWAY);
    assert!(client.me().await.unwrap_err().is_transient());
    mock.inner().refresh_answer = html(StatusCode::FORBIDDEN);
    assert!(matches!(client.me().await, Err(Error::Api(e)) if e.status == 403));
    assert_eq!(store.token().as_deref(), Some("refresh-1"));

    mock.inner().refresh_answer = None;
    client.me().await.unwrap();
}

#[tokio::test]
async fn an_unreachable_server_keeps_the_session() {
    let store = TestStore::with("refresh-0");
    let client = Client::new(ClientConfig {
        // Nothing listens on the discard port.
        server: "http://127.0.0.1:9".parse().unwrap(),
        user_agent: "Candela/test".into(),
        token_store: store.clone(),
        data_dir: None,
    })
    .unwrap();
    let err = client.resume().await.unwrap_err();
    assert!(matches!(&err, Error::Network { .. }), "{err:?}");
    assert!(!err.to_string().contains("127.0.0.1"), "{err}");
    assert_eq!(store.token().as_deref(), Some("refresh-0"));
}

#[tokio::test]
async fn signing_out_revokes_the_session_everywhere() {
    let mock = Mock::start().await;
    let (client, store) = signed_in(&mock).await;
    let events = client.session_events();
    client.sign_out().await.unwrap();
    assert_eq!(store.token(), None);
    assert_eq!(
        mock.seen("/auth/logout")[0].body,
        json!({"refresh_token": "refresh-1"})
    );
    assert_eq!(client.me().await, Err(Error::NotSignedIn));
    assert_eq!(
        soon("event", events.next()).await,
        Some(SessionEvent::SignedOut { expired: false })
    );
}

#[tokio::test]
async fn signing_out_during_a_refresh_wins() {
    let mock = Mock::start().await;
    let (client, store) = signed_in(&mock).await;
    mock.inner().refresh_delay = Duration::from_millis(100);
    mock.expire_access();
    let (call, ()) = tokio::join!(client.me(), async {
        tokio::time::sleep(Duration::from_millis(40)).await;
        client.sign_out().await.unwrap();
    });
    assert_eq!(call, Err(Error::NotSignedIn));
    // The refresh came back later with a new pair: revoked, not stored.
    soon("the late token to be revoked", async {
        while mock.inner().seen.last().unwrap().body != json!({"refresh_token": "refresh-2"}) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    assert_eq!(store.token(), None);
    assert_eq!(client.me().await, Err(Error::NotSignedIn));
}

#[tokio::test]
async fn signing_in_again_replaces_a_refresh_under_way() {
    let mock = Mock::start().await;
    let (client, store) = signed_in(&mock).await;
    let events = client.session_events();
    mock.inner().refresh_delay = Duration::from_millis(150);
    mock.expire_access();
    let old = tokio::spawn({
        let client = client.clone();
        async move { client.me().await }
    });
    tokio::time::sleep(Duration::from_millis(40)).await;
    mock.inner().user_id = "user-2".into();
    let user = client.sign_in("bob".into(), PASSWORD.into()).await.unwrap();
    assert_eq!(user.id, "user-2");
    assert_eq!(old.await.unwrap(), Err(Error::NotSignedIn));
    assert_eq!(client.current_user().unwrap().id, "user-2");
    assert_eq!(store.token().as_deref(), Some("refresh-3"));
    assert_eq!(
        soon("event", events.next()).await,
        Some(SessionEvent::SignedOut { expired: false })
    );
    assert!(matches!(
        soon("event", events.next()).await,
        Some(SessionEvent::SignedIn { user }) if user.id == "user-2"
    ));
}

#[tokio::test]
async fn a_store_that_fails_keeps_the_session_for_this_run() {
    let mock = Mock::start().await;
    let store = Arc::new(TestStore::default());
    store.set_broken(true);
    let client = client(&mock, &store);
    let events = client.session_events();
    client.sign_in("ada".into(), PASSWORD.into()).await.unwrap();
    soon("event", events.next()).await.unwrap();
    assert_eq!(
        soon("event", events.next()).await,
        Some(SessionEvent::NotSaved {
            message: "keyring locked".into()
        })
    );
    // The next refresh uses the token from memory and stores the new one again.
    store.set_broken(false);
    mock.expire_access();
    client.me().await.unwrap();
    assert_eq!(store.token().as_deref(), Some("refresh-2"));
    assert_eq!(mock.inner().replays, 0);
}

#[tokio::test]
async fn a_locked_store_is_not_a_missing_session() {
    let mock = Mock::start().await;
    mock.accept_refresh("refresh-0");
    let store = TestStore::with("refresh-0");
    store.set_broken(true);
    let client = client(&mock, &store);
    assert!(matches!(
        client.resume().await,
        Err(Error::TokenStore { .. })
    ));
    store.set_broken(false);
    assert!(client.resume().await.unwrap().is_some());
}

#[tokio::test]
async fn exchanges_the_code_of_a_passkey_sign_in() {
    let mock = Mock::start().await;
    let store = Arc::new(TestStore::default());
    let client = client(&mock, &store);
    let attempt = client.begin_passkey_sign_in(PasskeyScreen::SignUp).unwrap();

    let page = reqwest::Url::parse(&attempt.url()).unwrap();
    assert_eq!(page.path(), "/api/v1/auth/native/passkey");
    let query: std::collections::HashMap<_, _> = page.query_pairs().into_owned().collect();
    assert_eq!(query["redirect_uri"], "candela://auth");
    assert_eq!(query["code_challenge_method"], "S256");
    assert_eq!(query["code_challenge"].len(), 43);
    assert_eq!(query["screen"], "signup");

    let state = &query["state"];
    let stranger = client
        .finish_passkey_sign_in(attempt.clone(), "candela://auth?code=c&state=x".into())
        .await;
    assert_eq!(stranger, Err(Error::UnexpectedCallback));
    assert!(mock.seen("/auth/native/token").is_empty());

    let pair = issue(&mock);
    mock.answer("/auth/native/token", 200, &pair);
    let user = client
        .finish_passkey_sign_in(attempt, format!("candela://auth?code=c1&state={state}"))
        .await
        .unwrap();
    assert_eq!(user.username, "ada");
    let sent = &mock.seen("/auth/native/token")[0];
    assert_eq!(sent.method, "POST");
    assert_eq!(sent.body["code"], "c1");
    assert_eq!(sent.body["code_verifier"].as_str().unwrap().len(), 43);
    assert_eq!(store.token().as_deref(), Some("refresh-1"));
    client.me().await.unwrap();
}

#[tokio::test]
async fn knows_whether_the_server_has_passkeys() {
    let mock = Mock::start().await;
    let client = client(&mock, &Arc::new(TestStore::default()));
    let path = "/auth/passkeys/login/options";
    mock.answer(path, 200, &json!({"challenge_id": "x", "options": {}}));
    assert_eq!(client.passkeys_available().await, Ok(true));
    mock.answer(
        path,
        503,
        &json!({"code": "passkeys_unavailable", "title": "No"}),
    );
    assert_eq!(client.passkeys_available().await, Ok(false));
}

#[tokio::test]
async fn tells_a_candela_server_from_others() {
    let mock = Mock::start().await;
    let client = client(&mock, &Arc::new(TestStore::default()));
    assert_eq!(client.server_info().await, Err(Error::NotACandelaServer));
    mock.answer(
        "/healthz",
        200,
        &json!({"status": "ok", "version": "0.0.1", "commit": "abc1234"}),
    );
    let info = client.server_info().await.unwrap();
    assert_eq!(
        (info.version.as_str(), info.commit.as_deref()),
        ("0.0.1", Some("abc1234"))
    );
}

#[tokio::test]
async fn a_redirect_is_not_followed() {
    let mock = Mock::start().await;
    let other = Mock::start().await;
    let client = client(&mock, &Arc::new(TestStore::default()));
    let to = format!("{}/api/v1/auth/register", other.url());
    mock.answer_raw("/auth/register", 307, vec![("location", to)], vec![]);
    let sent = client
        .register("a@example.org".into(), "ada".into(), PASSWORD.into())
        .await;
    assert!(matches!(sent, Err(Error::Api(e)) if e.status == 307));
    assert!(other.inner().seen.is_empty());
}

#[tokio::test]
async fn debug_output_shows_no_secrets() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let attempt = client.begin_passkey_sign_in(PasskeyScreen::SignIn).unwrap();
    let key = crate::ProviderKey {
        key_id: Some("access-key".into()),
        secret: "refresh-secret".into(),
        environment: None,
    };
    let store = crate::MemoryTokenStore::new();
    store.save(mock.url(), "refresh-secret".into()).unwrap();
    let text = format!(
        "{client:?} {attempt:?} {key:?} {store:?} {:?}",
        crate::token::Secret::new("access-1".into())
    );
    assert!(
        !text.contains("access-") && !text.contains("refresh-"),
        "{text}"
    );
    assert!(!text.contains("state"), "{text}");
}

#[test]
fn works_without_a_tokio_runtime() {
    // Like a GTK main loop: the futures are polled by another executor.
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let mock = runtime.block_on(Mock::start());
    let store = Arc::new(TestStore::default());
    let client = client(&mock, &store);
    let user = futures_util::FutureExt::boxed(async {
        client.sign_in("ada".into(), PASSWORD.into()).await?;
        client.me().await
    });
    assert_eq!(block_on(user).unwrap().username, "ada");
}

/// The smallest executor there is.
fn block_on<F: Future + Unpin>(mut future: F) -> F::Output {
    struct Unpark(std::thread::Thread);
    impl std::task::Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Arc::new(Unpark(std::thread::current())).into();
    let mut cx = std::task::Context::from_waker(&waker);
    loop {
        match std::pin::Pin::new(&mut future).poll(&mut cx) {
            std::task::Poll::Ready(out) => return out,
            std::task::Poll::Pending => std::thread::park_timeout(Duration::from_secs(10)),
        }
    }
}

/// Bob takes over from ada, with or without a sign-out.
async fn bob_takes_over(mock: &Mock, client: &crate::Client, sign_out: bool) {
    if sign_out {
        client.sign_out().await.unwrap();
    }
    mock.inner().user_id = "user-2".into();
    client.sign_in("bob".into(), PASSWORD.into()).await.unwrap();
}

#[tokio::test]
async fn a_call_is_never_repeated_as_the_next_user() {
    for (sign_out, expired) in [(false, true), (true, true), (false, false)] {
        let mock = Mock::start().await;
        let (client, _) = signed_in(&mock).await;
        let path = "/paper/accounts/acc/orders/3";
        mock.answer_raw(path, 204, vec![], vec![]);
        mock.inner().answer_delay = Duration::from_millis(100);
        if expired {
            // The `401` is on its way when bob signs in.
            mock.expire_access();
        }
        let order = candela_paper::OrderId(3);
        let (call, ()) = tokio::join!(client.cancel_order("acc".into(), order), async {
            soon("the request", async {
                while mock.seen(path).is_empty() {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            })
            .await;
            bob_takes_over(&mock, &client, sign_out).await;
        });
        assert_eq!(call, Err(Error::NotSignedIn));
        let sent = mock.seen(path);
        let tokens: Vec<_> = sent.iter().map(super::mock::Seen::token).collect();
        assert_eq!(tokens, [Some("access-1")]);
        assert_eq!(client.me().await.unwrap().id, "user-2");
    }
}

#[tokio::test]
async fn a_token_belongs_to_one_session() {
    let mock = Mock::start().await;
    let (client, _) = signed_in(&mock).await;
    let session = client.session();
    let adas = session.ended();
    // The same user again: the session goes on.
    client.sign_in("ada".into(), PASSWORD.into()).await.unwrap();
    assert!(session.access_token(adas, Duration::ZERO).await.is_ok());
    bob_takes_over(&mock, &client, false).await;
    let old = session.access_token(adas, Duration::ZERO).await;
    assert_eq!(old.err(), Some(Error::NotSignedIn));
    let bobs = session.access_token(session.ended(), Duration::ZERO).await;
    assert!(bobs.is_ok());
    // Nor does the live stream follow anything for a session that is over.
    let late = client
        .stream()
        .topic(crate::stream::Topic::Alerts, adas)
        .queue();
    assert_eq!(soon("the end", late.next()).await, None);
}

// ---- A refresh without an answer, and the end of the app ----

/// A stored session whose refresh is repeated after 60 ms.
fn resumable(mock: &Mock) -> (Client, Arc<TestStore>) {
    mock.accept_refresh("refresh-0");
    mock.inner().repeats = true;
    let store = TestStore::with("refresh-0");
    let timing = Timing {
        refresh_repeat: Duration::from_millis(60),
        ..quick()
    };
    (client_with(mock, &store, timing), store)
}

#[tokio::test]
async fn a_lost_refresh_answer_is_asked_for_again() {
    for travel in [Travel::Lost, Travel::Breaks] {
        let mock = Mock::start().await;
        let (client, store) = resumable(&mock);
        mock.inner().refresh_travels = [travel].into();
        let user = soon("the repeat", client.resume()).await.unwrap();
        assert_eq!(user.unwrap().id, "user-1");
        assert_eq!(store.token().as_deref(), Some("refresh-1"));

        let sent = mock.seen("/auth/refresh");
        assert_eq!(sent.len(), 2, "{travel:?}");
        assert_eq!(sent[0].body, json!({"refresh_token": "refresh-0"}));
        assert_eq!(sent[1].body, sent[0].body);
        assert_ne!(sent[0].peer, sent[1].peer, "a connection of its own");

        // The session goes on: the next refresh uses the new token.
        mock.expire_access();
        client.me().await.unwrap();
        assert_eq!(store.token().as_deref(), Some("refresh-3"));
        assert_eq!(mock.inner().replays, 0);
    }
}

#[tokio::test]
async fn a_slow_refresh_answer_still_counts() {
    // The repeat is lost or its connection breaks, and the first answer
    // comes later than the repeat was sent.
    for repeat in [Travel::Lost, Travel::Breaks] {
        let mock = Mock::start().await;
        let (client, store) = resumable(&mock);
        let slow = Travel::Takes(Duration::from_millis(200));
        mock.inner().refresh_travels = [slow, repeat].into();
        assert!(soon("the answer", client.resume()).await.unwrap().is_some());
        assert_eq!(mock.seen("/auth/refresh").len(), 2);
        assert_eq!(store.token().as_deref(), Some("refresh-1"));
        client.me().await.unwrap();
        assert_eq!(mock.inner().replays, 0);
    }
}

#[tokio::test]
async fn a_refresh_is_repeated_only_once() {
    let mock = Mock::start().await;
    let (client, store) = resumable(&mock);
    mock.inner().refresh_travels = [Travel::Breaks, Travel::Breaks].into();
    let err = client.resume().await.unwrap_err();
    assert!(err.is_transient(), "{err:?}");
    assert_eq!(mock.seen("/auth/refresh").len(), 2);
    // Not signed out: asked soon enough, the server still repeats it.
    assert_eq!(store.token().as_deref(), Some("refresh-0"));
    assert!(client.resume().await.unwrap().is_some());

    // An answer is an answer, also a bad one.
    mock.inner().refresh_answer = Some((StatusCode::BAD_GATEWAY, vec![], vec![]));
    mock.expire_access();
    client.me().await.unwrap_err();
    assert_eq!(mock.seen("/auth/refresh").len(), 4);
}

async fn refresh_begins(mock: &Mock) {
    soon("the refresh", async {
        while mock.seen("/auth/refresh").is_empty() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await;
}

#[tokio::test]
async fn shutting_down_waits_for_a_refresh() {
    let mock = Mock::start().await;
    let (client, store) = signed_in(&mock).await;
    mock.inner().refresh_delay = Duration::from_millis(150);
    mock.expire_access();
    let call = tokio::spawn({
        let client = client.clone();
        async move { client.me().await }
    });
    refresh_begins(&mock).await;
    soon("the shutdown", client.shut_down()).await;
    // At once: the process may end here.
    assert_eq!(store.token().as_deref(), Some("refresh-2"));
    // What waited for the token is not sent any more.
    assert_eq!(call.await.unwrap(), Err(Error::ShutDown));
    assert_eq!(mock.seen("/auth/me").len(), 1);

    let next = super::client(&mock, &store);
    assert_eq!(next.resume().await.unwrap().unwrap().id, "user-1");
    assert_eq!(mock.inner().replays, 0);
}

#[tokio::test]
async fn giving_up_the_shutdown_does_not_stop_the_refresh() {
    let mock = Mock::start().await;
    let (client, store) = signed_in(&mock).await;
    mock.inner().refresh_delay = Duration::from_millis(150);
    mock.expire_access();
    let _call = tokio::spawn({
        let client = client.clone();
        async move { client.me().await }
    });
    refresh_begins(&mock).await;
    let gave_up = tokio::time::timeout(Duration::from_millis(30), client.shut_down()).await;
    assert!(gave_up.is_err());
    soon("the new token", async {
        while store.token().as_deref() != Some("refresh-2") {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
}

#[tokio::test]
async fn shutting_down_does_not_wait_long() {
    let mock = Mock::start().await;
    let (client, store) = resumable(&mock);
    mock.inner().refresh_travels = [Travel::Lost, Travel::Lost].into();
    let _resuming = tokio::spawn({
        let client = client.clone();
        async move { client.resume().await }
    });
    refresh_begins(&mock).await;
    let started = std::time::Instant::now();
    client.shut_down().await;
    let took = started.elapsed();
    assert!(took >= Duration::from_millis(1900), "{took:?}");
    assert!(took < Duration::from_millis(2800), "{took:?}");
    // Restarted soon enough, the next client gets the lost answer.
    assert_eq!(store.token().as_deref(), Some("refresh-0"));
    let next = super::client(&mock, &store);
    assert!(next.resume().await.unwrap().is_some());
    assert_eq!(store.token().as_deref(), Some("refresh-1"));
    assert_eq!(mock.inner().replays, 0);
}
