//! Environment-based configuration, validated once at startup.
//!
//! Every variable is documented in `deploy/.env.example` and `docs/self-hosting.md`.
//! [`Config::from_lookup`] collects *all* problems before failing, so an operator
//! fixes a broken `.env` in one go instead of one restart per mistake.

use std::{fmt, net::SocketAddr, path::PathBuf, str::FromStr};

use base64::{Engine, engine::general_purpose::STANDARD as B64};
use url::Url;

/// Minimum length of `CANDELA_JWT_SECRET` in bytes (HS256 wants at least 256 bits).
pub const MIN_JWT_SECRET_LEN: usize = 32;

/// Default `CANDELA_DATA_DIR`.
pub const DEFAULT_DATA_DIR: &str = "./data";
/// Default `CANDELA_ATTACHMENT_MAX_SIZE`: 10 MiB.
pub const DEFAULT_ATTACHMENT_MAX_BYTES: u64 = 10 * 1024 * 1024;
/// Default `CANDELA_ATTACHMENT_QUOTA`: 1 GiB per user.
pub const DEFAULT_ATTACHMENT_QUOTA_BYTES: u64 = 1024 * 1024 * 1024;
/// Default `CANDELA_LOGO_CACHE_SIZE`: 50 MiB.
pub const DEFAULT_LOGO_CACHE_BYTES: u64 = 50 * 1024 * 1024;
/// Default `CANDELA_NATIVE_REDIRECT_URIS`: the native apps' callback.
pub const DEFAULT_NATIVE_REDIRECT_URI: &str = "candela://auth";

/// A byte count from the environment: plain bytes (`10485760`) or a number with a
/// unit, binary (`KiB`, `MiB`, `GiB`) or decimal (`KB`, `MB`, `GB`), case-insensitive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteSize(pub u64);

impl FromStr for ByteSize {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        let split = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        let (digits, unit) = s.split_at(split);
        let bad = || format!("expected a size like `10MiB` or `1048576`, got `{s}`");
        let n: u64 = digits.parse().map_err(|_| bad())?;
        let factor: u64 = match unit.trim().to_ascii_lowercase().as_str() {
            "" | "b" => 1,
            "kb" => 1_000,
            "mb" => 1_000_000,
            "gb" => 1_000_000_000,
            "kib" => 1 << 10,
            "mib" => 1 << 20,
            "gib" => 1 << 30,
            _ => return Err(bad()),
        };
        match n.checked_mul(factor) {
            Some(0) => Err("must be greater than zero".into()),
            Some(v) => Ok(Self(v)),
            None => Err(bad()),
        }
    }
}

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

/// The ntfy server notifications are published to. Absent when `CANDELA_NTFY_URL` is unset.
#[derive(Clone)]
pub struct NtfyConfig {
    /// `CANDELA_NTFY_URL`: where the server publishes (may be an internal address).
    pub url: Url,
    /// `CANDELA_NTFY_PUBLIC_URL`: the address users subscribe to in the ntfy app;
    /// defaults to `url`.
    pub public_url: Url,
    /// `CANDELA_NTFY_TOKEN`: access token sent as `Authorization: Bearer`.
    pub token: Option<String>,
}

impl fmt::Debug for NtfyConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NtfyConfig")
            .field("url", &self.url.as_str())
            .field("public_url", &self.public_url.as_str())
            .field("token", &self.token.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

/// Push notification settings.
#[derive(Clone)]
pub struct PushConfig {
    /// ntfy, `None` when `CANDELA_NTFY_URL` is unset.
    pub ntfy: Option<NtfyConfig>,
    /// `CANDELA_VAPID_PRIVATE_KEY`: the raw 32-byte P-256 key. `None`: the server
    /// generates a key pair once and stores it encrypted in the database.
    pub vapid_private_key: Option<[u8; 32]>,
    /// `CANDELA_VAPID_SUBJECT`: contact sent to push services (`mailto:` or
    /// `https:`), default `CANDELA_PUBLIC_URL`.
    pub vapid_subject: String,
    /// `CANDELA_PUSH_ALLOW_PRIVATE_ENDPOINTS`: accept Web Push / UnifiedPush
    /// endpoints on private, loopback or link-local addresses and plain `http`.
    pub allow_private_endpoints: bool,
}

impl fmt::Debug for PushConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PushConfig")
            .field("ntfy", &self.ntfy)
            .field(
                "vapid_private_key",
                &self.vapid_private_key.map(|_| "<redacted>"),
            )
            .field("vapid_subject", &self.vapid_subject)
            .field("allow_private_endpoints", &self.allow_private_endpoints)
            .finish()
    }
}

/// The WebAuthn relying party passkeys are bound to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebauthnConfig {
    /// `CANDELA_WEBAUTHN_RP_ID`, default: the host of `CANDELA_PUBLIC_URL`.
    pub rp_id: String,
    /// `CANDELA_WEBAUTHN_ORIGINS` (comma-separated), default: the origin of
    /// `CANDELA_PUBLIC_URL`. Every origin's host is `rp_id` or a subdomain of it.
    pub origins: Vec<Url>,
}

/// Validated server configuration.
#[derive(Clone)]
pub struct Config {
    /// `CANDELA_BIND`, default `0.0.0.0:8080`.
    pub bind: SocketAddr,
    /// `CANDELA_PUBLIC_URL`: the address clients reach this server at.
    pub public_url: Url,
    /// `CANDELA_WEB_URL`, default `CANDELA_PUBLIC_URL`: base URL of the web app,
    /// used for every link the server generates (see [`Config::link`]).
    pub web_url: Url,
    /// `CANDELA_CORS_ORIGINS` (comma-separated), default none: other origins
    /// whose web pages may call the API and open the WebSocket. Serialized
    /// origins (`https://example.com`, no path).
    pub cors_origins: Vec<String>,
    /// `CANDELA_WEBAUTHN_RP_ID` + `CANDELA_WEBAUTHN_ORIGINS`. `None` when both
    /// are unset and the host of `CANDELA_PUBLIC_URL` cannot be an RP ID (an
    /// IP address): passkeys are then disabled.
    pub webauthn: Option<WebauthnConfig>,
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
    /// `CANDELA_DATA_DIR`, default `./data`: journal attachments live in `attachments/` below it.
    pub data_dir: PathBuf,
    /// `CANDELA_WEB_DIR`, default none: a web app build (`apps/web/dist`) to
    /// serve at `/` on this origin (see [`crate::web`]). The Docker image sets it.
    pub web_dir: Option<PathBuf>,
    /// `CANDELA_ATTACHMENT_MAX_SIZE`: largest journal attachment, default 10 MiB.
    pub attachment_max_bytes: u64,
    /// `CANDELA_ATTACHMENT_QUOTA`: journal attachment bytes per user, default 1 GiB.
    pub attachment_quota_bytes: u64,
    /// ntfy, Web Push and UnifiedPush.
    pub push: PushConfig,
    /// `CANDELA_NATIVE_REDIRECT_URIS` (comma-separated), default `candela://auth`:
    /// where the native sign-in page may send its one-time code. Compared as
    /// exact strings.
    pub native_redirect_uris: Vec<String>,
    /// Databento history (`CANDELA_DATABENTO_*`); `None` without an API key.
    pub databento: Option<DatabentoSettings>,
    /// Coin and company logos; `None` with `CANDELA_LOGOS=false`.
    pub logos: Option<LogoSettings>,
    /// Sources of the event calendar.
    pub calendar: CalendarSettings,
    /// `CANDELA_ADMINS` (comma-separated usernames, compared case-insensitively),
    /// default none: accounts that may read server-wide data such as the
    /// Databento spend. Stored lower-cased.
    pub admins: Vec<String>,
    /// `CANDELA_COMMIT`: the git commit this server was built from, reported by
    /// `/healthz`. The Docker image sets it; `None` when unset or not a hash.
    pub commit: Option<String>,
}

