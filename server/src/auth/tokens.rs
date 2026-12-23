//! Access tokens (JWT, HS256) and opaque one-time / refresh tokens.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64URL};
use hkdf::Hkdf;
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

/// Lifetime of an access token.
pub const ACCESS_TOKEN_TTL: Duration = Duration::minutes(15);
/// Lifetime of a refresh token; every refresh extends the session by this much.
pub const REFRESH_TOKEN_TTL: Duration = Duration::days(30);
/// How long a refresh can be repeated with the same token, for clients that lost
/// the answer (owner, Dec 2026). Later it counts as theft.
pub const REFRESH_GRACE: Duration = Duration::seconds(30);
/// Lifetime of an email-verification link.
pub const VERIFY_EMAIL_TTL: Duration = Duration::hours(24);
/// Lifetime of a password-reset link.
pub const RESET_PASSWORD_TTL: Duration = Duration::hours(1);

const SECRET_LEN: usize = 32;

/// A random secret bound to a database row: `<row uuid>.<base64url secret>`.
///
/// Only `SHA-256(secret)` is stored, so a database leak does not leak usable
/// tokens. Lookups go by the row id and the hash is compared in constant time.
pub struct OpaqueToken {
    pub id: Uuid,
    secret: [u8; SECRET_LEN],
}

impl OpaqueToken {
    /// A new token for row `id` with a fresh random secret.
    pub fn generate(id: Uuid) -> Result<Self, getrandom::Error> {
        let mut secret = [0u8; SECRET_LEN];
        getrandom::fill(&mut secret)?;
        Ok(Self { id, secret })
    }

    /// Parses a token sent by a client. `None` if malformed.
    pub fn parse(token: &str) -> Option<Self> {
        let (id, secret) = token.trim().split_once('.')?;
        let id = Uuid::try_parse(id).ok()?;
        let secret = B64URL.decode(secret).ok()?.try_into().ok()?;
        Some(Self { id, secret })
    }

    /// The value handed to the client. Never log it.
    pub fn encode(&self) -> String {
        format!("{}.{}", self.id.simple(), B64URL.encode(self.secret))
    }

    /// `SHA-256(secret)`, the value stored in the database.
    pub fn hash(&self) -> Vec<u8> {
        Sha256::digest(self.secret).to_vec()
    }

    /// Constant-time comparison with a stored hash.
    pub fn matches(&self, stored_hash: &[u8]) -> bool {
        self.hash().as_slice().ct_eq(stored_hash).into()
    }
}

/// Derives the token that replaces a refresh token.
///
/// The successor follows from the old token and a server secret instead of being
/// random, so a client that lost the answer to a refresh can be given the same token
/// again although only hashes are stored. Neither the old token nor the database is
/// enough to work it out.
pub struct RefreshKey(Hkdf<Sha256>);

impl RefreshKey {
    /// `secret` is `CANDELA_JWT_SECRET`: whoever has it can issue access tokens anyway.
    pub fn new(secret: &[u8]) -> Self {
        Self(Hkdf::new(Some(b"candela refresh token v1"), secret))
    }

    /// The token that follows `token` in the same session. Always the same one.
    pub fn successor(&self, token: &OpaqueToken) -> Result<OpaqueToken, hkdf::InvalidLength> {
        let mut secret = [0u8; SECRET_LEN];
        self.0
            .expand_multi_info(&[token.id.as_bytes(), &token.secret], &mut secret)?;
        Ok(OpaqueToken {
            id: token.id,
            secret,
        })
    }
}

/// Access-token claims.
#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    /// User id.
    pub sub: Uuid,
    /// Session id (the refresh-token family this access token belongs to).
    pub sid: Uuid,
    pub iat: i64,
    pub exp: i64,
}

/// HS256 keys derived from `CANDELA_JWT_SECRET`.
pub struct JwtKeys {
    encoding: EncodingKey,
    decoding: DecodingKey,
    validation: Validation,
}

