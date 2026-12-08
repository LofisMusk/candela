//! Environment-based configuration, validated once at startup.
//!
//! Every variable is documented in `deploy/.env.example` and `docs/self-hosting.md`.
//! [`Config::from_lookup`] collects *all* problems before failing, so an operator
//! fixes a broken `.env` in one go instead of one restart per mistake.

use std::{fmt, net::SocketAddr, str::FromStr};

use base64::{Engine, engine::general_purpose::STANDARD as B64};
use url::Url;

/// Minimum length of `CANDELA_JWT_SECRET` in bytes (HS256 wants at least 256 bits).
pub const MIN_JWT_SECRET_LEN: usize = 32;

/// Who may create an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistrationMode {
    /// Anyone can register; the email address must be verified before logging in.
    Open,
    /// Nobody can register through the API.
    Closed,
}

impl FromStr for RegistrationMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "open" => Ok(Self::Open),
            "closed" => Ok(Self::Closed),
            "invite" => Err("`invite` is not supported yet; use `open` or `closed`".into()),
            other => Err(format!("expected `open` or `closed`, got `{other}`")),
        }
    }
}

/// How the SMTP connection is secured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmtpTls {
    /// Plain connection upgraded with STARTTLS (usually port 587). Default.
    StartTls,
    /// Implicit TLS from the first byte (usually port 465).
    Tls,
    /// No encryption. Only for a local relay or a test catcher such as Mailpit.
    None,
}

impl FromStr for SmtpTls {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "starttls" => Ok(Self::StartTls),
            "tls" => Ok(Self::Tls),
            "none" => Ok(Self::None),
            other => Err(format!(
                "expected `starttls`, `tls` or `none`, got `{other}`"
            )),
        }
    }
}

/// SMTP settings. Absent when `SMTP_HOST` is unset: emails are then logged instead of sent.
#[derive(Clone)]
pub struct SmtpConfig {
    pub host: String,
    pub port: u16,
    pub tls: SmtpTls,
    pub user: Option<String>,
    pub password: Option<String>,
    pub from: String,
}

impl fmt::Debug for SmtpConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SmtpConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("tls", &self.tls)
            .field("user", &self.user)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("from", &self.from)
            .finish()
    }
}

/// Validated server configuration.
#[derive(Clone)]
pub struct Config {
    /// `CANDELA_BIND`, default `0.0.0.0:8080`.
    pub bind: SocketAddr,
    /// `CANDELA_PUBLIC_URL`: base for links in emails (no trailing slash).
    pub public_url: Url,
    /// `DATABASE_URL`.
    pub database_url: String,
    /// `CANDELA_JWT_SECRET`: HMAC key for access tokens.
    pub jwt_secret: Vec<u8>,
    /// `CANDELA_SECRET_KEY`: 32-byte key for encrypting provider credentials.
    pub secret_key: [u8; 32],
    /// `CANDELA_REGISTRATION`, default `open`.
    pub registration: RegistrationMode,
    /// `CANDELA_TRUST_PROXY`: take the client IP from `X-Forwarded-For` (rate limiting).
    pub trust_proxy: bool,
    /// SMTP settings, `None` when `SMTP_HOST` is unset.
    pub smtp: Option<SmtpConfig>,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("bind", &self.bind)
            .field("public_url", &self.public_url.as_str())
            .field("database_url", &"<redacted>")
            .field("jwt_secret", &"<redacted>")
            .field("secret_key", &"<redacted>")
            .field("registration", &self.registration)
            .field("trust_proxy", &self.trust_proxy)
            .field("smtp", &self.smtp)
            .finish()
    }
}

/// One or more invalid or missing variables.
#[derive(Debug, thiserror::Error)]
#[error("invalid configuration:\n  - {}", .0.join("\n  - "))]
pub struct ConfigError(pub Vec<String>);

impl Config {
    /// Reads the configuration from the process environment.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    /// Reads the configuration through `lookup`; empty values count as unset.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let get = |key: &str| lookup(key).filter(|v| !v.trim().is_empty());
        let mut errors = Vec::new();

        let bind = parse_or(
            &get,
            "CANDELA_BIND",
            "0.0.0.0:8080".parse().ok(),
            &mut errors,
        );
        let registration = parse_or(
            &get,
            "CANDELA_REGISTRATION",
            Some(RegistrationMode::Open),
            &mut errors,
        );
        let trust_proxy = parse_bool(&get, "CANDELA_TRUST_PROXY", &mut errors);