/// Databento, the server-wide paid history source.
#[derive(Clone)]
pub struct DatabentoSettings {
    /// `CANDELA_DATABENTO_API_KEY`. Never logged.
    pub api_key: String,
    /// `CANDELA_DATABENTO_MONTHLY_BUDGET_USD` (default 10), in micro-dollars.
    pub monthly_budget_micros: i64,
    /// `CANDELA_DATABENTO_EQUITY_DATASET`, default `EQUS.MINI`.
    pub equity_dataset: String,
    /// `CANDELA_DATABENTO_URL`, default `https://hist.databento.com`.
    pub url: Url,
}

impl fmt::Debug for DatabentoSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DatabentoSettings")
            .field("api_key", &"<redacted>")
            .field("monthly_budget_micros", &self.monthly_budget_micros)
            .field("equity_dataset", &self.equity_dataset)
            .field("url", &self.url.as_str())
            .finish()
    }
}

/// Sources of the event calendar (see [`crate::calendar`]). Their addresses are
/// fixed: no variable or request changes them, only tests do.
#[derive(Debug, Clone)]
pub struct CalendarSettings {
    /// `CANDELA_CALENDAR_SOURCES`: fetch the public calendars.
    pub public_sources: bool,
    pub fed_url: Url,
    pub bea_url: Url,
    pub eurostat_url: Url,
    /// Finnhub's API, ending in `/`. Used only with users' own keys.
    pub finnhub_url: Url,
}

impl CalendarSettings {
    pub fn new(public_sources: bool) -> Result<Self, url::ParseError> {
        Ok(Self {
            public_sources,
            fed_url: Url::parse("https://www.federalreserve.gov/json/calendar.json")?,
            bea_url: Url::parse("https://apps.bea.gov/API/signup/release_dates.json")?,
            eurostat_url: Url::parse(
                "https://ec.europa.eu/eurostat/o/calendars/eventsIcal?theme=0&category=0",
            )?,
            finnhub_url: Url::parse("https://finnhub.io/api/v1/")?,
        })
    }
}

/// Coin and company logos (see [`crate::logos`]). The services' addresses are
/// fixed: no variable or request changes them, only tests do.
#[derive(Clone)]
pub struct LogoSettings {
    /// `CANDELA_LOGO_CACHE_SIZE`: bytes kept in `logos/` below the data directory.
    pub cache_bytes: u64,
    /// `CANDELA_LOGO_DEV_SECRET_KEY`: company logos need it. Never logged.
    pub logo_dev_secret_key: Option<String>,
    /// `CANDELA_ELBSTREAM_LOGOS`: browsers may load logos the server does not
    /// have straight from Elbstream.
    pub elbstream: bool,
    /// web3icons' files at a pinned version, on jsDelivr.
    pub web3icons_url: Url,
    /// logo.dev's API.
    pub logo_dev_url: Url,
    /// The only origin logo.dev's download addresses may point at.
    pub logo_dev_images_url: Url,
}