impl JwtKeys {
    pub fn new(secret: &[u8]) -> Result<Self, jsonwebtoken::errors::Error> {
        let mut validation = Validation::new(Algorithm::HS256);
        validation.leeway = 30;
        validation.set_required_spec_claims(&["exp", "sub"]);
        Ok(Self {
            encoding: EncodingKey::from_secret(secret)?,
            decoding: DecodingKey::from_secret(secret)?,
            validation,
        })
    }

    pub fn issue(
        &self,
        user_id: Uuid,
        session_id: Uuid,
        now: OffsetDateTime,
    ) -> Result<String, jsonwebtoken::errors::Error> {
        let claims = Claims {
            sub: user_id,
            sid: session_id,
            iat: now.unix_timestamp(),
            exp: (now + ACCESS_TOKEN_TTL).unix_timestamp(),
        };
        jsonwebtoken::encode(&Header::new(Algorithm::HS256), &claims, &self.encoding)
    }

    pub fn verify(&self, token: &str) -> Option<Claims> {
        jsonwebtoken::decode::<Claims>(token, &self.decoding, &self.validation)
            .ok()
            .map(|data| data.claims)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opaque_token_roundtrip_and_compare() {
        let token = OpaqueToken::generate(Uuid::new_v4()).unwrap();
        let encoded = token.encode();
        let parsed = OpaqueToken::parse(&encoded).unwrap();
        assert_eq!(parsed.id, token.id);
        assert!(parsed.matches(&token.hash()));

        let other = OpaqueToken::generate(token.id).unwrap();
        assert!(!other.matches(&token.hash()));
        assert!(!parsed.matches(&[]));
    }

    #[test]
    fn opaque_token_rejects_garbage() {
        assert!(OpaqueToken::parse("").is_none());
        assert!(OpaqueToken::parse("not-a-uuid.abc").is_none());
        let id = Uuid::new_v4().simple().to_string();
        assert!(OpaqueToken::parse(&id).is_none());
        assert!(OpaqueToken::parse(&format!("{id}.c2hvcnQ")).is_none());
    }

    #[test]
    fn a_successor_follows_from_the_token_and_the_server_secret() {
        let key = RefreshKey::new(b"0123456789abcdef0123456789abcdef");
        let first = OpaqueToken::generate(Uuid::new_v4()).unwrap();
        let second = key.successor(&first).unwrap();
        assert_eq!(second.id, first.id);
        assert!(!second.matches(&first.hash()));
        assert!(key.successor(&first).unwrap().matches(&second.hash()));
        assert!(!key.successor(&second).unwrap().matches(&second.hash()));

        // Another secret, another token or another session: something else.
        let other_key = RefreshKey::new(b"another-secret-another-secret-xx");
        assert!(!other_key.successor(&first).unwrap().matches(&second.hash()));
        let other = OpaqueToken::generate(first.id).unwrap();
        assert!(!key.successor(&other).unwrap().matches(&second.hash()));
        let moved = OpaqueToken {
            id: Uuid::new_v4(),
            secret: first.secret,
        };
        assert!(!key.successor(&moved).unwrap().matches(&second.hash()));
    }

    #[test]
    fn jwt_roundtrip_and_expiry() {
        let keys = JwtKeys::new(b"0123456789abcdef0123456789abcdef").unwrap();
        let (user, session) = (Uuid::new_v4(), Uuid::new_v4());
        let now = OffsetDateTime::now_utc();

        let claims = keys
            .verify(&keys.issue(user, session, now).unwrap())
            .unwrap();
        assert_eq!((claims.sub, claims.sid), (user, session));
        assert_eq!(claims.exp - claims.iat, ACCESS_TOKEN_TTL.whole_seconds());

        let expired = keys.issue(user, session, now - Duration::hours(1)).unwrap();
        assert!(keys.verify(&expired).is_none());

        let other = JwtKeys::new(b"another-secret-another-secret-xx").unwrap();
        assert!(
            other
                .verify(&keys.issue(user, session, now).unwrap())
                .is_none()
        );
    }
}
