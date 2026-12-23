//! Market data over REST (`docs/api-market.md`). Live data: `stream`.

use std::fmt;

use candela_model::{Bar, Instrument, Symbol, Timeframe, TimestampMs};
use reqwest::{Method, StatusCode, Url};
use serde::{Deserialize, Serialize};

use crate::http::{Request, Response};
use crate::token::Secret;
use crate::{Client, Error, Result};

/// The only place a logo may be loaded from by the app itself.
const LOGO_ORIGIN: &str = "https://api.elbstream.com";

/// How fresh live data is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Realtime {
    /// As it happens.
    Live,
    /// The provider delays it.
    Delayed {
        /// Typical delay in minutes.
        minutes: u32,
    },
}

/// Which bars to load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarsRequest {
    /// The symbol.
    pub symbol: Symbol,
    /// The timeframe.
    pub timeframe: Timeframe,
    /// First opening time (inclusive), UTC ms. `None`: the last `limit` bars
    /// before `to`.
    pub from: Option<TimestampMs>,
    /// End of the opening times (exclusive), UTC ms. `None`: now, with the bar
    /// that is still forming.
    pub to: Option<TimestampMs>,
    /// At most this many bars, the most recent ones; the server allows 5000 and
    /// takes 1000 when neither `from` nor `limit` is given.
    pub limit: Option<u32>,
}

/// Bars of one symbol, oldest first. The last one may still be forming.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Bars {
    /// The symbol as requested.
    pub symbol: Symbol,
    /// Where the data comes from, e.g. `YAHOO:AAPL` for `ALPACA:AAPL` without keys.
    pub source: Symbol,
    /// The timeframe.
    pub timeframe: Timeframe,
    /// The bars. Fewer than `limit` means there is no more history.
    pub bars: Vec<Bar>,
}

/// What stands behind a symbol.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SymbolInfo {
    /// The symbol as requested.
    pub symbol: Symbol,
    /// Where recent bars and live data come from.
    pub source: Symbol,
    /// How fresh the live data is.
    pub realtime: Realtime,
    /// Name, tick size, session and so on.
    pub instrument: Instrument,
}

/// Which logo to load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogoRequest {
    /// The symbol.
    pub symbol: Symbol,
    /// Spend none of the operator's logo credits: for symbols the user did not
    /// pick, such as search results.
    pub free_only: bool,
    /// `Instrument::exchange` of the symbol, when known.
    pub exchange: Option<String>,
}

/// The logo of a symbol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Logo {
    /// The image itself: PNG or JPEG, 128 px, square; show it round on white.
    Image {
        /// `image/png` or `image/jpeg`.
        content_type: String,
        /// The file.
        bytes: Vec<u8>,
        /// How long it may be kept, in seconds.
        max_age_secs: u32,
    },
    /// An image the app loads from Elbstream itself. Their conditions
    /// (`docs/api-market.md#logos-at-elbstream`): a visible link "Logos by
    /// Elbstream" next to it, no referrer, no copies. An app that cannot keep
    /// them shows the letter.
    External {
        /// Address on `https://api.elbstream.com`, to be used as it is.
        url: String,
    },
    /// No logo: show the ticker's first letter.
    Missing {
        /// How long that holds, in seconds. 0: the server is still looking.
        max_age_secs: u32,
    },
}

/// What a provider is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderPurpose {
    /// Symbols, bars and live data.
    MarketData,
    /// Company earnings in the event calendar.
    Earnings,
    /// Something this version does not know.
    #[serde(other)]
    Other,
}

/// What a provider asks for as a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKeyKind {
    /// A key id and a secret.
    Pair,
    /// A secret alone.
    Single,
    /// Something this version does not know.
    #[serde(other)]
    Other,
}

/// Which of the provider's environments a key belongs to (Alpaca).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyEnvironment {
    /// The live account.
    Live,
    /// The paper account.
    Paper,
}

/// A provider in Settings → Data providers.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Provider {
    /// Id, e.g. `ALPACA`; the prefix of its symbols.
    pub id: String,
    /// Name for people.
    pub name: String,
    /// What it is for.
    pub purpose: ProviderPurpose,
    /// Whether this server can use it.
    pub available: bool,
    /// Whether the user can store a key.
    pub accepts_keys: bool,
    /// Whether it only works with one.
    pub requires_keys: bool,
    /// Which fields to ask for.
    pub key_kind: ProviderKeyKind,
    /// Where to get a free key.
    pub key_url: Option<String>,
    /// The stored key, masked.
    pub credentials: Option<ProviderCredentials>,
}

/// A stored key as the server shows it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ProviderCredentials {
    /// The provider's id.
    pub provider: String,
    /// Start and end of the key id, or the end of a single key.
    pub key_hint: String,
    /// Live or paper.
    pub environment: KeyEnvironment,
    /// When it was stored, UTC ms.
    pub updated_at: TimestampMs,
}