impl fmt::Debug for LogoSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LogoSettings")
            .field("cache_bytes", &self.cache_bytes)
            .field("elbstream", &self.elbstream)
            .field(
                "logo_dev_secret_key",
                &self.logo_dev_secret_key.as_ref().map(|_| "<redacted>"),
            )
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("bind", &self.bind)
            .field("public_url", &self.public_url.as_str())
            .field("web_url", &self.web_url.as_str())
            .field("cors_origins", &self.cors_origins)
            .field("webauthn", &self.webauthn)
            .field("database_url", &"<redacted>")
            .field("jwt_secret", &"<redacted>")
            .field("secret_key", &"<redacted>")
            .field("registration", &self.registration)
            .field("trust_proxy", &self.trust_proxy)
            .field("smtp", &self.smtp)
            .field("data_dir", &self.data_dir)
            .field("web_dir", &self.web_dir)
            .field("attachment_max_bytes", &self.attachment_max_bytes)
            .field("attachment_quota_bytes", &self.attachment_quota_bytes)
            .field("push", &self.push)
            .field("native_redirect_uris", &self.native_redirect_uris)
            .field("databento", &self.databento)
            .field("logos", &self.logos)
            .field("calendar", &self.calendar)
            .field("admins", &self.admins)
            .field("commit", &self.commit)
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
        let data_dir = PathBuf::from(
            get("CANDELA_DATA_DIR")
                .map(|d| d.trim().to_owned())
                .unwrap_or_else(|| DEFAULT_DATA_DIR.into()),
        );
        let web_dir = get("CANDELA_WEB_DIR").map(|d| PathBuf::from(d.trim()));
        let attachment_max = parse_or(
            &get,
            "CANDELA_ATTACHMENT_MAX_SIZE",
            Some(ByteSize(DEFAULT_ATTACHMENT_MAX_BYTES)),
            &mut errors,
        );
        let attachment_quota = parse_or(
            &get,
            "CANDELA_ATTACHMENT_QUOTA",
            Some(ByteSize(DEFAULT_ATTACHMENT_QUOTA_BYTES)),
            &mut errors,
        );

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

        let cors_origins = parse_origin_list(&get, "CANDELA_CORS_ORIGINS", &mut errors);
        let web_url = parse_web_url(&get, public_url.as_ref(), &cors_origins, &mut errors);
        let webauthn = parse_webauthn(&get, public_url.as_ref(), &mut errors);
        let native_redirect_uris = parse_redirect_uris(&get, &mut errors);
        let allow_private_endpoints =
            parse_bool(&get, "CANDELA_PUSH_ALLOW_PRIVATE_ENDPOINTS", &mut errors);
        let ntfy = parse_ntfy(&get, &mut errors);
        let databento = parse_databento(&get, &mut errors);
        let logos = parse_logos(&get, &mut errors);
        let calendar = parse_calendar(&get, &mut errors);
        let admins: Vec<String> = get("CANDELA_ADMINS")
            .map(|raw| {
                raw.split(',')
                    .map(|u| u.trim().to_lowercase())
                    .filter(|u| !u.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let commit = get("CANDELA_COMMIT").and_then(|raw| parse_commit(&raw));
        let vapid_private_key = parse_vapid(&get, &mut errors);
        let vapid_subject = match get("CANDELA_VAPID_SUBJECT").map(|s| s.trim().to_owned()) {
            None => public_url
                .as_ref()
                .map(|u| u.as_str().trim_end_matches('/').to_owned()),
            Some(s)
                if (s.starts_with("mailto:") && s.len() > 7)
                    || Url::parse(&s).is_ok_and(|u| u.scheme() == "https") =>
            {
                Some(s)
            }
            Some(_) => {
                errors.push(
                    "CANDELA_VAPID_SUBJECT must be a `mailto:` address or an `https:` URL".into(),
                );
                None
            }
        };

        match (
            bind,
            registration,
            trust_proxy,
            public_url,
            database_url,
            jwt_secret,
            secret_key,
            attachment_max,
            attachment_quota,
            allow_private_endpoints,
            vapid_subject,
            web_url,
            calendar,
        ) {
            (
                Some(bind),
                Some(registration),
                Some(trust_proxy),
                Some(public_url),
                Some(database_url),
                Some(jwt_secret),
                Some(secret_key),
                Some(ByteSize(attachment_max_bytes)),
                Some(ByteSize(attachment_quota_bytes)),
                Some(allow_private_endpoints),
                Some(vapid_subject),
                Some(web_url),
                Some(calendar),
            ) if errors.is_empty() => Ok(Self {
                bind,
                public_url,
                web_url,
                cors_origins: cors_origins
                    .iter()
                    .map(url::Origin::ascii_serialization)
                    .collect(),
                webauthn,
                database_url,
                jwt_secret,
                secret_key,
                registration,
                trust_proxy,
                smtp,
                data_dir,
                web_dir,
                attachment_max_bytes,
                attachment_quota_bytes,
                push: PushConfig {
                    ntfy,
                    vapid_private_key,
                    vapid_subject,
                    allow_private_endpoints,
                },
                native_redirect_uris,
                databento,
                logos,
                calendar,
                admins,
                commit,
            }),
            _ => Err(ConfigError(errors)),
        }
    }

    /// Absolute URL of a web-app route, e.g. `link("/reset-password")`, below
    /// `CANDELA_WEB_URL`. Every link the server hands out (emails, push
    /// notifications, alerts) is built here or with [`web_link`].
    pub fn link(&self, path: &str) -> String {
        web_link(&self.web_url, path)
    }

    /// Whether the native apps' passkey page (`/api/v1/auth/native/passkey`,
    /// served on `CANDELA_PUBLIC_URL`) can run a ceremony: its origin must be
    /// one of `CANDELA_WEBAUTHN_ORIGINS` (startup validation already put every
    /// listed origin on the RP ID). False with passkeys disabled.
    pub fn native_passkey_page_works(&self) -> bool {
        self.webauthn.as_ref().is_some_and(|rp| {
            rp.origins
                .iter()
                .any(|o| o.origin() == self.public_url.origin())
        })
    }

    /// Whether a browser page on `origin` (an `Origin` header value) may use
    /// the API: the origin of `CANDELA_PUBLIC_URL` or one of
    /// `CANDELA_CORS_ORIGINS`. Opaque origins (`null`) never match.
    pub fn is_allowed_origin(&self, origin: &str) -> bool {
        let Ok(url) = Url::parse(origin.trim()) else {
            return false;
        };
        let origin = url.origin();
        if !origin.is_tuple() {
            return false;
        }
        origin == self.public_url.origin()
            || self
                .cors_origins
                .iter()
                .any(|o| *o == origin.ascii_serialization())
    }
}

/// `path` (a web-app route such as `/verify-email#token=…` or `/?symbol=…`)
/// appended to the web app's base URL. Unlike [`Url::join`], an absolute path
/// stays below the base, so a web app served from a subpath
/// (`https://user.github.io/candela/`) keeps its prefix.
pub fn web_link(base: &Url, path: &str) -> String {
    let base = base.as_str().trim_end_matches('/');
    if path.starts_with('/') {
        format!("{base}{path}")
    } else {
        format!("{base}/{path}")
    }
}

/// An origin from the environment: `scheme://host[:port]`, http(s), nothing else.
fn parse_origin(raw: &str) -> Result<url::Origin, String> {
    let url = Url::parse(raw).map_err(|err| format!("`{raw}` is not a valid URL: {err}"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host().is_none() {
        return Err(format!("`{raw}` must be an http(s) origin with a host"));
    }
    if url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(format!(
            "`{raw}` must be an origin like `https://example.com`, without a path"
        ));
    }
    Ok(url.origin())
}

/// A comma-separated list of origins; unset = empty. `*` is refused: only
/// exact origins are allowed.
fn parse_origin_list(
    get: &impl Fn(&str) -> Option<String>,
    key: &str,
    errors: &mut Vec<String>,
) -> Vec<url::Origin> {
    let Some(raw) = get(key) else {
        return Vec::new();
    };
    let mut origins = Vec::new();
    for item in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if item == "*" {
            errors.push(format!("{key}: `*` is not allowed; list exact origins"));
            continue;
        }
        match parse_origin(item) {
            Ok(o) if !origins.contains(&o) => origins.push(o),
            Ok(_) => {}
            Err(err) => errors.push(format!("{key}: {err}")),
        }
    }
    origins
}

/// `CANDELA_WEB_URL`, default `CANDELA_PUBLIC_URL`. The web app's origin must
/// be allowed to call the API: the public URL's origin or a CORS origin.
fn parse_web_url(
    get: &impl Fn(&str) -> Option<String>,
    public_url: Option<&Url>,
    cors_origins: &[url::Origin],
    errors: &mut Vec<String>,
) -> Option<Url> {
    const KEY: &str = "CANDELA_WEB_URL";
    let Some(raw) = get(KEY) else {
        return public_url.cloned();
    };
    let url = match parse_http_url(&raw) {
        Ok(url) if url.query().is_none() && url.fragment().is_none() => url,
        Ok(_) => {
            errors.push(format!("{KEY} must not have a query or fragment"));
            return None;
        }
        Err(err) => {
            errors.push(format!("{KEY} {err}"));
            return None;
        }
    };
    let origin = url.origin();
    if let Some(public_url) = public_url
        && origin != public_url.origin()
        && !cors_origins.contains(&origin)
    {
        errors.push(format!(
            "{KEY}: add `{}` to CANDELA_CORS_ORIGINS, or the web app cannot call this server",
            origin.ascii_serialization()
        ));
        return None;
    }
    Some(url)
}

/// `CANDELA_WEBAUTHN_RP_ID` and `CANDELA_WEBAUTHN_ORIGINS`, defaulting to the
/// host and origin of `CANDELA_PUBLIC_URL`. Every origin must be on the RP ID
/// or a subdomain of it, as WebAuthn requires. Whether the RP ID is a public
/// suffix (`github.io`) is not checked: browsers refuse such RP IDs.
fn parse_webauthn(
    get: &impl Fn(&str) -> Option<String>,
    public_url: Option<&Url>,
    errors: &mut Vec<String>,
) -> Option<WebauthnConfig> {
    const RP_KEY: &str = "CANDELA_WEBAUTHN_RP_ID";
    const ORIGINS_KEY: &str = "CANDELA_WEBAUTHN_ORIGINS";
    let explicit_rp = get(RP_KEY).map(|s| s.trim().to_ascii_lowercase());
    let explicit_origins = get(ORIGINS_KEY).is_some();
    let before = errors.len();
    let origins = parse_origin_list(get, ORIGINS_KEY, errors);

    let rp_id = match explicit_rp {
        Some(rp) => match Url::parse(&format!("https://{rp}/")) {
            Ok(u) if u.domain() == Some(rp.as_str()) && u.port().is_none() => rp,
            _ => {
                errors.push(format!(
                    "{RP_KEY} must be a domain name like `candela.example.com` (no scheme, port, path or IP address), got `{rp}`"
                ));
                return None;
            }
        },
        // Neither set: today's behaviour. An IP address cannot be an RP ID,
        // so passkeys are disabled (`relying_party` logs why).
        None if !explicit_origins => {
            let url = public_url?;
            let rp_id = url.domain()?.to_owned();
            let origin = Url::parse(&url.origin().ascii_serialization()).ok()?;
            return Some(WebauthnConfig {
                rp_id,
                origins: vec![origin],
            });
        }
        None => match public_url?.domain() {
            Some(domain) => domain.to_owned(),
            None => {
                errors.push(format!(
                    "{ORIGINS_KEY} needs {RP_KEY}: the host of CANDELA_PUBLIC_URL is not a domain name"
                ));
                return None;
            }
        },
    };
    if errors.len() > before {
        return None;
    }
    let origins = match (explicit_origins, origins.is_empty()) {
        (true, true) => {
            errors.push(format!("{ORIGINS_KEY} must list at least one origin"));
            return None;
        }
        (true, false) => origins,
        (false, _) => vec![public_url?.origin()],
    };

    let mut urls = Vec::with_capacity(origins.len());
    for origin in origins {
        let serialized = origin.ascii_serialization();
        let on_rp = match &origin {
            url::Origin::Tuple(_, url::Host::Domain(host), _) => {
                *host == rp_id || host.ends_with(&format!(".{rp_id}"))
            }
            _ => false,
        };
        if !on_rp {
            let hint = if explicit_origins {
                ""
            } else {
                " (it defaults to the origin of CANDELA_PUBLIC_URL; set it to the web app's origin)"
            };
            errors.push(format!(
                "{ORIGINS_KEY}: `{serialized}` is not on {RP_KEY} `{rp_id}` or a subdomain of it{hint}"
            ));
            continue;
        }
        match Url::parse(&serialized) {
            Ok(u) => urls.push(u),
            Err(err) => errors.push(format!("{ORIGINS_KEY}: `{serialized}`: {err}")),
        }
    }
    (errors.len() == before).then_some(WebauthnConfig {
        rp_id,
        origins: urls,
    })
}

fn parse_http_url(raw: &str) -> Result<Url, String> {
    match Url::parse(raw.trim()) {
        Ok(url) if matches!(url.scheme(), "http" | "https") && url.host().is_some() => Ok(url),
        Ok(_) => Err("must be an http(s) URL with a host".into()),
        Err(err) => Err(format!("is not a valid URL: {err}")),
    }
}

/// Default `CANDELA_DATABENTO_MONTHLY_BUDGET_USD`.
pub const DEFAULT_DATABENTO_BUDGET_USD: f64 = 10.0;
/// Largest accepted monthly budget (a typo guard).
const MAX_DATABENTO_BUDGET_USD: f64 = 100_000.0;

fn parse_databento(
    get: &impl Fn(&str) -> Option<String>,
    errors: &mut Vec<String>,
) -> Option<DatabentoSettings> {
    let api_key = get("CANDELA_DATABENTO_API_KEY")?.trim().to_owned();
    let budget = match get("CANDELA_DATABENTO_MONTHLY_BUDGET_USD") {
        None => DEFAULT_DATABENTO_BUDGET_USD,
        Some(raw) => match raw.trim().parse::<f64>() {
            Ok(v) if v.is_finite() && (0.0..=MAX_DATABENTO_BUDGET_USD).contains(&v) => v,
            _ => {
                errors.push(format!(
                    "CANDELA_DATABENTO_MONTHLY_BUDGET_USD must be a number of US dollars between 0 and {MAX_DATABENTO_BUDGET_USD}"
                ));
                return None;
            }
        },
    };
    let equity_dataset = get("CANDELA_DATABENTO_EQUITY_DATASET")
        .map(|d| d.trim().to_ascii_uppercase())
        .unwrap_or_else(|| candela_market::databento::DEFAULT_EQUITY_DATASET.to_owned());
    let valid_dataset = equity_dataset.split_once('.').is_some_and(|(a, b)| {
        !a.is_empty()
            && !b.is_empty()
            && equity_dataset
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'.')
    });
    if !valid_dataset {
        errors.push("CANDELA_DATABENTO_EQUITY_DATASET must be a dataset id like EQUS.MINI".into());
        return None;
    }
    if api_key.len() < 8 || api_key.chars().any(char::is_whitespace) {
        errors.push("CANDELA_DATABENTO_API_KEY does not look like a Databento key (db-…)".into());
        return None;
    }
    let url = match get("CANDELA_DATABENTO_URL") {
        None => Url::parse("https://hist.databento.com").ok()?,
        Some(raw) => parse_http_url(&raw)
            .map_err(|e| errors.push(format!("CANDELA_DATABENTO_URL {e}")))
            .ok()?,
    };
    Some(DatabentoSettings {
        api_key,
        // Exact: at most 1e11 micro-dollars.
        monthly_budget_micros: (budget * 1e6).round() as i64,
        equity_dataset,
        url,
    })
}

