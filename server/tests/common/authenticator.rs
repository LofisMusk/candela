//! A software authenticator for the passkey tests (webauthn-authenticator-rs's
//! `SoftPasskey`), shared by `tests/passkeys.rs` and `tests/native_auth.rs`.

use serde_json::{Value, json};
use url::Url;
use webauthn_authenticator_rs::{WebauthnAuthenticator, softpasskey::SoftPasskey};
use webauthn_rs::prelude::{CreationChallengeResponse, RequestChallengeResponse};

/// The origin of the test server (`CANDELA_PUBLIC_URL`).
pub const ORIGIN: &str = "https://candela.test";

/// A software authenticator that behaves like a platform passkey provider.
///
/// `SoftPasskey` cannot store discoverable credentials, so this wrapper does
/// what the browser and the provider would: it remembers the user handle of
/// each credential it created, offers its own credentials whatever
/// `allowCredentials` says, and returns the user handle with the assertion.
pub struct Authenticator {
    pub soft: SoftPasskey,
    /// (credential id, user handle)
    pub creds: Vec<(Vec<u8>, Vec<u8>)>,
}

impl Authenticator {
    pub fn new() -> Self {
        Self {
            soft: SoftPasskey::new(true),
            creds: Vec::new(),
        }
    }

    /// Answers `navigator.credentials.create()`; returns the credential JSON.
    pub fn create(&mut self, options: &Value) -> Value {
        let ccr: CreationChallengeResponse = serde_json::from_value(options.clone()).unwrap();
        let user_handle = ccr.public_key.user.id.to_vec();
        let reg = self
            .soft
            .do_registration(Url::parse(ORIGIN).unwrap(), ccr)
            .unwrap();
        self.creds.push((reg.raw_id.to_vec(), user_handle));
        serde_json::to_value(reg).unwrap()
    }

    /// Answers `navigator.credentials.get()` with this authenticator's credentials.
    pub fn get(&mut self, options: &Value) -> Value {
        let mut options = options.clone();
        options["publicKey"]["allowCredentials"] = Value::Array(
            self.creds
                .iter()
                .map(|(id, _)| json!({ "type": "public-key", "id": b64(id) }))
                .collect(),
        );
        let rcr: RequestChallengeResponse = serde_json::from_value(options).unwrap();
        let mut cred = self
            .soft
            .do_authentication(Url::parse(ORIGIN).unwrap(), rcr)
            .unwrap();
        let handle = self
            .creds
            .iter()
            .find(|(id, _)| id[..] == cred.raw_id[..])
            .map(|(_, h)| h.clone())
            .unwrap();
        cred.response.user_handle = Some(handle);
        serde_json::to_value(cred).unwrap()
    }
}

pub fn b64(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}
