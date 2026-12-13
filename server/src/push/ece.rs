//! Message encryption for Web Push (RFC 8291) with the `aes128gcm` content
//! coding (RFC 8188). Shared by Web Push to the PWA and UnifiedPush: both
//! deliver an encrypted body to a push endpoint that only the receiving
//! device can decrypt.
//!
//! Each message uses a fresh ephemeral P-256 key and a random 16-byte salt.
//! The body is a single record: the header (`salt ‖ rs ‖ idlen ‖ keyid`, where
//! `keyid` is the ephemeral public key) followed by the AES-128-GCM ciphertext
//! of `plaintext ‖ 0x02` (the last-record delimiter, no padding).

use aes_gcm::{
    Aes128Gcm, KeyInit, Nonce,
    aead::{Aead, Payload},
};
use hkdf::Hkdf;
use p256::{PublicKey, SecretKey, ecdh, elliptic_curve::sec1::ToSec1Point};
use sha2::Sha256;

/// Length of the subscription's authentication secret (`auth`).
pub const AUTH_SECRET_LEN: usize = 16;
/// Length of an uncompressed P-256 public key (`p256dh`).
pub const PUBLIC_KEY_LEN: usize = 65;
/// Record size written in the header. Push services accept bodies of at least
/// 4096 bytes (RFC 8030 section 7.2), so one record always holds the message.
const RECORD_SIZE: u32 = 4096;
const SALT_LEN: usize = 16;
const HEADER_LEN: usize = SALT_LEN + 4 + 1 + PUBLIC_KEY_LEN;
/// AES-GCM tag plus the padding delimiter.
const OVERHEAD: usize = 16 + 1;
/// The largest plaintext that fits into one 4096-byte body.
pub const MAX_PLAINTEXT: usize = RECORD_SIZE as usize - HEADER_LEN - OVERHEAD;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum EceError {
    #[error("the subscription's p256dh key is not an uncompressed P-256 point")]
    BadPublicKey,
    #[error("the subscription's auth secret must be {AUTH_SECRET_LEN} bytes")]
    BadAuthSecret,
    #[error("the message is longer than {MAX_PLAINTEXT} bytes")]
    TooLong,
    #[error("cannot generate random bytes")]
    Random,
    #[error("encryption failed")]
    Encrypt,
    #[error("the message cannot be decrypted")]
    Decrypt,
}

/// The receiving device's keys, from its push subscription.
#[derive(Clone)]
pub struct ReceiverKeys {
    public: PublicKey,
    public_bytes: [u8; PUBLIC_KEY_LEN],
    auth: [u8; AUTH_SECRET_LEN],
}

impl std::fmt::Debug for ReceiverKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ReceiverKeys { .. }")
    }
}

impl ReceiverKeys {
    /// `p256dh`: the 65-byte uncompressed point; `auth`: the 16-byte secret.
    pub fn new(p256dh: &[u8], auth: &[u8]) -> Result<Self, EceError> {
        let public_bytes: [u8; PUBLIC_KEY_LEN] =
            p256dh.try_into().map_err(|_| EceError::BadPublicKey)?;
        if public_bytes[0] != 0x04 {
            return Err(EceError::BadPublicKey);
        }
        let public =
            PublicKey::from_sec1_bytes(&public_bytes).map_err(|_| EceError::BadPublicKey)?;
        let auth = auth.try_into().map_err(|_| EceError::BadAuthSecret)?;
        Ok(Self {
            public,
            public_bytes,
            auth,
        })
    }
}

/// Encrypts `plaintext` for `receiver` with a fresh ephemeral key and salt.
pub fn encrypt(receiver: &ReceiverKeys, plaintext: &[u8]) -> Result<Vec<u8>, EceError> {
    let mut salt = [0u8; SALT_LEN];
    getrandom::fill(&mut salt).map_err(|_| EceError::Random)?;
    encrypt_with(receiver, plaintext, &random_secret_key()?, &salt)
}

/// A random P-256 private key.
pub fn random_secret_key() -> Result<SecretKey, EceError> {
    // A random 32-byte string is a valid scalar except with probability ~2^-32;
    // retry in that case.
    loop {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|_| EceError::Random)?;
        if let Ok(key) = SecretKey::from_slice(&bytes) {
            return Ok(key);
        }
    }
}

