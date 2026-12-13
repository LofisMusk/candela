//! VAPID (RFC 8292): the server's identity towards push services.
//!
//! Browsers bind a Web Push subscription to the server's public key (the
//! `applicationServerKey`), and push services only accept messages signed with
//! the matching private key. The key pair comes from `CANDELA_VAPID_PRIVATE_KEY`
//! (and optionally `CANDELA_VAPID_PUBLIC_KEY`, checked against it) or, when
//! unset, is generated once and stored in `push_vapid_keys`, encrypted with
//! `CANDELA_SECRET_KEY`. Changing the key pair invalidates every subscription.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64URL};
use p256::{
    SecretKey,
    ecdsa::{Signature, SigningKey, signature::Signer},
};
use serde_json::json;
use sqlx::PgPool;
use url::Url;

use super::ece::{self, PUBLIC_KEY_LEN};
use crate::market::crypto::{Sealed, SecretBox};

/// Lifetime of a VAPID token. RFC 8292 allows at most 24 hours.
const TOKEN_LIFETIME_SECS: u64 = 12 * 60 * 60;
/// Associated data of the stored private key.
const AAD: &[u8] = b"candela/vapid/v1";

/// A VAPID key pair. `Debug` never prints the private key.
#[derive(Clone)]
pub struct VapidKeys {
    signing: SigningKey,
    public: [u8; PUBLIC_KEY_LEN],
}

impl std::fmt::Debug for VapidKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VapidKeys")
            .field("public", &self.public_key())
            .finish_non_exhaustive()
    }
}

impl VapidKeys {
    /// From the raw 32-byte private scalar.
    pub fn from_private_bytes(bytes: &[u8]) -> Option<Self> {
        // `from_slice` would left-pad shorter input.
        if bytes.len() != 32 {
            return None;
        }
        let secret = SecretKey::from_slice(bytes).ok()?;
        Some(Self::from_secret(&secret))
    }

    fn from_secret(secret: &SecretKey) -> Self {
        Self {
            public: ece::public_bytes(&secret.public_key()),
            signing: SigningKey::from(secret),
        }
    }

    /// A fresh random key pair.
    pub fn generate() -> Result<Self, ece::EceError> {
        Ok(Self::from_secret(&ece::random_secret_key()?))
    }

    /// The public key as unpadded base64url of the uncompressed point: the
    /// `applicationServerKey` browsers subscribe with.
    pub fn public_key(&self) -> String {
        B64URL.encode(self.public)
    }

    fn private_bytes(&self) -> Vec<u8> {
        SecretKey::from(&self.signing).to_bytes().to_vec()
    }

    /// The `Authorization` header value for a message to `endpoint`
    /// (`vapid t=<JWT>, k=<public key>`), valid for 12 hours from `now_secs`.
    pub fn authorization(&self, endpoint: &Url, subject: &str, now_secs: u64) -> String {
        let header = B64URL.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
        let claims = B64URL.encode(
            json!({
                "aud": endpoint.origin().ascii_serialization(),
                "exp": now_secs + TOKEN_LIFETIME_SECS,
                "sub": subject,
            })
            .to_string(),
        );
        let signing_input = format!("{header}.{claims}");
        let signature: Signature = self.signing.sign(signing_input.as_bytes());
        format!(
            "vapid t={signing_input}.{}, k={}",
            B64URL.encode(signature.to_bytes()),
            self.public_key()
        )
    }
}

/// Decodes a key from the environment: base64url or standard base64, with or
/// without padding (as printed by common VAPID key generators).
pub fn decode_key(raw: &str) -> Option<Vec<u8>> {
    let normalized: String = raw
        .trim()
        .trim_end_matches('=')
        .chars()
        .map(|c| match c {
            '+' => '-',
            '/' => '_',
            c => c,
        })
        .collect();
    B64URL.decode(normalized).ok()
}

#[derive(Debug, thiserror::Error)]
pub enum VapidError {
    #[error(transparent)]
    Db(#[from] sqlx::Error),
    #[error(
        "the stored VAPID key cannot be decrypted (was CANDELA_SECRET_KEY changed?); restore the key, or delete the row in push_vapid_keys to generate a new pair (every Web Push and UnifiedPush subscription must then be renewed)"
    )]
    Decrypt,
    #[error("cannot generate a VAPID key pair")]
    Generate,
}

