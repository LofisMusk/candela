//! Errors as the apps see them.

use candela_client::Error;

/// A failed call. `code` is the server's error code (`invalid_credentials`,
/// `unknown_symbol`, …) or one of ours (`network`, `timeout`, `not_signed_in`,
/// `not_a_candela_server`, `invalid_argument`, `invalid_response`,
/// `token_store`, `shut_down`, `chart`); `message` is ready to show.
#[derive(Debug, Clone, thiserror::Error, uniffi::Error)]
pub enum FfiError {
    /// The session is over or never began: show the sign-in screen.
    #[error("{message}")]
    NotSignedIn {
        /// Text to show.
        message: String,
    },
    /// Worth trying again later (offline, timeout, the server is busy): keep
    /// what is on screen.
    #[error("{message}")]
    Transient {
        /// Machine-readable code.
        code: String,
        /// Text to show.
        message: String,
    },
    /// Anything else: the server refused or the input is wrong.
    #[error("{message}")]
    Failed {
        /// Machine-readable code.
        code: String,
        /// Text to show.
        message: String,
        /// Form fields the server named (`field` → message), for inline errors.
        fields: Vec<FieldMessage>,
    },
}

/// A message for one form field.
#[derive(Debug, Clone, uniffi::Record)]
pub struct FieldMessage {
    /// The field's name in the API (`email`, `username`, …).
    pub field: String,
    /// Text to show next to it.
    pub message: String,
}

impl FfiError {
    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::Failed {
            code: "invalid_argument".into(),
            message: message.into(),
            fields: Vec::new(),
        }
    }

    pub(crate) fn chart(message: impl Into<String>) -> Self {
        Self::Failed {
            code: "chart".into(),
            message: message.into(),
            fields: Vec::new(),
        }
    }
}

impl From<Error> for FfiError {
    fn from(e: Error) -> Self {
        let message = e.user_message();
        let code = match &e {
            Error::Api(api) => api.code.as_code().to_owned(),
            Error::Network { .. } => "network".into(),
            Error::Timeout => "timeout".into(),
            Error::NotSignedIn => return Self::NotSignedIn { message },
            Error::NotACandelaServer => "not_a_candela_server".into(),
            Error::InvalidResponse { .. } => "invalid_response".into(),
            Error::InvalidArgument { .. } => "invalid_argument".into(),
            Error::UnexpectedCallback => "unexpected_callback".into(),
            Error::TokenStore { .. } => "token_store".into(),
            Error::ShutDown => "shut_down".into(),
            _ => "error".into(),
        };
        if e.is_transient() {
            return Self::Transient { code, message };
        }
        let fields = match &e {
            Error::Api(api) => api
                .field_errors
                .iter()
                .map(|f| FieldMessage {
                    field: f.field.clone(),
                    message: f.message.clone(),
                })
                .collect(),
            _ => Vec::new(),
        };
        Self::Failed {
            code,
            message,
            fields,
        }
    }
}

/// `Result` of the exported functions.
pub type FfiResult<T> = Result<T, FfiError>;
