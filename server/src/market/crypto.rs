//! Encryption of users' provider credentials at rest.
//!
//! XChaCha20-Poly1305 with a random 24-byte nonce per write (large enough that
//! random nonces never collide in practice) and the key from
//! `CANDELA_SECRET_KEY`. The associated data binds a ciphertext to the row it
//! was written for (`user id` + `provider`), so copying a ciphertext into
//! another user's row in the database does not yield usable keys.

use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use uuid::Uuid;

/// Nonce length of XChaCha20-Poly1305.
pub const NONCE_LEN: usize = 24;

/// Errors of [`SecretBox`]. Deliberately carry no details.
#[derive(Debug, thiserror::Error)]
pub enum CryptoError {
    #[error("cannot generate a random nonce")]
    Random,
    #[error("encryption failed")]
    Encrypt,
    /// Wrong key, tampered data or data moved to another row.
    #[error("stored credentials cannot be decrypted (was CANDELA_SECRET_KEY changed?)")]
    Decrypt,
}

/// Encrypts and decrypts credential blobs. `Debug` never prints the key.
#[derive(Clone)]
pub struct SecretBox {
    cipher: XChaCha20Poly1305,
}

impl std::fmt::Debug for SecretBox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretBox { .. }")
    }
}

/// An encrypted value as stored in the database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sealed {
    pub nonce: Vec<u8>,
    pub ciphertext: Vec<u8>,
}

impl SecretBox {
    pub fn new(key: &[u8; 32]) -> Self {
        Self {
            cipher: XChaCha20Poly1305::new(key.into()),
        }
    }

    /// Encrypts `plaintext` for the credentials row `(user, provider)`.
    pub fn seal(
        &self,
        user: Uuid,
        provider: &str,
        plaintext: &[u8],
    ) -> Result<Sealed, CryptoError> {
        self.seal_with(&associated_data(user, provider), plaintext)
    }

    /// Decrypts a value written by [`seal`](Self::seal) for the same row.
    pub fn open(
        &self,
        user: Uuid,
        provider: &str,
        sealed: &Sealed,
    ) -> Result<Vec<u8>, CryptoError> {
        self.open_with(&associated_data(user, provider), sealed)
    }

    /// Encrypts `plaintext` bound to `aad` (a fixed, versioned label naming
    /// what the value is, e.g. `candela/vapid/v1`).
    pub fn seal_with(&self, aad: &[u8], plaintext: &[u8]) -> Result<Sealed, CryptoError> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(|_| CryptoError::Random)?;
        let ciphertext = self
            .cipher
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .map_err(|_| CryptoError::Encrypt)?;
        Ok(Sealed {
            nonce: nonce.to_vec(),
            ciphertext,
        })
    }

    /// Decrypts a value written by [`seal_with`](Self::seal_with) with the same `aad`.
    pub fn open_with(&self, aad: &[u8], sealed: &Sealed) -> Result<Vec<u8>, CryptoError> {
        let nonce: [u8; NONCE_LEN] = sealed
            .nonce
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::Decrypt)?;
        self.cipher
            .decrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: &sealed.ciphertext,
                    aad,
                },
            )
            .map_err(|_| CryptoError::Decrypt)
    }
}

/// `candela/provider-credentials/v1:<user uuid>:<PROVIDER>`.
fn associated_data(user: Uuid, provider: &str) -> Vec<u8> {
    format!("candela/provider-credentials/v1:{user}:{provider}").into_bytes()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const KEY: [u8; 32] = [7; 32];

    #[test]
    fn roundtrip() {
        let sb = SecretBox::new(&KEY);
        let user = Uuid::new_v4();
        let sealed = sb.seal(user, "ALPACA", b"secret").unwrap();
        assert_eq!(sealed.nonce.len(), NONCE_LEN);
        assert!(!sealed.ciphertext.windows(6).any(|w| w == b"secret"));
        assert_eq!(sb.open(user, "ALPACA", &sealed).unwrap(), b"secret");
    }

    /// Written by `chacha20poly1305` 0.10.1. If this fails, an upgrade would lock
    /// users out of the provider keys they already stored.
    #[test]
    fn opens_values_stored_by_earlier_versions() {
        let sealed = Sealed {
            nonce: vec![9; NONCE_LEN],
            ciphertext: vec![
                205, 23, 129, 248, 25, 222, 109, 83, 92, 212, 207, 228, 243, 169, 20, 140, 156,
                152, 117, 251, 101, 47,
            ],
        };
        let sb = SecretBox::new(&KEY);
        assert_eq!(
            sb.open(Uuid::from_u128(1), "ALPACA", &sealed).unwrap(),
            b"secret"
        );
    }

    #[test]
    fn nonces_are_fresh() {
        let sb = SecretBox::new(&KEY);
        let user = Uuid::new_v4();
        let a = sb.seal(user, "ALPACA", b"x").unwrap();
        let b = sb.seal(user, "ALPACA", b"x").unwrap();
        assert_ne!(a.nonce, b.nonce);
        assert_ne!(a.ciphertext, b.ciphertext);
    }

    #[test]
    fn bound_to_row_and_key() {
        let sb = SecretBox::new(&KEY);
        let user = Uuid::new_v4();
        let sealed = sb.seal(user, "ALPACA", b"secret").unwrap();
        assert!(sb.open(Uuid::new_v4(), "ALPACA", &sealed).is_err());
        assert!(sb.open(user, "BINANCE", &sealed).is_err());
        assert!(
            SecretBox::new(&[8; 32])
                .open(user, "ALPACA", &sealed)
                .is_err()
        );

        let mut tampered = sealed.clone();
        tampered.ciphertext[0] ^= 1;
        assert!(sb.open(user, "ALPACA", &tampered).is_err());
        let short = Sealed {
            nonce: vec![0; 12],
            ciphertext: sealed.ciphertext,
        };
        assert!(sb.open(user, "ALPACA", &short).is_err());
    }

    #[test]
    fn debug_hides_key() {
        assert_eq!(format!("{:?}", SecretBox::new(&KEY)), "SecretBox { .. }");
    }
}
