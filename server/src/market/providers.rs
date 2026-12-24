//! Which providers exist, and how the server builds provider instances.
//!
//! Keyless providers (Binance, Yahoo) are limited per IP, so the server shares
//! one instance of each. Keyed providers (Alpaca) get one instance per user key
//! pair, so rate limits and Alpaca's one-stream-per-key rule are per user.
//! Tests swap the whole factory for mocks ([`ProviderFactory`]).

use std::{fmt, sync::Arc};

use candela_market::{
    Provider,
    alpaca::{Alpaca, AlpacaConfig, AlpacaCredentials},
    binance::Binance,
    yahoo::Yahoo,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

pub const ALPACA: &str = "ALPACA";
pub const BINANCE: &str = "BINANCE";
pub const COINBASE: &str = "COINBASE";
pub const DATABENTO: &str = candela_market::databento::DATABENTO;
/// Company earnings for the event calendar; no prices.
pub const FINNHUB: &str = "FINNHUB";
pub const YAHOO: &str = "YAHOO";

/// What a provider's data is used for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    /// Prices: charts, search, paper trading, alerts.
    MarketData,
    /// Company earnings in the event calendar.
    Earnings,
}

/// What a user has to copy from the provider's site.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum KeyKind {
    /// A key id and a secret.
    Pair,
    /// One API key, sent as `secret`.
    Single,
}

/// Static facts about a provider the server knows.
#[derive(Debug, Clone, Copy)]
pub struct ProviderInfo {
    pub id: &'static str,
    pub name: &'static str,
    /// Users can store API keys for it.
    pub accepts_keys: bool,
    /// Market data needs the user's own key.
    pub requires_keys: bool,
    /// An adapter exists (Coinbase keys can be stored before the adapter lands).
    pub available: bool,
    pub purpose: Purpose,
    pub key_kind: KeyKind,
    /// Where a user makes a key.
    pub key_url: Option<&'static str>,
}

/// Every provider, in display order.
pub const PROVIDERS: &[ProviderInfo] = &[
    ProviderInfo {
        id: BINANCE,
        name: "Binance",
        accepts_keys: true,
        requires_keys: false,
        available: true,
        purpose: Purpose::MarketData,
        key_kind: KeyKind::Pair,
        key_url: None,
    },
    ProviderInfo {
        id: ALPACA,
        name: "Alpaca",
        accepts_keys: true,
        requires_keys: true,
        available: true,
        purpose: Purpose::MarketData,
        key_kind: KeyKind::Pair,
        key_url: Some("https://app.alpaca.markets/signup"),
    },
    ProviderInfo {
        id: YAHOO,
        name: "Yahoo Finance",
        accepts_keys: false,
        requires_keys: false,
        available: true,
        purpose: Purpose::MarketData,
        key_kind: KeyKind::Pair,
        key_url: None,
    },
    ProviderInfo {
        id: DATABENTO,
        name: "Databento (server-wide, history)",
        accepts_keys: false,
        requires_keys: false,
        // Listed as available only when the server has a key (`list_providers`).
        available: true,
        purpose: Purpose::MarketData,
        key_kind: KeyKind::Pair,
        key_url: None,
    },
    ProviderInfo {
        id: COINBASE,
        name: "Coinbase",
        accepts_keys: true,
        requires_keys: false,
        available: false,
        purpose: Purpose::MarketData,
        key_kind: KeyKind::Pair,
        key_url: None,
    },
    ProviderInfo {
        id: FINNHUB,
        name: "Finnhub",
        accepts_keys: true,
        requires_keys: true,
        available: true,
        purpose: Purpose::Earnings,
        key_kind: KeyKind::Single,
        key_url: Some("https://finnhub.io/register"),
    },
];

/// Looks up a provider by id (case-insensitive).
pub fn info(id: &str) -> Option<&'static ProviderInfo> {
    PROVIDERS.iter().find(|p| p.id.eq_ignore_ascii_case(id))
}

/// Which kind of key a user registered. Alpaca serves asset metadata from the
/// trading API, whose host differs for paper and live keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum KeyEnvironment {
    #[default]
    Live,
    Paper,
}

impl KeyEnvironment {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Paper => "paper",
        }
    }

    pub fn parse(s: &str) -> Self {
        if s == "paper" {
            Self::Paper
        } else {
            Self::Live
        }
    }
}

/// A decrypted key pair. `Debug` never prints the values; never log them.
#[derive(Clone, Serialize, Deserialize)]
pub struct Credentials {
    pub key_id: String,
    pub secret: String,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Credentials { .. }")
    }
}

