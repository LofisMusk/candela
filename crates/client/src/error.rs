//! Errors of the client. They keep the server's stable error code, so apps
//! branch on [`ErrorCode`] and never on texts.

use std::fmt;

use serde::Deserialize;

/// Result of every fallible call of this crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why a call failed.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The server answered with an error (a problem document).
    #[error("{0}")]
    Api(ApiError),
    /// The server could not be reached or the connection broke. Worth retrying.
    #[error("cannot reach the server: {message}")]
    Network {
        /// Technical reason, without the address.
        message: String,
    },
    /// The server did not answer in time. Worth retrying.
    #[error("the server did not answer in time")]
    Timeout,
    /// There is no session, or the server ended it: show the sign-in screen.
    #[error("not signed in")]
    NotSignedIn,
    /// The address belongs to something other than a Candela server.
    #[error("this does not look like a Candela server")]
    NotACandelaServer,
    /// The server's answer could not be read (e.g. a much newer server).
    #[error("unexpected answer from the server: {message}")]
    InvalidResponse {
        /// What could not be read.
        message: String,
    },
    /// An argument is not valid; `message` says why and can be shown.
    #[error("{message}")]
    InvalidArgument {
        /// The reason, as a sentence for the user.
        message: String,
    },
    /// A redirect that does not belong to this sign-in attempt: ignore it.
    #[error("this sign-in link does not belong to the current attempt")]
    UnexpectedCallback,
    /// The platform's token store failed (e.g. a locked keyring). The session
    /// is kept, so the call can be repeated.
    #[error("cannot read the saved session: {message}")]
    TokenStore {
        /// The store's message.
        message: String,
    },
    /// The client was shut down.
    #[error("the client was shut down")]
    ShutDown,
}

impl Error {
    /// The server's error code, when the server answered with one.
    pub fn code(&self) -> Option<ErrorCode> {
        match self {
            Self::Api(err) => Some(err.code.clone()),
            _ => None,
        }
    }

    /// Whether the same call may succeed later without a change by the user:
    /// no connection, a timeout, rate limits and server failures.
    pub fn is_transient(&self) -> bool {
        match self {
            Self::Network { .. } | Self::Timeout => true,
            Self::Api(err) => err.status == 429 || err.status >= 500,
            _ => false,
        }
    }

    /// Seconds the server asked to wait before trying again.
    pub fn retry_after_secs(&self) -> Option<u64> {
        match self {
            Self::Api(err) => err.retry_after_secs,
            _ => None,
        }
    }

    /// One line for the user: the server's explanation, else the invalid
    /// fields, else its title, else this error's own text.
    pub fn user_message(&self) -> String {
        match self {
            Self::Api(err) => {
                if let Some(detail) = &err.detail {
                    detail.clone()
                } else if err.field_errors.is_empty() {
                    err.title.clone()
                } else {
                    err.field_errors
                        .iter()
                        .map(|f| format!("{}: {}", f.field, f.message))
                        .collect::<Vec<_>>()
                        .join("; ")
                }
            }
            other => other.to_string(),
        }
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::InvalidArgument {
            message: message.into(),
        }
    }

    pub(crate) fn network(message: impl fmt::Display) -> Self {
        Self::Network {
            message: message.to_string(),
        }
    }
}

impl From<reqwest::Error> for Error {
    fn from(err: reqwest::Error) -> Self {
        if err.is_timeout() {
            return Self::Timeout;
        }
        // Without the URL: messages end up in logs and on screen.
        let err = err.without_url();
        let mut message = err.to_string();
        // The useful part ("connection refused") is in the innermost cause.
        let mut source = std::error::Error::source(&err);
        while let Some(cause) = source {
            message = cause.to_string();
            source = cause.source();
        }
        Self::Network { message }
    }
}