/// The icon files of web3icons' npm package, a fixed version, on jsDelivr. Not
/// the GitHub repository: it is over jsDelivr's size limit, which then answers
/// 403 for some files.
const WEB3ICONS_URL: &str = "https://cdn.jsdelivr.net/npm/@web3icons/core@4.0.62/dist/svgs/";

fn parse_logos(
    get: &impl Fn(&str) -> Option<String>,
    errors: &mut Vec<String>,
) -> Option<LogoSettings> {
    const SWITCH: &str = "CANDELA_LOGOS";
    const KEY: &str = "CANDELA_LOGO_DEV_SECRET_KEY";
    const ELBSTREAM: &str = "CANDELA_ELBSTREAM_LOGOS";
    // On unless switched off.
    if get(SWITCH).is_some() && !parse_bool(get, SWITCH, errors)? {
        return None;
    }
    let elbstream = get(ELBSTREAM).is_none() || parse_bool(get, ELBSTREAM, errors)?;
    let ByteSize(cache_bytes) = parse_or(
        get,
        "CANDELA_LOGO_CACHE_SIZE",
        Some(ByteSize(DEFAULT_LOGO_CACHE_BYTES)),
        errors,
    )?;
    let logo_dev_secret_key = get(KEY).map(|k| k.trim().to_owned());
    if let Some(key) = &logo_dev_secret_key {
        if key.starts_with("pk_") {
            errors.push(format!(
                "{KEY} is a publishable key (pk_…); use the secret key (sk_…) from the logo.dev dashboard"
            ));
            return None;
        }
        if key.len() < 8 || !key.bytes().all(|b| b.is_ascii_graphic()) {
            errors.push(format!("{KEY} does not look like a logo.dev key (sk_…)"));
            return None;
        }
    }
    Some(LogoSettings {
        cache_bytes,
        logo_dev_secret_key,
        elbstream,
        web3icons_url: Url::parse(WEB3ICONS_URL).ok()?,
        logo_dev_url: Url::parse("https://api.logo.dev").ok()?,
        logo_dev_images_url: Url::parse("https://img.logo.dev").ok()?,
    })
}