/// A key to store on the server, where it is encrypted.
#[derive(Clone, PartialEq, Eq)]
pub struct ProviderKey {
    /// The key id, for [`ProviderKeyKind::Pair`].
    pub key_id: Option<String>,
    /// The secret.
    pub secret: String,
    /// Which kind of key it is; `None` for the server's default (live).
    pub environment: Option<KeyEnvironment>,
}

impl fmt::Debug for ProviderKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderKey").finish_non_exhaustive()
    }
}

#[derive(Serialize)]
struct ProviderKeyBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    key_id: Option<Secret>,
    secret: Secret,
    #[serde(skip_serializing_if = "Option::is_none")]
    environment: Option<KeyEnvironment>,
}

#[derive(Deserialize)]
struct ExternalLogo {
    url: String,
}

impl Client {
    /// Loads bars. For older ones, pass the first bar's `time` as `to`.
    pub async fn bars(&self, request: BarsRequest) -> Result<Bars> {
        self.fetch(
            Request::get(&["bars"])
                .query("symbol", &request.symbol)
                .query("timeframe", request.timeframe)
                .query_opt("from", request.from)
                .query_opt("to", request.to)
                .query_opt("limit", request.limit),
        )
        .await
    }

    /// Searches symbols: exchange symbols first, then the providers' own.
    /// `provider` limits it to that provider's.
    pub async fn search_symbols(
        &self,
        query: String,
        provider: Option<String>,
    ) -> Result<Vec<Instrument>> {
        self.fetch(
            Request::get(&["symbols"])
                .query("q", query)
                .query_opt("provider", provider),
        )
        .await
    }

    /// Looks a symbol up.
    pub async fn resolve_symbol(&self, symbol: Symbol) -> Result<SymbolInfo> {
        self.fetch(Request::get(&["symbols", "resolve"]).query("symbol", symbol))
            .await
    }

    /// Loads the logo of a symbol. That there is none is not an error.
    pub async fn logo(&self, request: LogoRequest) -> Result<Logo> {
        let mut req = Request::get(&["logos"])
            .accept("image/*, application/json")
            .query("symbol", &request.symbol)
            .query_opt("exchange", request.exchange);
        if request.free_only {
            req = req.query("free_only", true);
        }
        Ok(read_logo(self.call(req).await?))
    }

    /// The data providers of this server with the user's keys, in display order.
    pub async fn providers(&self) -> Result<Vec<Provider>> {
        self.fetch(Request::get(&["providers"])).await
    }

    /// The user's stored key for a provider, masked; `None` when there is none.
    pub async fn provider_credentials(
        &self,
        provider: String,
    ) -> Result<Option<ProviderCredentials>> {
        let path = ["providers", &provider, "credentials"];
        match self.fetch(Request::get(&path)).await {
            Ok(credentials) => Ok(Some(credentials)),
            Err(Error::Api(err)) if err.status == 404 => Ok(None),
            Err(err) => Err(err),
        }
    }

    /// Stores the user's key for a provider. Live streams that used the old one
    /// start again by themselves.
    pub async fn save_provider_key(
        &self,
        provider: String,
        key: ProviderKey,
    ) -> Result<ProviderCredentials> {
        let body = ProviderKeyBody {
            key_id: key.key_id.map(Secret::new),
            secret: Secret::new(key.secret),
            environment: key.environment,
        };
        let path = ["providers", &provider, "credentials"];
        self.fetch(Request::new(Method::PUT, &path).json(&body)?)
            .await
    }

    /// Removes the user's key for a provider.
    pub async fn delete_provider_key(&self, provider: String) -> Result<()> {
        let path = ["providers", &provider, "credentials"];
        self.call(Request::new(Method::DELETE, &path)).await?;
        Ok(())
    }
}

fn read_logo(res: Response) -> Logo {
    let max_age_secs = res.max_age_secs();
    let missing = Logo::Missing { max_age_secs };
    if res.status != StatusCode::OK {
        return missing;
    }
    match res.content_type().as_str() {
        content_type @ ("image/png" | "image/jpeg") => Logo::Image {
            content_type: content_type.to_owned(),
            max_age_secs,
            bytes: res.body,
        },
        "application/json" => match res.json::<ExternalLogo>() {
            Ok(logo) if allowed_logo_url(&logo.url) => Logo::External { url: logo.url },
            _ => missing,
        },
        _ => missing,
    }
}

fn allowed_logo_url(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| {
        url.origin().ascii_serialization() == LOGO_ORIGIN
            && url.username().is_empty()
            && url.password().is_none()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_logos_come_from_one_place_only() {
        assert!(allowed_logo_url(
            "https://api.elbstream.com/logos/symbol/AAPL"
        ));
        for url in [
            "http://api.elbstream.com/logos",
            "https://api.elbstream.com.evil.example/logos",
            "https://api.elbstream.com@evil.example/logos",
            "https://user@api.elbstream.com/logos",
            "https://api.elbstream.com:8443/logos",
            "javascript:alert(1)",
        ] {
            assert!(!allowed_logo_url(url), "{url}");
        }
    }
}