/// The uncompressed SEC1 encoding of `key`'s public key.
pub fn public_bytes(key: &PublicKey) -> [u8; PUBLIC_KEY_LEN] {
    key.to_uncompressed_point().into()
}

/// Decrypts a single-record body as the receiving device does (RFC 8291
/// section 3.4). The server never needs it; tests use it to check deliveries.
pub fn decrypt(receiver: &SecretKey, auth: &[u8], body: &[u8]) -> Result<Vec<u8>, EceError> {
    if body.len() < HEADER_LEN + OVERHEAD || body[20] as usize != PUBLIC_KEY_LEN {
        return Err(EceError::Decrypt);
    }
    let (salt, sender) = (&body[..SALT_LEN], &body[21..HEADER_LEN]);
    let sender = PublicKey::from_sec1_bytes(sender).map_err(|_| EceError::Decrypt)?;
    let shared = ecdh::diffie_hellman(receiver.to_nonzero_scalar(), sender.as_affine());
    let mut key_info = b"WebPush: info\0".to_vec();
    key_info.extend_from_slice(&public_bytes(&receiver.public_key()));
    key_info.extend_from_slice(&body[21..HEADER_LEN]);
    let mut ikm = [0u8; 32];
    Hkdf::<Sha256>::new(Some(auth), shared.raw_secret_bytes())
        .expand(&key_info, &mut ikm)
        .map_err(|_| EceError::Decrypt)?;
    let hkdf = Hkdf::<Sha256>::new(Some(salt), &ikm);
    let (mut cek, mut nonce) = ([0u8; 16], [0u8; 12]);
    hkdf.expand(b"Content-Encoding: aes128gcm\0", &mut cek)
        .map_err(|_| EceError::Decrypt)?;
    hkdf.expand(b"Content-Encoding: nonce\0", &mut nonce)
        .map_err(|_| EceError::Decrypt)?;
    let mut plain = Aes128Gcm::new_from_slice(&cek)
        .map_err(|_| EceError::Decrypt)?
        .decrypt(&Nonce::from(nonce), &body[HEADER_LEN..])
        .map_err(|_| EceError::Decrypt)?;
    // Strip the padding: zeros after the 0x02 delimiter of the last record.
    while plain.last() == Some(&0) {
        plain.pop();
    }
    match plain.pop() {
        Some(0x02) => Ok(plain),
        _ => Err(EceError::Decrypt),
    }
}

