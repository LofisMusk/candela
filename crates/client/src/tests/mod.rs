//! Tests against an in-process server that behaves like `candela-server` where it
//! matters: refresh tokens rotate, and replaying one revokes the session.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod market;
mod mock;
mod rest;
mod session;
mod stream;
mod sync;
mod topics;
mod workspace;

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::stream::Timing;
use crate::{Client, ClientConfig, ServerUrl, TokenStore, TokenStoreError};

use mock::Mock;

/// Fails the test instead of hanging.
async fn soon<T>(what: &str, f: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(10), f)
        .await
        .unwrap_or_else(|_| panic!("timed out: {what}"))
}

/// A store that records what happens and fails on request.
#[derive(Default)]
struct TestStore {
    token: Mutex<Option<String>>,
    saves: Mutex<Vec<String>>,
    broken: Mutex<bool>,
}

impl TestStore {
    fn with(token: &str) -> Arc<Self> {
        let store = Self::default();
        *store.token.lock().unwrap() = Some(token.into());
        Arc::new(store)
    }

    fn token(&self) -> Option<String> {
        self.token.lock().unwrap().clone()
    }

    fn set_broken(&self, broken: bool) {
        *self.broken.lock().unwrap() = broken;
    }

    fn check(&self) -> Result<(), TokenStoreError> {
        if *self.broken.lock().unwrap() {
            return Err(TokenStoreError {
                message: "keyring locked".into(),
            });
        }
        Ok(())
    }
}

impl TokenStore for TestStore {
    fn load(&self, _: ServerUrl) -> Result<Option<String>, TokenStoreError> {
        self.check()?;
        Ok(self.token())
    }

    fn save(&self, _: ServerUrl, refresh_token: String) -> Result<(), TokenStoreError> {
        self.check()?;
        // Slow on purpose: a request that did not wait for it would show up.
        std::thread::sleep(Duration::from_millis(30));
        self.saves.lock().unwrap().push(refresh_token.clone());
        *self.token.lock().unwrap() = Some(refresh_token);
        Ok(())
    }

    fn clear(&self, _: ServerUrl) -> Result<(), TokenStoreError> {
        self.check()?;
        *self.token.lock().unwrap() = None;
        Ok(())
    }
}

/// Short waits, so that reconnects do not slow the tests down.
fn quick() -> Timing {
    Timing {
        backoff_min: Duration::from_millis(30),
        backoff_max: Duration::from_millis(200),
        rejected: Duration::from_millis(10),
        debounce: Duration::from_millis(20),
        retry_min: Duration::from_millis(30),
        retry_max: Duration::from_millis(200),
        ..Timing::default()
    }
}

fn client(mock: &Mock, store: &Arc<TestStore>) -> Client {
    client_with(mock, store, quick())
}

fn client_with(mock: &Mock, store: &Arc<TestStore>, timing: Timing) -> Client {
    Client::with_timing(
        ClientConfig {
            server: mock.url(),
            user_agent: "Candela/test".into(),
            token_store: store.clone(),
            data_dir: None,
        },
        timing,
    )
    .unwrap()
}

/// A client with a session: access token `access-1`, refresh token `refresh-1`.
async fn signed_in(mock: &Mock) -> (Client, Arc<TestStore>) {
    signed_in_with(mock, quick()).await
}

async fn signed_in_with(mock: &Mock, timing: Timing) -> (Client, Arc<TestStore>) {
    let store = Arc::new(TestStore::default());
    let client = client_with(mock, &store, timing);
    client
        .sign_in("ada".into(), mock::PASSWORD.into())
        .await
        .unwrap();
    (client, store)
}