/// Loads the stored key pair, generating and storing one first if there is none.
pub async fn load_or_create(db: &PgPool, secret: &SecretBox) -> Result<VapidKeys, VapidError> {
    if let Some(keys) = load(db, secret).await? {
        return Ok(keys);
    }
    let fresh = VapidKeys::generate().map_err(|_| VapidError::Generate)?;
    let sealed = secret
        .seal_with(AAD, &fresh.private_bytes())
        .map_err(|_| VapidError::Generate)?;
    // Two servers starting at once: the first insert wins, both read it back.
    sqlx::query!(
        "INSERT INTO push_vapid_keys (public_key, private_key_nonce, private_key_ciphertext)
         VALUES ($1, $2, $3) ON CONFLICT (id) DO NOTHING",
        &fresh.public[..],
        sealed.nonce,
        sealed.ciphertext,
    )
    .execute(db)
    .await?;
    load(db, secret).await?.ok_or(VapidError::Decrypt)
}

async fn load(db: &PgPool, secret: &SecretBox) -> Result<Option<VapidKeys>, VapidError> {
    let Some(row) = sqlx::query!(
        "SELECT public_key, private_key_nonce, private_key_ciphertext FROM push_vapid_keys"
    )
    .fetch_optional(db)
    .await?
    else {
        return Ok(None);
    };
    let private = secret
        .open_with(
            AAD,
            &Sealed {
                nonce: row.private_key_nonce,
                ciphertext: row.private_key_ciphertext,
            },
        )
        .map_err(|_| VapidError::Decrypt)?;
    let keys = VapidKeys::from_private_bytes(&private).ok_or(VapidError::Decrypt)?;
    if keys.public[..] != row.public_key[..] {
        return Err(VapidError::Decrypt);
    }
    Ok(Some(keys))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use p256::ecdsa::{VerifyingKey, signature::Verifier};
    use serde_json::Value;

    use super::*;

    #[test]
    fn authorization_is_a_valid_es256_jwt() {
        let keys = VapidKeys::generate().unwrap();
        let endpoint = Url::parse("https://push.example.net:8443/wpush/v2/abc?x=1").unwrap();
        let header = keys.authorization(&endpoint, "https://candela.example.com", 1_000);
        let rest = header.strip_prefix("vapid t=").unwrap();
        let (token, k) = rest.split_once(", k=").unwrap();
        assert_eq!(k, keys.public_key());

        let parts: Vec<&str> = token.split('.').collect();
        assert_eq!(parts.len(), 3);
        let jwt_header: Value = serde_json::from_slice(&B64URL.decode(parts[0]).unwrap()).unwrap();
        assert_eq!(jwt_header["alg"], "ES256");
        let claims: Value = serde_json::from_slice(&B64URL.decode(parts[1]).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://push.example.net:8443");
        assert_eq!(claims["exp"], 1_000 + TOKEN_LIFETIME_SECS);
        assert_eq!(claims["sub"], "https://candela.example.com");

        let verifying = VerifyingKey::from_sec1_bytes(&B64URL.decode(k).unwrap()).unwrap();
        let signature = Signature::from_slice(&B64URL.decode(parts[2]).unwrap()).unwrap();
        verifying
            .verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &signature)
            .unwrap();
    }

    #[test]
    fn keys_roundtrip_through_env_encodings() {
        let keys = VapidKeys::generate().unwrap();
        let private = keys.private_bytes();
        let url = B64URL.encode(&private);
        let standard = base64::engine::general_purpose::STANDARD.encode(&private);
        for raw in [url.as_str(), standard.as_str()] {
            let decoded = decode_key(raw).unwrap();
            let again = VapidKeys::from_private_bytes(&decoded).unwrap();
            assert_eq!(again.public_key(), keys.public_key());
        }
        assert!(VapidKeys::from_private_bytes(&[0; 32]).is_none());
        assert!(VapidKeys::from_private_bytes(&[1; 31]).is_none());
        assert!(!format!("{keys:?}").contains(&url));
    }
}
