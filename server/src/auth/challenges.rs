//! Server-side state of WebAuthn ceremonies in flight.
//!
//! Kept in memory with a TTL, like the rate limiter: Candela runs one server
//! process per database, a ceremony lasts seconds, and losing the in-flight
//! ones on restart only means "try again". In memory also keeps webauthn-rs's
//! ceremony state out of the database (serialising it needs the
//! `danger-allow-state-serialisation` feature).
//!
//! Every entry is single-use: [`Challenges::take`] removes it, so a replayed
//! finish request finds nothing.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use uuid::Uuid;
use webauthn_rs::prelude::{
    DiscoverableAuthentication, PasskeyAuthentication, PasskeyRegistration,
};

use crate::error::ApiError;

/// How long a started ceremony can be finished. Matches the authenticator
/// timeout sent to the client (webauthn-rs's default, 5 minutes) plus slack.
pub const CHALLENGE_TTL: Duration = Duration::from_secs(330);

/// Upper bound on ceremonies in flight; start endpoints are rate-limited per
/// IP, this only caps memory if many IPs start ceremonies at once.
const MAX_IN_FLIGHT: usize = 20_000;

/// What a finish request continues.
pub enum Ceremony {
    /// Adding a passkey to a signed-in account.
    Register {
        user_id: Uuid,
        state: PasskeyRegistration,
    },
    /// Creating a passwordless account; the user row does not exist yet.
    Signup {
        user_id: Uuid,
        email: String,
        username: String,
        state: PasskeyRegistration,
    },
    /// Sign-in by username or email, with the account's credentials allowed.
    /// `None` when the account does not exist or has no passkeys (the client
    /// got decoy credential IDs and the finish always fails).
    Login {
        user_id: Option<Uuid>,
        state: Option<PasskeyAuthentication>,
    },
    /// Usernameless sign-in: the authenticator picks the credential and
    /// returns the user handle.
    Discoverable { state: DiscoverableAuthentication },
}

/// Ceremonies by id, with their expiry.
type Entries = HashMap<Uuid, (Instant, Ceremony)>;

#[derive(Default)]
pub struct Challenges {
    entries: Mutex<Entries>,
}

impl Challenges {
    /// Stores `ceremony` and returns the id the client sends back to finish it.
    pub fn insert(&self, ceremony: Ceremony) -> Result<Uuid, ApiError> {
        self.insert_at(ceremony, Instant::now())
    }

    fn insert_at(&self, ceremony: Ceremony, now: Instant) -> Result<Uuid, ApiError> {
        let mut entries = self.lock()?;
        if entries.len() >= MAX_IN_FLIGHT {
            entries.retain(|_, (expires, _)| *expires > now);
            if entries.len() >= MAX_IN_FLIGHT {
                return Err(ApiError::RateLimited {
                    retry_after_secs: 30,
                });
            }
        }
        let id = Uuid::new_v4();
        entries.insert(id, (now + CHALLENGE_TTL, ceremony));
        Ok(id)
    }

    /// Removes and returns the ceremony `id` if it has not expired.
    pub fn take(&self, id: Uuid) -> Result<Option<Ceremony>, ApiError> {
        self.take_at(id, Instant::now())
    }

    fn take_at(&self, id: Uuid, now: Instant) -> Result<Option<Ceremony>, ApiError> {
        let mut entries = self.lock()?;
        Ok(entries
            .remove(&id)
            .and_then(|(expires, c)| (expires > now).then_some(c)))
    }

    /// Drops expired ceremonies (called on every start, cheap when few are in flight).
    pub fn prune(&self) {
        let now = Instant::now();
        if let Ok(mut entries) = self.entries.lock() {
            entries.retain(|_, (expires, _)| *expires > now);
        }
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Entries>, ApiError> {
        self.entries
            .lock()
            .map_err(|_| ApiError::internal(anyhow::anyhow!("challenge store lock poisoned")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn discoverable() -> Ceremony {
        let rp = url::Url::parse("https://candela.test").unwrap();
        let webauthn = webauthn_rs::WebauthnBuilder::new("candela.test", &rp)
            .unwrap()
            .build()
            .unwrap();
        let (_, state) = webauthn.start_discoverable_authentication().unwrap();
        Ceremony::Discoverable { state }
    }

    #[test]
    fn single_use_and_expiring() {
        let store = Challenges::default();
        let t0 = Instant::now();
        let id = store.insert_at(discoverable(), t0).unwrap();
        assert!(store.take_at(id, t0).unwrap().is_some());
        assert!(store.take_at(id, t0).unwrap().is_none(), "used twice");

        let id = store.insert_at(discoverable(), t0).unwrap();
        assert!(store.take_at(id, t0 + CHALLENGE_TTL).unwrap().is_none());
        assert!(store.take_at(Uuid::new_v4(), t0).unwrap().is_none());
    }
}
