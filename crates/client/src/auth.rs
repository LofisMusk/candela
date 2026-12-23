//! Accounts and sign-in (`docs/api-auth.md`).

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use reqwest::{Method, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::ErrorCode;
use crate::http::Request;
use crate::token::Secret;
use crate::{Client, Error, Result};

/// Where the server sends the app back to after a passkey sign-in. The scheme
/// for the platform's web-auth session is `candela`.
pub const PASSKEY_REDIRECT_URI: &str = "candela://auth";

/// The signed-in user.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct User {
    /// Stable id.
    pub id: String,
    /// Email address, lower-cased.
    pub email: String,
    /// Username as typed at sign-up.
    pub username: String,
    /// Whether the email address was verified.
    pub email_verified: bool,
    /// `false` for accounts that only have passkeys: offer "Set a password".
    #[serde(default = "yes")]
    pub has_password: bool,
    /// When the account was made, UTC ms.
    pub created_at: i64,
}

fn yes() -> bool {
    true
}

/// Which form the passkey page opens with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasskeyScreen {
    /// "Sign in with a passkey".
    SignIn,
    /// "Create an account".
    SignUp,
}

/// One attempt to sign in with a passkey through the server's page. Keep it in
/// memory until the redirect arrives; it holds the secret half of PKCE.
#[derive(Clone)]
pub struct PasskeySignIn {
    url: String,
    state: String,
    verifier: Secret,
}

impl PasskeySignIn {
    /// The page to open in the platform's web-auth session or the browser.
    pub fn url(&self) -> String {
        self.url.clone()
    }

    fn new(client: &Client, screen: PasskeyScreen) -> Result<Self> {
        let verifier = random(32)?;
        let state = random(16)?;
        let mut url = client
            .server()
            .join(&["api", "v1", "auth", "native", "passkey"])?;
        url.query_pairs_mut()
            .append_pair("redirect_uri", PASSKEY_REDIRECT_URI)
            .append_pair("state", &state)
            .append_pair("code_challenge", &challenge(&verifier))
            .append_pair("code_challenge_method", "S256");
        if screen == PasskeyScreen::SignUp {
            url.query_pairs_mut().append_pair("screen", "signup");
        }
        Ok(Self {
            url: url.into(),
            state,
            verifier: Secret::new(verifier),
        })
    }

    /// The code in the redirect, if it answers this attempt.
    fn code(&self, callback: &str) -> Result<Secret> {
        let url = Url::parse(callback).map_err(|_| Error::UnexpectedCallback)?;
        // `candela://auth` and `candela://auth/` are the same place.
        let ours = url.scheme() == "candela"
            && url.host_str() == Some("auth")
            && matches!(url.path(), "" | "/");
        let param = |name: &str| {
            url.query_pairs()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.into_owned())
        };
        if !ours || param("state").as_deref() != Some(self.state.as_str()) {
            return Err(Error::UnexpectedCallback);
        }
        param("code")
            .filter(|code| !code.is_empty())
            .map(Secret::new)
            .ok_or(Error::UnexpectedCallback)
    }
}

impl std::fmt::Debug for PasskeySignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PasskeySignIn").finish_non_exhaustive()
    }
}

