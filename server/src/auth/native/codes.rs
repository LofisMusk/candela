//! One-time codes of the native sign-in flow.
//!
//! The sign-in page gets a code after a verified passkey sign-in and hands it
//! to the app through the redirect; the app exchanges it, with its PKCE
//! `code_verifier`, for a token pair. Codes live in memory like the passkey
//! challenges ([`super::super::challenges`]): one server process per
//! database, a code lives a minute, and a restart only means "sign in again".
//!
//! Only `SHA-256(code)` is used as the key, so lookups do not compare the
//! secret byte by byte. Every code is single-use: [`NativeCodes::take`]
//! removes it whether or not the verifier then matches, so a wrong verifier
//! cannot be retried against the same code.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as B64URL};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use uuid::Uuid;

use crate::error::ApiError;

/// How long a code can be exchanged.
pub const CODE_TTL: Duration = Duration::from_secs(60);

/// Upper bound on unexchanged codes; issuing one needs a verified passkey
/// sign-in (rate-limited), this only caps memory.
const MAX_PENDING: usize = 10_000;

/// Random bytes in a code (base64url in the redirect).
const CODE_BYTES: usize = 32;

/// What an exchanged code yields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub user_id: Uuid,
    /// The PKCE `code_challenge` (S256, base64url) the code is bound to.
    pub code_challenge: String,
}

impl Grant {
    /// Whether `verifier` hashes to this grant's challenge (RFC 7636 S256),
    /// compared in constant time.
    pub fn verifies(&self, verifier: &str) -> bool {
        let computed = B64URL.encode(Sha256::digest(verifier.as_bytes()));
        computed
            .as_bytes()
            .ct_eq(self.code_challenge.as_bytes())
            .into()
    }
}

type Entries = HashMap<[u8; 32], (Instant, Grant)>;

#[derive(Default)]
pub struct NativeCodes {
    entries: Mutex<Entries>,
}

impl NativeCodes {
    /// Stores `grant` and returns the code to hand to the app. Never log it.
    pub fn issue(&self, grant: Grant) -> Result<String, ApiError> {
        self.issue_at(grant, Instant::now())
    }

    fn issue_at(&self, grant: Grant, now: Instant) -> Result<String, ApiError> {
        let mut secret = [0u8; CODE_BYTES];
        getrandom::fill(&mut secret).map_err(ApiError::internal)?;
        let code = B64URL.encode(secret);
        let mut entries = self.lock()?;
        entries.retain(|_, (expires, _)| *expires > now);
        if entries.len() >= MAX_PENDING {
            return Err(ApiError::RateLimited {
                retry_after_secs: CODE_TTL.as_secs(),
            });
        }
        entries.insert(key(&code), (now + CODE_TTL, grant));
        Ok(code)
    }

    /// Removes and returns the grant of `code` if it has not expired.
    pub fn take(&self, code: &str) -> Result<Option<Grant>, ApiError> {
        self.take_at(code, Instant::now())
    }

    fn take_at(&self, code: &str, now: Instant) -> Result<Option<Grant>, ApiError> {
        let mut entries = self.lock()?;
        Ok(entries
            .remove(&key(code))
            .and_then(|(expires, grant)| (expires > now).then_some(grant)))
    }

    /// Lets every pending code expire now. For tests of the expiry path,
    /// which cannot wait a minute.
    #[doc(hidden)]
    pub fn expire_all(&self) {
        let now = Instant::now();
        if let Ok(mut entries) = self.entries.lock() {
            for (expires, _) in entries.values_mut() {
                *expires = now;
            }
        }
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Entries>, ApiError> {
        self.entries
            .lock()
            .map_err(|_| ApiError::internal(anyhow::anyhow!("native code store lock poisoned")))
    }
}

fn key(code: &str) -> [u8; 32] {
    Sha256::digest(code.as_bytes()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 7636 appendix B.
    const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";

    fn grant() -> Grant {
        Grant {
            user_id: Uuid::nil(),
            code_challenge: CHALLENGE.into(),
        }
    }

    #[test]
    fn s256_matches_rfc_7636_example() {
        assert!(grant().verifies(VERIFIER));
        assert!(!grant().verifies("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXl"));
        assert!(!grant().verifies(""));
    }

    #[test]
    fn single_use_and_expiring() {
        let store = NativeCodes::default();
        let t0 = Instant::now();
        let code = store.issue_at(grant(), t0).unwrap();
        assert_eq!(code.len(), 43);
        assert_eq!(store.take_at(&code, t0).unwrap(), Some(grant()));
        assert_eq!(store.take_at(&code, t0).unwrap(), None, "used twice");

        let code = store.issue_at(grant(), t0).unwrap();
        let almost = t0 + CODE_TTL - Duration::from_millis(1);
        assert!(store.take_at(&code, almost).unwrap().is_some());
        let code = store.issue_at(grant(), t0).unwrap();
        assert!(store.take_at(&code, t0 + CODE_TTL).unwrap().is_none());
        assert!(store.take_at("unknown", t0).unwrap().is_none());
    }

    #[test]
    fn expire_all_expires_pending_codes() {
        let store = NativeCodes::default();
        let code = store.issue(grant()).unwrap();
        store.expire_all();
        assert!(store.take(&code).unwrap().is_none());
    }

    #[test]
    fn codes_are_unique() {
        let store = NativeCodes::default();
        let a = store.issue(grant()).unwrap();
        let b = store.issue(grant()).unwrap();
        assert_ne!(a, b);
    }
}