        let public_url = match get("CANDELA_PUBLIC_URL") {
            None => {
                errors.push(
                    "CANDELA_PUBLIC_URL is required (e.g. https://candela.example.com)".into(),
                );
                None
            }
            Some(raw) => match Url::parse(raw.trim()) {
                Ok(url) if matches!(url.scheme(), "http" | "https") && url.host().is_some() => {
                    Some(url)
                }
                Ok(_) => {
                    errors.push("CANDELA_PUBLIC_URL must be an http(s) URL with a host".into());
                    None
                }
                Err(err) => {
                    errors.push(format!("CANDELA_PUBLIC_URL is not a valid URL: {err}"));
                    None
                }
            },
        };

        let database_url = get("DATABASE_URL");
        if database_url.is_none() {
            errors.push("DATABASE_URL is required (postgres://user:password@host/db)".into());
        }

        let jwt_secret = match get("CANDELA_JWT_SECRET") {
            None => {
                errors.push("CANDELA_JWT_SECRET is required (openssl rand -base64 48)".into());
                None
            }
            Some(s) if s.len() < MIN_JWT_SECRET_LEN => {
                errors.push(format!(
                    "CANDELA_JWT_SECRET must be at least {MIN_JWT_SECRET_LEN} characters"
                ));
                None
            }
            Some(s) => Some(s.into_bytes()),
        };

        let secret_key = match get("CANDELA_SECRET_KEY") {
            None => {
                errors.push(
                    "CANDELA_SECRET_KEY is required (openssl rand -base64 32); it encrypts users' provider keys"
                        .into(),
                );
                None
            }
            Some(raw) => match B64
                .decode(raw.trim())
                .ok()
                .and_then(|b| <[u8; 32]>::try_from(b).ok())
            {
                Some(key) => Some(key),
                None => {
                    errors.push(
                        "CANDELA_SECRET_KEY must be 32 bytes encoded as base64 (openssl rand -base64 32)"
                            .into(),
                    );
                    None
                }
            },
        };

        let smtp = get("SMTP_HOST").and_then(|host| {
            let tls = parse_or(&get, "SMTP_TLS", Some(SmtpTls::StartTls), &mut errors)?;
            let default_port = if tls == SmtpTls::Tls { 465 } else { 587 };
            let port = parse_or(&get, "SMTP_PORT", Some(default_port), &mut errors)?;
            let user = get("SMTP_USER");
            let password = get("SMTP_PASSWORD");
            if user.is_some() != password.is_some() {
                errors.push("SMTP_USER and SMTP_PASSWORD must be set together".into());
            }
            let from = match get("SMTP_FROM") {
                Some(from) if from.parse::<lettre::message::Mailbox>().is_ok() => from,
                Some(_) => {
                    errors.push(
                        "SMTP_FROM must be a mailbox like `Candela <candela@example.com>`".into(),
                    );
                    return None;
                }
                None => {
                    errors.push("SMTP_FROM is required when SMTP_HOST is set".into());
                    return None;
                }
            };
            Some(SmtpConfig {
                host,
                port,
                tls,
                user,
                password,
                from,
            })
        });

        match (
            bind,
            registration,
            trust_proxy,
            public_url,
            database_url,
            jwt_secret,
            secret_key,
        ) {
            (
                Some(bind),
                Some(registration),
                Some(trust_proxy),
                Some(public_url),
                Some(database_url),
                Some(jwt_secret),
                Some(secret_key),
            ) if errors.is_empty() => Ok(Self {
                bind,
                public_url,
                database_url,
                jwt_secret,
                secret_key,
                registration,
                trust_proxy,
                smtp,
            }),
            _ => Err(ConfigError(errors)),
        }
    }

    /// Absolute URL of a web-app route, e.g. `link("/reset-password")`.
    pub fn link(&self, path: &str) -> String {
        format!("{}{path}", self.public_url.as_str().trim_end_matches('/'))
    }
}