/// [`encrypt`] with a given ephemeral key and salt (deterministic; tests).
fn encrypt_with(
    receiver: &ReceiverKeys,
    plaintext: &[u8],
    ephemeral: &SecretKey,
    salt: &[u8; SALT_LEN],
) -> Result<Vec<u8>, EceError> {
    if plaintext.len() > MAX_PLAINTEXT {
        return Err(EceError::TooLong);
    }
    let sender_public = public_bytes(&ephemeral.public_key());

    // RFC 8291 section 3.3: combine the ECDH secret with the auth secret.
    let shared = ecdh::diffie_hellman(ephemeral.to_nonzero_scalar(), receiver.public.as_affine());
    let mut key_info = Vec::with_capacity(14 + 2 * PUBLIC_KEY_LEN);
    key_info.extend_from_slice(b"WebPush: info\0");
    key_info.extend_from_slice(&receiver.public_bytes);
    key_info.extend_from_slice(&sender_public);
    let mut ikm = [0u8; 32];
    Hkdf::<Sha256>::new(Some(&receiver.auth), shared.raw_secret_bytes())
        .expand(&key_info, &mut ikm)
        .map_err(|_| EceError::Encrypt)?;

    // RFC 8188 section 2.2/2.3: content-encryption key and nonce.
    let hkdf = Hkdf::<Sha256>::new(Some(salt), &ikm);
    let mut cek = [0u8; 16];
    let mut nonce = [0u8; 12];
    hkdf.expand(b"Content-Encoding: aes128gcm\0", &mut cek)
        .map_err(|_| EceError::Encrypt)?;
    hkdf.expand(b"Content-Encoding: nonce\0", &mut nonce)
        .map_err(|_| EceError::Encrypt)?;

    let mut record = Vec::with_capacity(plaintext.len() + 1);
    record.extend_from_slice(plaintext);
    record.push(0x02);
    let cipher = Aes128Gcm::new_from_slice(&cek).map_err(|_| EceError::Encrypt)?;
    // Sequence number 0: the nonce is used as derived.
    let ciphertext = cipher
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: &record,
                aad: &[],
            },
        )
        .map_err(|_| EceError::Encrypt)?;

    let mut body = Vec::with_capacity(HEADER_LEN + ciphertext.len());
    body.extend_from_slice(salt);
    body.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    // `PUBLIC_KEY_LEN` (65) fits in the one-byte `idlen`.
    body.push(PUBLIC_KEY_LEN as u8);
    body.extend_from_slice(&sender_public);
    body.extend_from_slice(&ciphertext);
    Ok(body)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};

    use super::*;

    fn b64(s: &str) -> Vec<u8> {
        B64.decode(s).unwrap()
    }

    /// RFC 8291 section 5 / appendix A.
    #[test]
    fn rfc8291_test_vector() {
        let plaintext = b"When I grow up, I want to be a watermelon";
        let as_private =
            SecretKey::from_slice(&b64("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw")).unwrap();
        assert_eq!(
            B64.encode(public_bytes(&as_private.public_key())),
            "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8"
        );
        let receiver = ReceiverKeys::new(
            &b64("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4"),
            &b64("BTBZMqHH6r4Tts7J_aSIgg"),
        )
        .unwrap();
        let salt: [u8; 16] = b64("DGv6ra1nlYgDCS1FRnbzlw").try_into().unwrap();

        let body = encrypt_with(&receiver, plaintext, &as_private, &salt).unwrap();
        let ua_private =
            SecretKey::from_slice(&b64("q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94")).unwrap();
        assert_eq!(
            decrypt(&ua_private, &b64("BTBZMqHH6r4Tts7J_aSIgg"), &body).unwrap(),
            plaintext
        );
        assert_eq!(
            decrypt(&ua_private, &[0; 16], &body).unwrap_err(),
            EceError::Decrypt
        );
        assert_eq!(
            B64.encode(body),
            "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN"
        );
    }

    #[test]
    fn roundtrip_with_fresh_keys() {
        let ua = random_secret_key().unwrap();
        let auth = [9u8; 16];
        let receiver = ReceiverKeys::new(&public_bytes(&ua.public_key()), &auth).unwrap();
        let a = encrypt(&receiver, b"hello").unwrap();
        let b = encrypt(&receiver, b"hello").unwrap();
        assert_ne!(a, b, "salt and ephemeral key must be fresh");
        assert_eq!(decrypt(&ua, &auth, &a).unwrap(), b"hello");
        assert_eq!(decrypt(&ua, &auth, &b).unwrap(), b"hello");

        let max = vec![b'x'; MAX_PLAINTEXT];
        assert_eq!(encrypt(&receiver, &max).unwrap().len(), 4096);
        assert_eq!(
            encrypt(&receiver, &[b'x'; MAX_PLAINTEXT + 1]),
            Err(EceError::TooLong)
        );
    }

    #[test]
    fn rejects_bad_keys() {
        let ua = random_secret_key().unwrap();
        let point = public_bytes(&ua.public_key());
        assert_eq!(
            ReceiverKeys::new(&point[..64], &[0; 16]).unwrap_err(),
            EceError::BadPublicKey
        );
        let mut off_curve = point;
        off_curve[64] ^= 1;
        assert_eq!(
            ReceiverKeys::new(&off_curve, &[0; 16]).unwrap_err(),
            EceError::BadPublicKey
        );
        assert_eq!(
            ReceiverKeys::new(&point, &[0; 15]).unwrap_err(),
            EceError::BadAuthSecret
        );
        assert!(
            format!("{:?}", ReceiverKeys::new(&point, &[0; 16]).unwrap()) == "ReceiverKeys { .. }"
        );
    }
}
