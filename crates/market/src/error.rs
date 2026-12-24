//! Error type shared by all providers.

/// Errors returned by providers. Messages never contain credentials or
/// signed URLs.
#[derive(Debug, Clone, thiserror::Error)]
pub enum Error {
    /// The provider does not know this ticker.
    #[error("unknown ticker `{0}`")]
    NotFound(String),
    /// The request cannot be served by this provider (timeframe, range, …).
    #[error("unsupported request: {0}")]
    Unsupported(String),
    /// Credentials are missing, invalid or lack the required plan.
    #[error("provider rejected the credentials")]
    Unauthorized,
    /// Still rate limited after all retries.
    #[error("rate limited by the provider")]
    RateLimited,
    /// Unexpected HTTP status (after retries for 5xx).
    #[error("provider returned HTTP {status}: {message}")]
    Http {
        /// HTTP status code.
        status: u16,
        /// Start of the response body.
        message: String,
    },
    /// Network or TLS failure.
    #[error("transport error: {0}")]
    Transport(String),
    /// The response did not have the expected shape.
    #[error("unexpected response: {0}")]
    Parse(String),
    /// The real-time connection failed or the provider reported an error.
    #[error("stream error: {0}")]
    Stream(String),
}

/// Result alias for this crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::Parse(e.to_string())
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        // `without_url` keeps query strings (which may be signed) out of logs.
        Self::Transport(e.without_url().to_string())
    }
}

impl From<tokio_tungstenite::tungstenite::Error> for Error {
    fn from(e: tokio_tungstenite::tungstenite::Error) -> Self {
        use tokio_tungstenite::tungstenite::Error as WsError;
        match e {
            // The HTTP upgrade response may echo the request; keep the status only.
            WsError::Http(resp) => {
                Self::Stream(format!("handshake failed: HTTP {}", resp.status()))
            }
            other => Self::Stream(other.to_string()),
        }
    }
}