fn parse_or<T: FromStr>(
    get: &impl Fn(&str) -> Option<String>,
    key: &str,
    default: Option<T>,
    errors: &mut Vec<String>,
) -> Option<T>
where
    T::Err: fmt::Display,
{
    match get(key) {
        None => default,
        Some(raw) => match raw.trim().parse() {
            Ok(v) => Some(v),
            Err(err) => {
                errors.push(format!("{key}: {err}"));
                None
            }
        },
    }
}

fn parse_bool(
    get: &impl Fn(&str) -> Option<String>,
    key: &str,
    errors: &mut Vec<String>,
) -> Option<bool> {
    match get(key).map(|v| v.trim().to_ascii_lowercase()) {
        None => Some(false),
        Some(v) if matches!(v.as_str(), "1" | "true" | "yes" | "on") => Some(true),
        Some(v) if matches!(v.as_str(), "0" | "false" | "no" | "off") => Some(false),
        Some(v) => {
            errors.push(format!("{key}: expected true or false, got `{v}`"));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn load(vars: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let map: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        Config::from_lookup(|k| map.get(k).cloned())
    }

    const MINIMAL: &[(&str, &str)] = &[
        ("CANDELA_PUBLIC_URL", "https://candela.example.com/"),
        ("DATABASE_URL", "postgres://candela@localhost/candela"),
        ("CANDELA_JWT_SECRET", "0123456789abcdef0123456789abcdef"),
        (
            "CANDELA_SECRET_KEY",
            "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=",
        ),
    ];

    #[test]
    fn minimal_config_uses_defaults() {
        let cfg = load(MINIMAL).unwrap();
        assert_eq!(cfg.bind, "0.0.0.0:8080".parse().unwrap());
        assert_eq!(cfg.registration, RegistrationMode::Open);
        assert!(!cfg.trust_proxy);
        assert!(cfg.smtp.is_none());
        assert_eq!(cfg.secret_key[31], 31);
        assert_eq!(
            cfg.link("/verify-email"),
            "https://candela.example.com/verify-email"
        );
    }

    #[test]
    fn reports_every_missing_variable() {
        let err = load(&[]).unwrap_err();
        assert_eq!(err.0.len(), 4, "{err}");
        let msg = err.to_string();
        assert!(msg.contains("CANDELA_SECRET_KEY"));
        assert!(msg.contains("CANDELA_PUBLIC_URL"));
        assert!(msg.contains("DATABASE_URL"));
        assert!(msg.contains("CANDELA_JWT_SECRET"));
    }

    #[test]
    fn rejects_bad_values() {
        let mut vars = MINIMAL.to_vec();
        vars.extend([
            ("CANDELA_REGISTRATION", "invite"),
            ("CANDELA_JWT_SECRET", "short"),
            ("CANDELA_SECRET_KEY", "bm90LTMyLWJ5dGVz"),
            ("CANDELA_TRUST_PROXY", "maybe"),
            ("CANDELA_BIND", "nope"),
        ]);
        let err = load(&vars).unwrap_err();
        assert_eq!(err.0.len(), 5, "{err}");
    }

    #[test]
    fn smtp_requires_from_and_paired_credentials() {
        let mut vars = MINIMAL.to_vec();
        vars.extend([("SMTP_HOST", "smtp.example.com"), ("SMTP_USER", "me")]);
        let err = load(&vars).unwrap_err();
        assert_eq!(err.0.len(), 2, "{err}");

        let mut vars = MINIMAL.to_vec();
        vars.extend([
            ("SMTP_HOST", "smtp.example.com"),
            ("SMTP_TLS", "tls"),
            ("SMTP_FROM", "Candela <candela@example.com>"),
        ]);
        let smtp = load(&vars).unwrap().smtp.unwrap();
        assert_eq!(smtp.port, 465);
        assert_eq!(smtp.tls, SmtpTls::Tls);
    }

    #[test]
    fn debug_output_redacts_secrets() {
        let mut vars = MINIMAL.to_vec();
        vars.extend([
            ("SMTP_HOST", "smtp.example.com"),
            ("SMTP_USER", "me"),
            ("SMTP_PASSWORD", "hunter2-smtp"),
            ("SMTP_FROM", "candela@example.com"),
        ]);
        let dbg = format!("{:?}", load(&vars).unwrap());
        assert!(!dbg.contains("hunter2-smtp"));
        assert!(!dbg.contains("0123456789abcdef"));
        assert!(!dbg.contains("postgres://"));
    }
}