/// Builds provider instances. The real implementation is [`LiveProviders`].
pub trait ProviderFactory: Send + Sync + 'static {
    /// The shared instance of a provider that needs no key.
    fn shared(&self, id: &str) -> Option<Arc<dyn Provider>>;

    /// A new instance using one user's key pair.
    fn keyed(
        &self,
        id: &str,
        credentials: &Credentials,
        environment: KeyEnvironment,
    ) -> Option<Arc<dyn Provider>>;
}

/// Production adapters from `candela-market`. Creating them does no I/O.
pub struct LiveProviders {
    binance: Arc<dyn Provider>,
    yahoo: Arc<dyn Provider>,
}

impl Default for LiveProviders {
    fn default() -> Self {
        Self {
            binance: Arc::new(Binance::new()),
            yahoo: Arc::new(Yahoo::new()),
        }
    }
}

impl LiveProviders {
    /// The production adapters, with Binance's symbol lists loading in the
    /// background so that the first search finds them.
    pub fn warmed_up() -> Self {
        let binance = Binance::new();
        binance.warm_up();
        Self {
            binance: Arc::new(binance),
            ..Self::default()
        }
    }
}

impl ProviderFactory for LiveProviders {
    fn shared(&self, id: &str) -> Option<Arc<dyn Provider>> {
        match id {
            BINANCE => Some(self.binance.clone()),
            YAHOO => Some(self.yahoo.clone()),
            _ => None,
        }
    }

    fn keyed(
        &self,
        id: &str,
        credentials: &Credentials,
        environment: KeyEnvironment,
    ) -> Option<Arc<dyn Provider>> {
        match id {
            ALPACA => {
                let creds = AlpacaCredentials {
                    key_id: credentials.key_id.clone(),
                    secret_key: credentials.secret.clone(),
                };
                let config = match environment {
                    KeyEnvironment::Live => AlpacaConfig::live(),
                    KeyEnvironment::Paper => AlpacaConfig::default(),
                };
                Some(Arc::new(Alpaca::with_config(creds, config)))
            }
            _ => None,
        }
    }
}

/// The Yahoo ticker of a US stock ticker from Alpaca: share classes use `-`
/// on Yahoo (`BRK-B`) and `.` on Alpaca (`BRK.B`).
pub fn alpaca_to_yahoo(ticker: &str) -> String {
    ticker.trim().replace('.', "-")
}

/// Masks a secret that has no key id: only its last characters.
pub fn secret_hint(secret: &str) -> String {
    let chars: Vec<char> = secret.trim().chars().collect();
    let shown = if chars.len() >= 16 { 4 } else { 0 };
    let tail: String = chars[chars.len() - shown..].iter().collect();
    format!("…{tail}")
}

/// Masks a key id for display: `PKAB…7Q2X`. Short ids show only the end.
pub fn key_hint(key_id: &str) -> String {
    let chars: Vec<char> = key_id.trim().chars().collect();
    let n = chars.len();
    if n >= 12 {
        let head: String = chars[..4].iter().collect();
        let tail: String = chars[n - 4..].iter().collect();
        format!("{head}…{tail}")
    } else if n >= 6 {
        let tail: String = chars[n - 2..].iter().collect();
        format!("…{tail}")
    } else {
        "…".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_never_reveal_much() {
        assert_eq!(key_hint("PKABCDEFGHIJ7Q2X"), "PKAB…7Q2X");
        assert_eq!(key_hint("abcdefg"), "…fg");
        assert_eq!(key_hint("abc"), "…");
        assert_eq!(secret_hint("abcdefghijklmnop7q2x"), "…7q2x");
        assert_eq!(secret_hint("abcdefgh"), "…");
    }

    #[test]
    fn alpaca_share_classes_map_to_yahoo() {
        assert_eq!(alpaca_to_yahoo("BRK.B"), "BRK-B");
        assert_eq!(alpaca_to_yahoo("AAPL"), "AAPL");
    }

    #[test]
    fn provider_lookup() {
        assert_eq!(info("alpaca").map(|p| p.id), Some(ALPACA));
        assert!(info("NOPE").is_none());
        assert!(PROVIDERS.iter().all(|p| p.accepts_keys || !p.requires_keys));
    }

    #[test]
    fn credentials_debug_is_redacted() {
        let c = Credentials {
            key_id: "key".into(),
            secret: "hunter2".into(),
        };
        assert!(!format!("{c:?}").contains("hunter2"));
    }
}
