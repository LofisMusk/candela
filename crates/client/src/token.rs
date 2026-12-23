//! Tokens and where the platform keeps them.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::ServerUrl;

/// Where the platform keeps the refresh token between starts: the Keychain,
/// Keystore, Credential Locker or Secret Service. This crate has no secret
/// storage of its own.
///
/// - The token is a password: never write it to a plain file or a log.
/// - There is one token per server; `server` is part of the key.
/// - The methods may block (a D-Bus call, a system prompt). They run on a
///   thread for blocking work and never two at a time for one client.
/// - Every refresh replaces the token, and the server ends the session when it
///   sees an old one again. So `save` must have stored the token when it returns,
///   and only one process may use a stored session.
pub trait TokenStore: Send + Sync {
    /// The stored token, or `None` when there is none.
    fn load(&self, server: ServerUrl) -> Result<Option<String>, TokenStoreError>;
    /// Stores the token durably, replacing the previous one.
    fn save(&self, server: ServerUrl, refresh_token: String) -> Result<(), TokenStoreError>;
    /// Removes the token. Not an error when there is none.
    fn clear(&self, server: ServerUrl) -> Result<(), TokenStoreError>;
}

/// The platform's store failed, e.g. because the keyring is locked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct TokenStoreError {
    /// What went wrong. Must not contain the token.
    pub message: String,
}

/// Keeps tokens in memory only, so the session ends with the app. For tests, and
/// for a "do not stay signed in" choice.
#[derive(Default)]
pub struct MemoryTokenStore {
    tokens: Mutex<HashMap<String, String>>,
}

impl MemoryTokenStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }
}

impl fmt::Debug for MemoryTokenStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryTokenStore").finish_non_exhaustive()
    }
}

impl TokenStore for MemoryTokenStore {
    fn load(&self, server: ServerUrl) -> Result<Option<String>, TokenStoreError> {
        let tokens = self.tokens.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(tokens.get(server.as_str()).cloned())
    }

    fn save(&self, server: ServerUrl, refresh_token: String) -> Result<(), TokenStoreError> {
        let mut tokens = self.tokens.lock().unwrap_or_else(PoisonError::into_inner);
        tokens.insert(server.as_str().to_owned(), refresh_token);
        Ok(())
    }

    fn clear(&self, server: ServerUrl) -> Result<(), TokenStoreError> {
        let mut tokens = self.tokens.lock().unwrap_or_else(PoisonError::into_inner);
        tokens.remove(server.as_str());
        Ok(())
    }
}

/// A token, password or key: its `Debug` form never shows the value.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Secret(String);

impl Secret {
    pub(crate) fn new(value: String) -> Self {
        Self(value)
    }

    /// The value itself. Only for sending it to the server or the token store.
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[secret]")
    }
}