/// An error answer of the server (RFC 9457 problem document).
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{title} ({status}, {code})")]
pub struct ApiError {
    /// HTTP status.
    pub status: u16,
    /// Stable machine-readable code.
    pub code: ErrorCode,
    /// Short text for people.
    pub title: String,
    /// Explanation of this occurrence, e.g. why an order was rejected.
    pub detail: Option<String>,
    /// Invalid request fields (`validation_failed`).
    pub field_errors: Vec<FieldError>,
    /// Seconds to wait before trying again (`Retry-After`).
    pub retry_after_secs: Option<u64>,
}

/// One invalid request field.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FieldError {
    /// Name of the field in the request.
    pub field: String,
    /// What is wrong with it.
    pub message: String,
}

#[derive(Default, Deserialize)]
struct Problem {
    code: Option<String>,
    title: Option<String>,
    detail: Option<String>,
    #[serde(default)]
    errors: Vec<FieldError>,
}

impl ApiError {
    /// Reads a non-2xx answer; it may also be a proxy's error page. The flag
    /// tells whether the answer was a problem document of a Candela server.
    pub(crate) fn from_parts(
        status: u16,
        retry_after_secs: Option<u64>,
        body: &[u8],
    ) -> (Self, bool) {
        let problem: Problem = serde_json::from_slice(body).unwrap_or_default();
        let from_server = problem.code.is_some();
        let code = match problem.code {
            Some(code) => ErrorCode::from_code(&code),
            None => match status {
                400 => ErrorCode::BadRequest,
                401 => ErrorCode::Unauthorized,
                404 => ErrorCode::NotFound,
                429 => ErrorCode::RateLimited,
                _ => ErrorCode::Internal,
            },
        };
        let err = Self {
            status,
            code,
            title: problem
                .title
                .unwrap_or_else(|| format!("The server answered with status {status}")),
            detail: problem.detail.filter(|d| !d.is_empty()),
            field_errors: problem.errors,
            retry_after_secs,
        };
        (err, from_server)
    }
}