/// `n` random bytes as base64url without padding.
fn random(n: usize) -> Result<String> {
    let mut bytes = vec![0; n];
    getrandom::fill(&mut bytes)
        .map_err(|err| Error::invalid(format!("No random numbers from the system: {err}")))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// The `S256` code challenge of RFC 7636.
fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

#[derive(Serialize)]
struct SignInBody {
    identifier: String,
    password: Secret,
}

#[derive(Serialize)]
struct RegisterBody {
    email: String,
    username: String,
    password: Secret,
}

#[derive(Serialize)]
struct EmailBody {
    email: String,
}

#[derive(Serialize)]
struct NativeTokenBody {
    code: Secret,
    code_verifier: Secret,
}

impl Client {
    /// Signs in with an email address or a username. Codes to expect:
    /// `InvalidCredentials`, `EmailNotVerified` (offer to resend the link) and
    /// `RateLimited`.
    pub async fn sign_in(&self, identifier: String, password: String) -> Result<User> {
        let body = SignInBody {
            identifier,
            password: Secret::new(password),
        };
        let req = Request::new(Method::POST, &["auth", "login"]).json(&body)?;
        self.exchange(req).await
    }

    /// Continues the session of the last start, if there is one. `Ok(None)`
    /// means "show the sign-in screen". A transient error (no network) keeps the
    /// session: show the app offline and try again.
    pub async fn resume(&self) -> Result<Option<User>> {
        let session = self.session().clone();
        self.run(async move {
            if !session.is_stored().await? {
                return Ok(None);
            }
            match session.access_token(std::time::Duration::ZERO).await {
                Ok(_) => Ok(session.user()),
                Err(Error::NotSignedIn) => Ok(None),
                Err(err) => Err(err),
            }
        })
        .await
    }

    /// Signs out: forgets both tokens, ends every subscription and revokes the
    /// session on the server. Without a connection the user is signed out all the
    /// same. The only error is a token store that did not remove the token.
    pub async fn sign_out(&self) -> Result<()> {
        // Not `run`: it goes on when the caller stops waiting.
        let task = self.handle().spawn(self.session().clone().sign_out());
        task.await.unwrap_or(Err(Error::ShutDown))
    }

    /// The signed-in user as of the last sign-in or refresh.
    pub fn current_user(&self) -> Option<User> {
        self.session().user()
    }

    /// Reads the user from the server.
    pub async fn me(&self) -> Result<User> {
        self.fetch(Request::get(&["auth", "me"])).await
    }

    /// Creates an account. Whatever the outcome for the address, the answer is
    /// the same: tell the user to check their inbox.
    pub async fn register(&self, email: String, username: String, password: String) -> Result<()> {
        let body = RegisterBody {
            email,
            username,
            password: Secret::new(password),
        };
        self.post_public(&["auth", "register"], &body).await
    }

    /// Sends the verification link again.
    pub async fn resend_verification(&self, email: String) -> Result<()> {
        self.post_public(&["auth", "resend-verification"], &EmailBody { email })
            .await
    }

    /// Sends a link for a new password (also to set the first one).
    pub async fn forgot_password(&self, email: String) -> Result<()> {
        self.post_public(&["auth", "forgot-password"], &EmailBody { email })
            .await
    }

    /// Whether the server can use passkeys at all. Counts as a sign-in attempt
    /// for the rate limit, so ask once per server.
    pub async fn passkeys_available(&self) -> Result<bool> {
        let empty = serde_json::Map::new();
        match self
            .post_public(&["auth", "passkeys", "login", "options"], &empty)
            .await
        {
            Ok(()) => Ok(true),
            Err(err) if err.code() == Some(ErrorCode::PasskeysUnavailable) => Ok(false),
            Err(err) => Err(err),
        }
    }

    /// Prepares a passkey sign-in: open [`PasskeySignIn::url`] and pass the
    /// `candela://auth?…` redirect to [`Client::finish_passkey_sign_in`].
    pub fn begin_passkey_sign_in(&self, screen: PasskeyScreen) -> Result<PasskeySignIn> {
        PasskeySignIn::new(self, screen)
    }

    /// Exchanges the code of the redirect for a session, within 60 seconds.
    /// [`Error::UnexpectedCallback`]: not an answer to this attempt, keep
    /// waiting. `InvalidGrant`: the code is used up, start again.
    pub async fn finish_passkey_sign_in(
        &self,
        attempt: PasskeySignIn,
        callback_url: String,
    ) -> Result<User> {
        let body = NativeTokenBody {
            code: attempt.code(&callback_url)?,
            code_verifier: attempt.verifier,
        };
        let req = Request::new(Method::POST, &["auth", "native", "token"]).json(&body)?;
        self.exchange(req).await
    }

    /// Sends a request that answers with a token pair and starts the session.
    async fn exchange(&self, req: Request) -> Result<User> {
        let session = self.session().clone();
        self.run(async move {
            let res = session.http().send(&req, None).await?.into_result()?;
            session.sign_in(res.json()?).await
        })
        .await
    }

    /// A `POST` without a token whose answer does not matter.
    async fn post_public(&self, path: &[&str], body: &impl Serialize) -> Result<()> {
        let req = Request::new(Method::POST, path).json(body)?;
        let session = self.session().clone();
        self.run(async move { session.http().send(&req, None).await?.into_result() })
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn challenge_matches_rfc_7636() {
        // RFC 7636, appendix B.
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert_eq!(random(32).unwrap().len(), 43);
        assert_ne!(random(16).unwrap(), random(16).unwrap());
    }

    #[test]
    fn only_the_redirect_of_this_attempt_counts() {
        let attempt = PasskeySignIn {
            url: String::new(),
            state: "abc".into(),
            verifier: Secret::new("v".into()),
        };
        let code = attempt.code("candela://auth?code=x%2Fy&state=abc").unwrap();
        assert_eq!(code.expose(), "x/y");
        assert!(attempt.code("candela://auth/?code=x&state=abc").is_ok());
        for other in [
            "candela://auth?code=x&state=other",
            "candela://auth?code=x",
            "candela://auth?state=abc",
            "candela://auth?code=&state=abc",
            "candela://elsewhere?code=x&state=abc",
            "https://auth?code=x&state=abc",
            "nonsense",
        ] {
            assert_eq!(
                attempt.code(other),
                Err(Error::UnexpectedCallback),
                "{other}"
            );
        }
    }
}