fn parse_calendar(
    get: &impl Fn(&str) -> Option<String>,
    errors: &mut Vec<String>,
) -> Option<CalendarSettings> {
    const SWITCH: &str = "CANDELA_CALENDAR_SOURCES";
    // On unless switched off.
    let public_sources = get(SWITCH).is_none() || parse_bool(get, SWITCH, errors)?;
    CalendarSettings::new(public_sources).ok()
}

fn parse_ntfy(
    get: &impl Fn(&str) -> Option<String>,
    errors: &mut Vec<String>,
) -> Option<NtfyConfig> {
    let public = get("CANDELA_NTFY_PUBLIC_URL");
    let token = get("CANDELA_NTFY_TOKEN").map(|t| t.trim().to_owned());
    let Some(raw) = get("CANDELA_NTFY_URL") else {
        if public.is_some() || token.is_some() {
            errors.push(
                "CANDELA_NTFY_PUBLIC_URL and CANDELA_NTFY_TOKEN need CANDELA_NTFY_URL".into(),
            );
        }
        return None;
    };
    let url = parse_http_url(&raw)
        .map_err(|e| errors.push(format!("CANDELA_NTFY_URL {e}")))
        .ok()?;
    let public_url = match public {
        None => url.clone(),
        Some(raw) => parse_http_url(&raw)
            .map_err(|e| errors.push(format!("CANDELA_NTFY_PUBLIC_URL {e}")))
            .ok()?,
    };
    Some(NtfyConfig {
        url,
        public_url,
        token,
    })
}

/// `CANDELA_NATIVE_REDIRECT_URIS`: absolute URIs without a fragment; custom
/// schemes (`candela://auth`) or http(s) with a host (e.g. a loopback
/// redirect of a desktop app). Schemes a browser would run or load locally
/// are refused.
fn parse_redirect_uris(
    get: &impl Fn(&str) -> Option<String>,
    errors: &mut Vec<String>,
) -> Vec<String> {
    const KEY: &str = "CANDELA_NATIVE_REDIRECT_URIS";
    let Some(raw) = get(KEY) else {
        return vec![DEFAULT_NATIVE_REDIRECT_URI.to_owned()];
    };
    let mut uris = Vec::new();
    for item in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        match Url::parse(item) {
            Ok(url)
                if url.fragment().is_none()
                    && !matches!(
                        url.scheme(),
                        "javascript" | "data" | "blob" | "file" | "about" | "vbscript"
                    )
                    && (!matches!(url.scheme(), "http" | "https") || url.host().is_some()) =>
            {
                uris.push(item.to_owned());
            }
            _ => errors.push(format!(
                "{KEY}: `{item}` must be an absolute URI like candela://auth, without a fragment"
            )),
        }
    }
    if uris.is_empty() && errors.iter().all(|e| !e.starts_with(KEY)) {
        errors.push(format!("{KEY} must list at least one URI"));
    }
    uris
}