macro_rules! error_codes {
    ($($(#[$doc:meta])* $variant:ident = $code:literal,)*) => {
        /// The server's stable error codes (`docs/api-*.md`). WebSocket errors use
        /// the same ones.
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum ErrorCode {
            $($(#[$doc])* $variant,)*
            /// A code this version does not know.
            Other(String),
        }

        impl ErrorCode {
            #[cfg(test)]
            pub(crate) const KNOWN: &'static [ErrorCode] = &[$(ErrorCode::$variant),*];

            /// The code for its wire form; unknown ones are kept as text.
            pub fn from_code(code: &str) -> Self {
                match code {
                    $($code => Self::$variant,)*
                    other => Self::Other(other.to_owned()),
                }
            }

            /// The wire form, e.g. `invalid_credentials`.
            pub fn as_code(&self) -> &str {
                match self {
                    $(Self::$variant => $code,)*
                    Self::Other(code) => code,
                }
            }
        }
    };
}

error_codes! {
    /// Some fields are invalid; see [`ApiError::field_errors`].
    ValidationFailed = "validation_failed",
    /// Malformed request.
    BadRequest = "bad_request",
    /// Wrong email/username or password, or passkey.
    InvalidCredentials = "invalid_credentials",
    /// Missing or invalid access token.
    Unauthorized = "unauthorized",
    /// Used or expired email or refresh token.
    InvalidToken = "invalid_token",
    /// The email address must be verified first: offer to resend the link.
    EmailNotVerified = "email_not_verified",
    /// The server takes no new accounts.
    RegistrationClosed = "registration_closed",
    /// Another account has this username.
    UsernameTaken = "username_taken",
    /// Too many requests; see [`ApiError::retry_after_secs`].
    RateLimited = "rate_limited",
    /// There is no such thing (or it belongs to someone else).
    NotFound = "not_found",
    /// No provider knows the symbol.
    UnknownSymbol = "unknown_symbol",
    /// The provider cannot serve this timeframe or range.
    Unsupported = "unsupported",
    /// The provider rejected the user's key.
    ProviderUnauthorized = "provider_unauthorized",
    /// The provider limits this server; try again later.
    ProviderRateLimited = "provider_rate_limited",
    /// The provider failed.
    ProviderError = "provider_error",
    /// The month's budget for paid history is used up: stop paging.
    DatabentoBudgetExceeded = "databento_budget_exceeded",
    /// The user may not do this.
    Forbidden = "forbidden",
    /// The name is in use.
    NameTaken = "name_taken",
    /// Too many of something.
    LimitReached = "limit_reached",
    /// Not enough money in the paper account.
    InsufficientFunds = "insufficient_funds",
    /// The paper engine refused the order.
    OrderRejected = "order_rejected",
    /// The file is too large.
    TooLarge = "too_large",
    /// The file type is not supported.
    UnsupportedType = "unsupported_type",
    /// The user's storage is full.
    QuotaExceeded = "quota_exceeded",
    /// Someone else changed it: fetch, merge, write again.
    VersionConflict = "version_conflict",
    /// A write without `If-Match`.
    PreconditionRequired = "precondition_required",
    /// The passkey request expired.
    ChallengeExpired = "challenge_expired",
    /// The passkey could not be verified.
    PasskeyRejected = "passkey_rejected",
    /// The passkey is registered already.
    PasskeyExists = "passkey_exists",
    /// Deleting the last way to sign in.
    LastCredential = "last_credential",
    /// This server cannot use passkeys.
    PasskeysUnavailable = "passkeys_unavailable",
    /// The native sign-in code is used, expired or not ours: start again.
    InvalidGrant = "invalid_grant",
    /// A web page of another origin (never for native apps).
    OriginNotAllowed = "origin_not_allowed",
    /// The server failed.
    Internal = "internal",
    /// WebSocket: the session's access token expired.
    TokenExpired = "token_expired",
    /// WebSocket: there was no such subscription.
    NotSubscribed = "not_subscribed",
    /// WebSocket: more than 100 symbols or 8 timeframes of one symbol.
    TooManySubscriptions = "too_many_subscriptions",
    /// WebSocket: updates were lost because the connection was too slow.
    Lagged = "lagged",
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_code())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_survive_the_round_trip() {
        for code in ErrorCode::KNOWN {
            assert_eq!(ErrorCode::from_code(code.as_code()), *code);
            assert!(!matches!(code, ErrorCode::Other(_)));
        }
        let new = ErrorCode::from_code("brand_new");
        assert_eq!(new, ErrorCode::Other("brand_new".into()));
        assert_eq!(new.to_string(), "brand_new");
    }

    #[test]
    fn problems_keep_everything_the_server_said() {
        let body = br#"{"type":"about:blank","title":"Order rejected","status":422,
            "code":"order_rejected","detail":"quantity below the minimum"}"#;
        let (err, from_server) = ApiError::from_parts(422, None, body);
        assert!(from_server);
        assert_eq!(err.code, ErrorCode::OrderRejected);
        let err = Error::Api(err);
        assert_eq!(err.user_message(), "quantity below the minimum");
        assert!(!err.is_transient());

        let body = br#"{"title":"Request validation failed","code":"validation_failed",
            "errors":[{"field":"limit","message":"too large"},{"field":"to","message":"bad"}]}"#;
        let err = Error::Api(ApiError::from_parts(422, None, body).0);
        assert_eq!(err.user_message(), "limit: too large; to: bad");
    }

    #[test]
    fn a_proxys_error_page_is_an_error_too() {
        let (err, from_server) = ApiError::from_parts(502, Some(7), b"<html>Bad Gateway</html>");
        assert!(!from_server);
        assert_eq!(err.code, ErrorCode::Internal);
        let err = Error::Api(err);
        assert!(err.is_transient());
        assert_eq!(err.retry_after_secs(), Some(7));
    }
}
