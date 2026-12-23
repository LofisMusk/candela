//! Keeps the session in the system's keyring (Secret Service), or in Flatpak in a file
//! encrypted with a key from the portal.
//!
//! Two processes must never use one session. There is one Candela per session bus
//! (`GtkApplication`), and the keyring is reached over the same bus: a second Candela that does
//! not see the first one does not see its keyring either.
//!
//! The keyring service decides when a secret reaches the disk: KDE's does it about 5 seconds
//! later. A crash of the computer in between can cost the session, never more.

use std::future::Future;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use candela_client::{ServerUrl, TokenStore, TokenStoreError};

/// Long enough to type the password of a locked keyring.
const PATIENCE: Duration = Duration::from_secs(120);

/// Held while the keyring is in use.
static BUSY: Mutex<()> = Mutex::new(());

fn busy() -> MutexGuard<'static, ()> {
    BUSY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Returns once nothing is being stored. Blocks.
pub fn settle() {
    drop(busy());
}

pub struct Keyring;

/// What finds the token again.
fn attributes(server: &ServerUrl) -> [(&'static str, String); 2] {
    [
        ("app", crate::APP_ID.to_owned()),
        ("server", server.as_str().to_owned()),
    ]
}

/// Runs `f` with the unlocked keyring. Every call connects anew: they are minutes apart.
fn with<T, F: Future<Output = oo7::Result<T>>>(
    f: impl FnOnce(oo7::Keyring) -> F,
) -> Result<T, TokenStoreError> {
    let _busy = busy();
    let error = |message: String| TokenStoreError { message };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| error(e.to_string()))?;
    let work = async {
        let keyring = oo7::Keyring::new().await?;
        keyring.unlock().await?;
        f(keyring).await
    };
    runtime
        .block_on(async { tokio::time::timeout(PATIENCE, work).await })
        .map_err(|_| error("The keyring did not answer.".into()))?
        .map_err(|e| {
            let reason = e.to_string();
            error(if reason.contains("ServiceUnknown") {
                "No keyring (Secret Service) is running.".into()
            } else {
                format!("The keyring cannot be used: {reason}")
            })
        })
}

impl TokenStore for Keyring {
    fn load(&self, server: ServerUrl) -> Result<Option<String>, TokenStoreError> {
        let secret = with(async |keyring| {
            match keyring.search_items(&attributes(&server)).await?.first() {
                Some(item) => item.secret().await.map(Some),
                None => Ok(None),
            }
        })?;
        // Something else than text is not from us.
        Ok(secret.and_then(|s| String::from_utf8(s.as_bytes().to_vec()).ok()))
    }

    fn save(&self, server: ServerUrl, refresh_token: String) -> Result<(), TokenStoreError> {
        let label = format!("Candela session on {}", server.label());
        with(async |keyring| {
            keyring
                .create_item(&label, &attributes(&server), refresh_token, true)
                .await
        })
    }

    fn clear(&self, server: ServerUrl) -> Result<(), TokenStoreError> {
        with(async |keyring| keyring.delete(&attributes(&server)).await)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// Needs a Secret Service of its own, never yours: apps/linux/AGENTS.md says how.
    #[test]
    #[ignore = "writes to the keyring of the session bus"]
    fn keeps_one_token_per_server() {
        let server = |s: &str| ServerUrl::parse(s.into()).unwrap();
        let (a, b) = (server("https://a.example"), server("https://b.example"));
        let store = Keyring;
        store.clear(a.clone()).unwrap();
        assert_eq!(store.load(a.clone()).unwrap(), None);
        store.save(a.clone(), "one".into()).unwrap();
        store.save(b.clone(), "other".into()).unwrap();
        store.save(a.clone(), "two".into()).unwrap();
        assert_eq!(store.load(a.clone()).unwrap().as_deref(), Some("two"));
        store.clear(a.clone()).unwrap();
        store.clear(a.clone()).unwrap();
        assert_eq!(store.load(a).unwrap(), None);
        assert_eq!(store.load(b.clone()).unwrap().as_deref(), Some("other"));
        store.clear(b).unwrap();
    }
}