fn parse_vapid(
    get: &impl Fn(&str) -> Option<String>,
    errors: &mut Vec<String>,
) -> Option<[u8; 32]> {
    use crate::push::vapid::{VapidKeys, decode_key};

    let public = get("CANDELA_VAPID_PUBLIC_KEY");
    let Some(raw) = get("CANDELA_VAPID_PRIVATE_KEY") else {
        if public.is_some() {
            errors.push("CANDELA_VAPID_PUBLIC_KEY needs CANDELA_VAPID_PRIVATE_KEY".into());
        }
        return None;
    };
    let Some((bytes, keys)) = decode_key(&raw).and_then(|b| {
        let keys = VapidKeys::from_private_bytes(&b)?;
        Some((<[u8; 32]>::try_from(b).ok()?, keys))
    }) else {
        errors.push(
            "CANDELA_VAPID_PRIVATE_KEY must be a P-256 private key: 32 bytes as base64url".into(),
        );
        return None;
    };
    if let Some(public) = public
        && decode_key(&public).as_deref() != decode_key(&keys.public_key()).as_deref()
    {
        errors.push(
            "CANDELA_VAPID_PUBLIC_KEY does not belong to CANDELA_VAPID_PRIVATE_KEY (it can be left out)"
                .into(),
        );
        return None;
    }
    Some(bytes)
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

/// A git commit: 7 to 40 hexadecimal characters, stored in lower case. Anything
/// else counts as unknown rather than as an error: it is only information.
fn parse_commit(raw: &str) -> Option<String> {
    let hash = raw.trim();
    let valid = (7..=40).contains(&hash.len()) && hash.bytes().all(|b| b.is_ascii_hexdigit());
    valid.then(|| hash.to_ascii_lowercase())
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
    fn databento_is_off_without_a_key_and_validated_with_one() {
        let cfg = load(MINIMAL).unwrap();
        assert!(cfg.databento.is_none());
        assert!(cfg.admins.is_empty());

        let mut vars = MINIMAL.to_vec();
        vars.push(("CANDELA_DATABENTO_API_KEY", "db-0123456789abcdef"));
        vars.push(("CANDELA_ADMINS", " Alice, bob ,,"));
        let cfg = load(&vars).unwrap();
        let db = cfg.databento.clone().unwrap();
        assert_eq!(db.monthly_budget_micros, 10_000_000);
        assert_eq!(db.equity_dataset, "EQUS.MINI");
        assert_eq!(db.url.as_str(), "https://hist.databento.com/");
        assert_eq!(cfg.admins, ["alice", "bob"]);
        assert!(!format!("{cfg:?}").contains("0123456789abcdef"));

        vars.push(("CANDELA_DATABENTO_MONTHLY_BUDGET_USD", "2.5"));
        vars.push(("CANDELA_DATABENTO_EQUITY_DATASET", "xnas.itch"));
        let db = load(&vars).unwrap().databento.unwrap();
        assert_eq!(db.monthly_budget_micros, 2_500_000);
        assert_eq!(db.equity_dataset, "XNAS.ITCH");

        for (key, bad) in [
            ("CANDELA_DATABENTO_MONTHLY_BUDGET_USD", "-1"),
            ("CANDELA_DATABENTO_MONTHLY_BUDGET_USD", "ten"),
            ("CANDELA_DATABENTO_EQUITY_DATASET", "EQUS"),
            ("CANDELA_DATABENTO_URL", "ftp://x"),
        ] {
            let mut v = MINIMAL.to_vec();
            v.push(("CANDELA_DATABENTO_API_KEY", "db-0123456789abcdef"));
            v.push((key, bad));
            assert!(load(&v).is_err(), "{key}={bad} accepted");
        }
    }

    #[test]
    fn commit_is_a_hash_or_unknown() {
        let commit = |value: &str| {
            let mut vars = MINIMAL.to_vec();
            vars.push(("CANDELA_COMMIT", value));
            load(&vars).unwrap().commit
        };
        assert_eq!(load(MINIMAL).unwrap().commit, None);
        let full = "b759b95d0c1f4a3e8d2b6c7f9a0e1d2c3b4a5f60";
        assert_eq!(commit(full).as_deref(), Some(full));
        assert_eq!(commit(" B759B95\n").as_deref(), Some("b759b95"));
        for unknown in [
            "",
            "dev",
            "main",
            "b759b9",
            "b759b95g",
            "b759b95-dirty",
            &format!("{full}0"),
            "żżżżżżż",
        ] {
            assert_eq!(commit(unknown), None, "{unknown:?} accepted");
        }
    }

    #[test]
    fn calendar_sources_are_on_by_default() {
        let calendar = load(MINIMAL).unwrap().calendar;
        assert!(calendar.public_sources);
        let urls = [
            &calendar.fed_url,
            &calendar.bea_url,
            &calendar.eurostat_url,
            &calendar.finnhub_url,
        ];
        assert!(urls.iter().all(|u| u.scheme() == "https"));
        let with = |value| {
            let vars = [MINIMAL, &[("CANDELA_CALENDAR_SOURCES", value)]].concat();
            load(&vars)
        };
        assert!(!with("false").unwrap().calendar.public_sources);
        assert!(with("true").unwrap().calendar.public_sources);
        let err = with("maybe").err().unwrap().to_string();
        assert!(err.contains("CANDELA_CALENDAR_SOURCES"), "{err}");
    }

    #[test]
    fn logos_are_on_by_default_and_keep_their_key_secret() {
        let logos = load(MINIMAL).unwrap().logos.unwrap();
        assert_eq!(logos.cache_bytes, 50 << 20);
        assert!(logos.logo_dev_secret_key.is_none());
        assert!(logos.elbstream);
        assert_eq!(logos.web3icons_url.host_str(), Some("cdn.jsdelivr.net"));

        let with = |extra: &[(&str, &str)]| {
            let extra: Vec<_> = extra.to_vec();
            let vars: Vec<_> = MINIMAL.iter().copied().chain(extra).collect();
            load(&vars)
        };
        let key = ("CANDELA_LOGO_DEV_SECRET_KEY", " sk_0123456789abcdef ");
        let cfg = with(&[key, ("CANDELA_LOGO_CACHE_SIZE", "5MiB")]).unwrap();
        assert!(!format!("{cfg:?}").contains("0123456789abcdef"));
        let logos = cfg.logos.unwrap();
        assert_eq!(logos.cache_bytes, 5 << 20);
        assert_eq!(
            logos.logo_dev_secret_key.as_deref(),
            Some("sk_0123456789abcdef")
        );

        let elbstream = |value| {
            let logos = with(&[("CANDELA_ELBSTREAM_LOGOS", value)]).unwrap().logos;
            logos.unwrap().elbstream
        };
        assert!(elbstream("true") && !elbstream("false"));

        assert!(with(&[("CANDELA_LOGOS", "off")]).unwrap().logos.is_none());
        assert!(with(&[("CANDELA_LOGOS", "true")]).unwrap().logos.is_some());
        for (name, bad) in [
            ("CANDELA_LOGOS", "maybe"),
            ("CANDELA_ELBSTREAM_LOGOS", "maybe"),
            ("CANDELA_LOGO_CACHE_SIZE", "0"),
            ("CANDELA_LOGO_DEV_SECRET_KEY", "pk_0123456789abcdef"),
            ("CANDELA_LOGO_DEV_SECRET_KEY", "sk_0123 456789"),
            ("CANDELA_LOGO_DEV_SECRET_KEY", "short"),
        ] {
            let err = with(&[(name, bad)]).err().unwrap().to_string();
            assert!(err.contains(name), "{name}={bad}: {err}");
            assert!(!err.contains("456789"), "the key is repeated: {err}");
        }
    }

    #[test]
    fn minimal_config_uses_defaults() {
        let cfg = load(MINIMAL).unwrap();
        assert_eq!(cfg.bind, "0.0.0.0:8080".parse().unwrap());
        assert_eq!(cfg.registration, RegistrationMode::Open);
        assert!(!cfg.trust_proxy);
        assert!(cfg.smtp.is_none());
        assert_eq!(cfg.secret_key[31], 31);
        assert_eq!(cfg.data_dir, PathBuf::from("./data"));
        assert_eq!(cfg.web_dir, None);
        assert_eq!(cfg.attachment_max_bytes, 10 * 1024 * 1024);
        assert_eq!(cfg.attachment_quota_bytes, 1024 * 1024 * 1024);
        assert_eq!(cfg.native_redirect_uris, ["candela://auth"]);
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
            ("CANDELA_ATTACHMENT_MAX_SIZE", "10 parsecs"),
            ("CANDELA_ATTACHMENT_QUOTA", "0"),
        ]);
        let err = load(&vars).unwrap_err();
        assert_eq!(err.0.len(), 7, "{err}");
    }

    #[test]
    fn parses_byte_sizes() {
        let parse = |s: &str| s.parse::<ByteSize>().map(|b| b.0);
        assert_eq!(parse("1048576"), Ok(1_048_576));
        assert_eq!(parse("10MiB"), Ok(10 * 1024 * 1024));
        assert_eq!(parse(" 10 mib "), Ok(10 * 1024 * 1024));
        assert_eq!(parse("2GiB"), Ok(2 << 30));
        assert_eq!(parse("512KiB"), Ok(512 * 1024));
        assert_eq!(parse("10MB"), Ok(10_000_000));
        assert_eq!(parse("1kb"), Ok(1_000));
        assert_eq!(parse("7b"), Ok(7));
        assert!(parse("0").is_err());
        assert!(parse("MiB").is_err());
        assert!(parse("-1").is_err());
        assert!(parse("1.5GiB").is_err());
        assert!(parse("10TiB").is_err());
        assert!(parse("99999999999999GiB").is_err());
    }

    #[test]
    fn reads_storage_settings() {
        let mut vars = MINIMAL.to_vec();
        vars.extend([
            ("CANDELA_DATA_DIR", "/var/lib/candela/data"),
            ("CANDELA_ATTACHMENT_MAX_SIZE", "5MiB"),
            ("CANDELA_ATTACHMENT_QUOTA", "200MB"),
        ]);
        let cfg = load(&vars).unwrap();
        assert_eq!(cfg.data_dir, PathBuf::from("/var/lib/candela/data"));
        assert_eq!(cfg.attachment_max_bytes, 5 << 20);
        assert_eq!(cfg.attachment_quota_bytes, 200_000_000);
    }

    #[test]
    fn push_defaults() {
        let push = load(MINIMAL).unwrap().push;
        assert!(push.ntfy.is_none());
        assert!(push.vapid_private_key.is_none());
        assert_eq!(push.vapid_subject, "https://candela.example.com");
        assert!(!push.allow_private_endpoints);
    }

    #[test]
    fn reads_push_settings() {
        // RFC 8291 appendix A application server key pair.
        const PRIVATE: &str = "yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw";
        const PUBLIC: &str = "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8";
        let mut vars = MINIMAL.to_vec();
        vars.extend([
            ("CANDELA_NTFY_URL", "http://ntfy:80"),
            ("CANDELA_NTFY_PUBLIC_URL", "https://ntfy.example.com"),
            ("CANDELA_NTFY_TOKEN", "tk_secret-ntfy-token"),
            ("CANDELA_VAPID_PRIVATE_KEY", PRIVATE),
            ("CANDELA_VAPID_PUBLIC_KEY", PUBLIC),
            ("CANDELA_VAPID_SUBJECT", "mailto:admin@example.com"),
            ("CANDELA_PUSH_ALLOW_PRIVATE_ENDPOINTS", "true"),
        ]);
        let cfg = load(&vars).unwrap();
        let ntfy = cfg.push.ntfy.as_ref().unwrap();
        assert_eq!(ntfy.url.as_str(), "http://ntfy/");
        assert_eq!(ntfy.public_url.as_str(), "https://ntfy.example.com/");
        assert_eq!(ntfy.token.as_deref(), Some("tk_secret-ntfy-token"));
        assert!(cfg.push.vapid_private_key.is_some());
        assert_eq!(cfg.push.vapid_subject, "mailto:admin@example.com");
        assert!(cfg.push.allow_private_endpoints);
        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains("tk_secret"));
        assert!(!dbg.contains(PRIVATE));

        // The public URL defaults to the publishing URL; the public key is optional.
        let mut vars = MINIMAL.to_vec();
        vars.extend([
            ("CANDELA_NTFY_URL", "https://ntfy.sh"),
            ("CANDELA_VAPID_PRIVATE_KEY", PRIVATE),
        ]);
        let cfg = load(&vars).unwrap();
        assert_eq!(
            cfg.push.ntfy.unwrap().public_url.as_str(),
            "https://ntfy.sh/"
        );
    }

    #[test]
    fn rejects_bad_push_settings() {
        let mut vars = MINIMAL.to_vec();
        vars.extend([
            ("CANDELA_NTFY_URL", "ntfy.sh"),
            ("CANDELA_VAPID_PRIVATE_KEY", "dG9vLXNob3J0"),
            ("CANDELA_VAPID_SUBJECT", "admin@example.com"),
            ("CANDELA_PUSH_ALLOW_PRIVATE_ENDPOINTS", "sometimes"),
        ]);
        let err = load(&vars).unwrap_err();
        assert_eq!(err.0.len(), 4, "{err}");

        let mut vars = MINIMAL.to_vec();
        vars.extend([
            ("CANDELA_NTFY_TOKEN", "x"),
            ("CANDELA_VAPID_PUBLIC_KEY", "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8"),
        ]);
        let err = load(&vars).unwrap_err();
        assert_eq!(err.0.len(), 2, "{err}");

        // A public key of another pair.
        let mut vars = MINIMAL.to_vec();
        vars.extend([
            ("CANDELA_VAPID_PRIVATE_KEY", "q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94"),
            ("CANDELA_VAPID_PUBLIC_KEY", "BP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A8"),
        ]);
        let err = load(&vars).unwrap_err();
        assert!(err.to_string().contains("does not belong"), "{err}");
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
    fn native_redirect_uris() {
        let mut vars = MINIMAL.to_vec();
        vars.push((
            "CANDELA_NATIVE_REDIRECT_URIS",
            " candela://auth , http://127.0.0.1:47123/callback",
        ));
        assert_eq!(
            load(&vars).unwrap().native_redirect_uris,
            ["candela://auth", "http://127.0.0.1:47123/callback"]
        );

        for bad in [
            "javascript:alert(1)",
            "candela://auth#x",
            "/relative",
            "data:text/html;base64",
            ",",
        ] {
            let mut vars = MINIMAL.to_vec();
            vars.push(("CANDELA_NATIVE_REDIRECT_URIS", bad));
            let err = load(&vars).unwrap_err();
            assert_eq!(err.0.len(), 1, "{bad}: {err}");
            assert!(err.0[0].contains("CANDELA_NATIVE_REDIRECT_URIS"), "{err}");
        }
    }

    #[test]
    fn cross_origin_defaults_are_same_origin() {
        let cfg = load(MINIMAL).unwrap();
        assert!(cfg.cors_origins.is_empty());
        assert_eq!(cfg.web_url, cfg.public_url);
        assert_eq!(
            cfg.webauthn,
            Some(WebauthnConfig {
                rp_id: "candela.example.com".into(),
                origins: vec!["https://candela.example.com".parse().unwrap()],
            })
        );
        assert!(cfg.is_allowed_origin("https://candela.example.com"));
        assert!(cfg.is_allowed_origin("https://CANDELA.example.com:443"));
        assert!(!cfg.is_allowed_origin("https://lofismusk.github.io"));
        assert!(!cfg.is_allowed_origin("http://candela.example.com"));
        assert!(!cfg.is_allowed_origin("null"));
        assert!(!cfg.is_allowed_origin(""));

        // An IP address cannot be an RP ID: passkeys off, not an error.
        let mut vars = MINIMAL.to_vec();
        vars.push(("CANDELA_PUBLIC_URL", "http://192.168.1.10:8080"));
        assert_eq!(load(&vars).unwrap().webauthn, None);
    }

    /// The GitHub Pages setup from docs/self-hosting.md.
    #[test]
    fn pages_setup() {
        let mut vars = MINIMAL.to_vec();
        vars.extend([
            ("CANDELA_PUBLIC_URL", "https://candela-demo.duckdns.org"),
            (
                "CANDELA_CORS_ORIGINS",
                " https://lofismusk.github.io , http://localhost:5173,https://lofismusk.github.io/",
            ),
            ("CANDELA_WEB_URL", "https://lofismusk.github.io/candela/"),
            ("CANDELA_WEBAUTHN_RP_ID", "LofisMusk.github.io"),
            ("CANDELA_WEBAUTHN_ORIGINS", "https://lofismusk.github.io"),
        ]);
        let cfg = load(&vars).unwrap();
        assert_eq!(
            cfg.cors_origins,
            ["https://lofismusk.github.io", "http://localhost:5173"]
        );
        assert!(cfg.is_allowed_origin("https://lofismusk.github.io"));
        assert!(cfg.is_allowed_origin("http://localhost:5173"));
        assert!(cfg.is_allowed_origin("https://candela-demo.duckdns.org"));
        assert!(!cfg.is_allowed_origin("https://evil.github.io"));
        assert!(!cfg.is_allowed_origin("http://localhost:5174"));
        let webauthn = cfg.webauthn.clone().unwrap();
        assert_eq!(webauthn.rp_id, "lofismusk.github.io");
        assert_eq!(
            webauthn.origins,
            [Url::parse("https://lofismusk.github.io").unwrap()]
        );
        let dbg = format!("{cfg:?}");
        assert!(dbg.contains("lofismusk.github.io"), "{dbg}");
        // The documented limitation: the native page's origin is not on the RP ID.
        assert!(!cfg.native_passkey_page_works());
    }

    /// The custom-domain setup from docs/self-hosting.md: web app on the apex
    /// (GitHub Pages), server on `api.`, RP ID = the apex.
    #[test]
    fn custom_domain_setup() {
        let mut vars = MINIMAL.to_vec();
        vars.extend([
            ("CANDELA_PUBLIC_URL", "https://api.example.com"),
            ("CANDELA_CORS_ORIGINS", "https://example.com"),
            ("CANDELA_WEB_URL", "https://example.com"),
            ("CANDELA_WEBAUTHN_RP_ID", "example.com"),
            (
                "CANDELA_WEBAUTHN_ORIGINS",
                "https://example.com,https://api.example.com",
            ),
        ]);
        let cfg = load(&vars).unwrap();
        assert_eq!(cfg.cors_origins, ["https://example.com"]);
        assert!(cfg.is_allowed_origin("https://example.com"));
        assert!(cfg.is_allowed_origin("https://api.example.com"));
        assert!(!cfg.is_allowed_origin("https://www.example.com"));
        assert_eq!(
            cfg.link("/verify-email#token=abc"),
            "https://example.com/verify-email#token=abc"
        );
        let webauthn = cfg.webauthn.clone().unwrap();
        assert_eq!(webauthn.rp_id, "example.com");
        assert_eq!(webauthn.origins.len(), 2);
        assert!(cfg.native_passkey_page_works());
        assert!(crate::auth::passkeys::relying_party(cfg.webauthn.as_ref()).is_some());

        // Without the api origin in the list, the native page cannot work.
        vars.push(("CANDELA_WEBAUTHN_ORIGINS", "https://example.com"));
        assert!(!load(&vars).unwrap().native_passkey_page_works());
        // Same-origin defaults: it works.
        assert!(load(MINIMAL).unwrap().native_passkey_page_works());
    }

    #[test]
    fn web_links() {
        let mut vars = MINIMAL.to_vec();
        vars.extend([
            ("CANDELA_CORS_ORIGINS", "https://lofismusk.github.io"),
            ("CANDELA_WEB_URL", "https://lofismusk.github.io/candela"),
        ]);
        let cfg = load(&vars).unwrap();
        assert_eq!(
            cfg.link("/verify-email#token=abc"),
            "https://lofismusk.github.io/candela/verify-email#token=abc"
        );
        let base = Url::parse("https://lofismusk.github.io/candela/").unwrap();
        assert_eq!(
            web_link(&base, "/?symbol=BINANCE:BTCUSDT"),
            "https://lofismusk.github.io/candela/?symbol=BINANCE:BTCUSDT"
        );
        assert_eq!(
            web_link(&base, "reset-password"),
            "https://lofismusk.github.io/candela/reset-password"
        );
        let root = Url::parse("https://candela.example.com").unwrap();
        assert_eq!(web_link(&root, "/"), "https://candela.example.com/");
        assert_eq!(
            web_link(&root, "/login"),
            "https://candela.example.com/login"
        );

        // Without CANDELA_WEB_URL links stay on CANDELA_PUBLIC_URL, even a subpath one.
        let mut vars = MINIMAL.to_vec();
        vars.push(("CANDELA_PUBLIC_URL", "https://example.com/candela/"));
        assert_eq!(
            load(&vars).unwrap().link("/login"),
            "https://example.com/candela/login"
        );
    }

    #[test]
    fn rejects_bad_cross_origin_settings() {
        for (key, value) in [
            ("CANDELA_CORS_ORIGINS", "*"),
            (
                "CANDELA_CORS_ORIGINS",
                "https://lofismusk.github.io/candela/",
            ),
            ("CANDELA_CORS_ORIGINS", "lofismusk.github.io"),
            ("CANDELA_CORS_ORIGINS", "ftp://example.com"),
            ("CANDELA_CORS_ORIGINS", "https://user@example.com"),
            ("CANDELA_WEB_URL", "lofismusk.github.io/candela"),
            ("CANDELA_WEB_URL", "https://candela.example.com/#x"),
            // Another origin that is not in CANDELA_CORS_ORIGINS.
            ("CANDELA_WEB_URL", "https://lofismusk.github.io/candela/"),
            ("CANDELA_WEBAUTHN_RP_ID", "https://candela.example.com"),
            ("CANDELA_WEBAUTHN_RP_ID", "candela.example.com:443"),
            ("CANDELA_WEBAUTHN_RP_ID", "192.168.1.10"),
            // The default origin (CANDELA_PUBLIC_URL) is not on this RP ID.
            ("CANDELA_WEBAUTHN_RP_ID", "lofismusk.github.io"),
            ("CANDELA_WEBAUTHN_ORIGINS", "https://lofismusk.github.io"),
            ("CANDELA_WEBAUTHN_ORIGINS", "https://notexample.com"),
            ("CANDELA_WEBAUTHN_ORIGINS", ","),
            (
                "CANDELA_WEBAUTHN_ORIGINS",
                "https://candela.example.com/path",
            ),
        ] {
            let mut vars = MINIMAL.to_vec();
            vars.push((key, value));
            let err = load(&vars).unwrap_err();
            assert_eq!(err.0.len(), 1, "{key}={value}: {err}");
            assert!(err.0[0].contains(key), "{key}={value}: {err}");
        }

        // A subdomain of the RP ID is a valid origin.
        let mut vars = MINIMAL.to_vec();
        vars.extend([
            ("CANDELA_WEBAUTHN_RP_ID", "example.com"),
            (
                "CANDELA_WEBAUTHN_ORIGINS",
                "https://candela.example.com,https://app.example.com",
            ),
        ]);
        let webauthn = load(&vars).unwrap().webauthn.unwrap();
        assert_eq!(webauthn.rp_id, "example.com");
        assert_eq!(webauthn.origins.len(), 2);

        // Origins without an RP ID need a public URL with a domain name.
        let mut vars = MINIMAL.to_vec();
        vars.extend([
            ("CANDELA_PUBLIC_URL", "http://192.168.1.10:8080"),
            ("CANDELA_WEBAUTHN_ORIGINS", "https://lofismusk.github.io"),
        ]);
        let err = load(&vars).unwrap_err();
        assert_eq!(err.0.len(), 1, "{err}");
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
