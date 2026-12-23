//! Logos of coins and companies, fetched by the server and cached on disk.
//!
//! Browsers ask `GET /api/v1/logos` for a Candela symbol. [`asset`] says which
//! coin or company that is, [`cache`] keeps the answers (misses too),
//! [`source`] talks to the services. Where the server has no logo of its own,
//! [`elbstream`] may name one that the browser loads itself. The
//! endpoint needs a signed-in user: it is not an image proxy for the world, and
//! strangers cannot spend the operator's logo credits. No answer is ever an
//! error: without a logo it is `204`, and the client keeps its letter.

mod asset;
mod cache;
pub mod elbstream;
mod source;

use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex, PoisonError, Weak},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{
    Json, Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use candela_model::Symbol;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::time::Instant;
use utoipa::{IntoParams, ToSchema};

use self::{
    cache::{Cache, Record},
    source::{Answer, Sources},
};
use crate::{
    AppState,
    auth::AuthUser,
    config::LogoSettings,
    error::{ApiError, ApiResult, FieldError, Problem},
    extract::ApiQuery,
};

pub use self::{asset::Asset, cache::Image};

const DAY_MS: i64 = 86_400_000;
/// A stored logo is served this long before it is fetched again.
const LOGO_TTL_MS: i64 = 90 * DAY_MS;
/// A remembered miss.
const MISS_TTL_MS: i64 = 7 * DAY_MS;
/// How long a request waits for the services. The fetch goes on without it.
const WAIT: Duration = Duration::from_secs(4);
/// Longest `symbol` accepted.
const MAX_SYMBOL: usize = 100;

/// What the service answers for a symbol.
#[derive(Debug, PartialEq, Eq)]
pub enum Reply {
    Logo(Image),
    /// Not here, but at a service the browser may load it from.
    Elsewhere(ExternalLogo),
    /// There is none.
    Missing,
    /// None among the free ones; a request that may spend credits could find one.
    FreeMissing,
    /// Not known yet: still loading, or a service does not answer.
    Pending,
}

/// Which services to ask, given what the cache knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Plan {
    free: bool,
    metered: bool,
    /// The metered service would be asked if the request could spend.
    withheld: bool,
}

impl Plan {
    fn new(asset: &Asset, record: Option<Record>, now: i64, has_key: bool, spend: bool) -> Self {
        let fresh = record.filter(|r| {
            let ttl = if r.found { LOGO_TTL_MS } else { MISS_TTL_MS };
            // A clock set back must not keep an answer for ever.
            (0..ttl).contains(&(now - r.fetched_at))
        });
        let metered = has_key && fresh.is_none_or(|r| !r.found && !r.metered);
        Self {
            free: fresh.is_none() && matches!(asset, Asset::Crypto(_)),
            metered: metered && spend,
            withheld: metered && !spend,
        }
    }

    fn fetches(self) -> bool {
        self.free || self.metered
    }
}

/// Whose logo it is, and whom a client has to credit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum LogoSource {
    /// Needs a visible link "Logos by Elbstream" wherever such a logo shows.
    Elbstream,
}

/// A logo the client loads from another service itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ExternalLogo {
    /// Address for an `<img>`. `404` there means there is no logo.
    #[schema(
        example = "https://api.elbstream.com/logos/symbol/AAPL?exchange=NASDAQ&format=webp&size=128"
    )]
    pub url: String,
    pub source: LogoSource,
}

struct Inner {
    cache: Cache,
    sources: Sources,
    /// One fetch at a time per asset.
    flights: Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>,
    /// Assets left alone until then, after a failure of their own.
    backoff: Mutex<HashMap<String, Instant>>,
    /// Name logos at Elbstream when there is none here.
    elbstream: bool,
}

/// The logo service; cheap to clone.
#[derive(Clone)]
pub struct Logos(Arc<Inner>);

impl Logos {
    /// Opens the cache in `<data_dir>/logos`.
    pub fn open(data_dir: &Path, settings: &LogoSettings) -> anyhow::Result<Self> {
        Ok(Self(Arc::new(Inner {
            cache: Cache::open(data_dir, settings.cache_bytes)?,
            sources: Sources::new(settings.clone())?,
            flights: Mutex::default(),
            backoff: Mutex::default(),
            elbstream: settings.elbstream,
        })))
    }

    /// The logo of `symbol`. With `spend` false only the cache and the free
    /// source are used.
    pub async fn get(&self, symbol: &Symbol, spend: bool) -> Reply {
        let Some(asset) = Asset::of(symbol) else {
            return Reply::Missing;
        };
        let plan = self.0.plan(&asset, spend);
        // A stale logo is better than none: serve it, refresh behind it.
        let cached = self.0.cache.image(&asset).await;
        if cached.is_none() && !plan.fetches() {
            return if plan.withheld {
                Reply::FreeMissing
            } else {
                Reply::Missing
            };
        }
        if plan.fetches() && !self.0.backing_off(&asset) {
            // Its own task: a client that goes away does not waste the answer.
            let inner = self.0.clone();
            let refreshed = asset.clone();
            let task = tokio::spawn(async move { inner.refresh(&refreshed, spend).await });
            if cached.is_none() {
                let _ = tokio::time::timeout(WAIT, task).await;
            }
        }
        if let Some(image) = cached {
            return Reply::Logo(image);
        }
        if let Some(image) = self.0.cache.image(&asset).await {
            return Reply::Logo(image);
        }
        match self.0.plan(&asset, spend) {
            plan if plan.fetches() => Reply::Pending,
            plan if plan.withheld => Reply::FreeMissing,
            _ => Reply::Missing,
        }
    }
}

impl Logos {
    /// Like [`Self::get`], but a logo that is certainly missing here may be
    /// named at Elbstream. The own ones come first: while one could still be
    /// found (loading, or withheld to save credits) the answer stays as it is.
    pub async fn find(&self, symbol: &Symbol, exchange: Option<&str>, spend: bool) -> Reply {
        let reply = self.get(symbol, spend).await;
        if reply != Reply::Missing || !self.0.elbstream {
            return reply;
        }
        elbstream::url(symbol, exchange).map_or(reply, |url| {
            Reply::Elsewhere(ExternalLogo {
                url,
                source: LogoSource::Elbstream,
            })
        })
    }
}

impl Inner {
    fn plan(&self, asset: &Asset, spend: bool) -> Plan {
        let record = self.cache.record(asset);
        Plan::new(asset, record, now_ms(), self.sources.has_key(), spend)
    }

    fn flight(&self, key: String) -> Arc<tokio::sync::Mutex<()>> {
        let mut flights = self.flights.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(lock) = flights.get(&key).and_then(Weak::upgrade) {
            return lock;
        }
        flights.retain(|_, w| w.strong_count() > 0);
        let lock = Arc::new(tokio::sync::Mutex::new(()));
        flights.insert(key, Arc::downgrade(&lock));
        lock
    }

    fn backing_off(&self, asset: &Asset) -> bool {
        self.backoff
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&asset.key())
            .is_some_and(|until| Instant::now() < *until)
    }

    fn back_off(&self, asset: &Asset, time: Duration) {
        let now = Instant::now();
        let mut backoff = self.backoff.lock().unwrap_or_else(PoisonError::into_inner);
        backoff.retain(|_, until| now < *until);
        backoff.insert(asset.key(), now + time);
    }

    /// Asks the services and stores what they say.
    async fn refresh(&self, asset: &Asset, spend: bool) {
        let flight = self.flight(asset.key());
        let _guard = flight.lock().await;
        // Whoever held the lock may have settled it.
        let plan = self.plan(asset, spend);
        if !plan.fetches() || self.backing_off(asset) {
            return;
        }
        let mut answer = Answer::Missing;
        if plan.free
            && let Asset::Crypto(code) = asset
        {
            answer = self.sources.free(code).await;
        }
        let mut metered = false;
        if answer == Answer::Missing && plan.metered {
            // Remember the free half, whatever happens to the other.
            if plan.free {
                self.store(asset, None, false).await;
            }
            metered = true;
            answer = self.sources.metered(asset).await;
        }
        match answer {
            Answer::Found(image) => self.store(asset, Some(image), metered).await,
            Answer::Missing => self.store(asset, None, metered).await,
            Answer::Later(Some(time)) => self.back_off(asset, time),
            Answer::Later(None) => {}
        }
    }

    async fn store(&self, asset: &Asset, image: Option<Bytes>, metered: bool) {
        // A miss that did not ask everyone does not replace a stored logo:
        // keep that for another term.
        let kept = match image {
            None if !metered => self.cache.image(asset).await.map(|i| i.bytes),
            _ => None,
        };
        let image = image.or(kept);
        let record = Record {
            fetched_at: now_ms(),
            found: image.is_some(),
            metered,
        };
        if let Err(err) = self.cache.put(asset, record, image).await {
            tracing::warn!(asset = %asset.key(), %err, "cannot store a logo");
            // Do not ask the service again for every request meanwhile.
            self.back_off(asset, Duration::from_secs(300));
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

pub fn router() -> Router<AppState> {
    Router::new().route("/logos", get(get_logo))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LogoQuery {
    /// Candela symbol, e.g. `BINANCE:BTCUSDT`.
    pub symbol: String,
    /// Answer only from the server's cache and the free source, without
    /// spending the server's metered logo credits. For lists of symbols the
    /// user has not picked, such as search results.
    #[serde(default)]
    pub free_only: Option<bool>,
    /// `instrument.exchange` of the symbol, when known. Only US stocks of a data
    /// provider (`YAHOO:AAPL`) need it: a bare ticker can be another company
    /// abroad.
    #[serde(default)]
    pub exchange: Option<String>,
}

/// The logo of the coin or company behind a symbol.
///
/// A small raster image (PNG or JPEG), shared by all symbols of the same coin or
/// company; or JSON with the address of a logo this server may not pass on, which
/// the client loads itself and credits (see `LogoSource`). `204` when there is none, when it is not loaded yet, or when
/// logos are switched off on this server: show a letter instead. `Cache-Control`
/// says how long the answer holds, so asking again is cheap.
#[utoipa::path(get, path = "/api/v1/logos", tag = "market", operation_id = "get_logo",
    security(("bearer" = [])),
    params(LogoQuery),
    responses(
        (status = 200, description = "The logo, or where to load it", content(
            ("image/png"), ("image/jpeg"), (ExternalLogo = "application/json"),
        )),
        (status = 204, description = "No logo (now)"),
        (status = 304, description = "Not modified (`If-None-Match`)"),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn get_logo(
    State(state): State<AppState>,
    _user: AuthUser,
    ApiQuery(q): ApiQuery<LogoQuery>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let symbol = q
        .symbol
        .parse::<Symbol>()
        .ok()
        .filter(|_| q.symbol.len() <= MAX_SYMBOL)
        .ok_or_else(|| {
            ApiError::Validation(vec![FieldError {
                field: "symbol",
                message: "expected PROVIDER:TICKER, e.g. BINANCE:BTCUSDT".into(),
            }])
        })?;
    let reply = match &state.logos {
        Some(logos) => {
            let spend = !q.free_only.unwrap_or(false);
            logos.find(&symbol, q.exchange.as_deref(), spend).await
        }
        None => Reply::Missing,
    };
    respond(reply, &headers)
}

fn respond(reply: Reply, request: &HeaderMap) -> ApiResult<Response> {
    let cache_control = match &reply {
        Reply::Logo(_) => "private, max-age=604800",
        // Shorter: the operator can switch these off.
        Reply::Elsewhere(_) => "private, max-age=3600",
        Reply::Missing => "private, max-age=21600",
        Reply::FreeMissing => "private, max-age=60",
        Reply::Pending => "no-store",
    };
    let mut out = HeaderMap::new();
    out.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control),
    );
    let image = match reply {
        Reply::Logo(image) => image,
        Reply::Elsewhere(logo) => return Ok((out, Json(logo)).into_response()),
        _ => return Ok((StatusCode::NO_CONTENT, out).into_response()),
    };
    let digest = Sha256::digest(&image.bytes);
    let tag: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
    let etag = format!("\"{tag}\"");
    out.insert(
        header::ETAG,
        HeaderValue::from_str(&etag).map_err(ApiError::internal)?,
    );
    let unchanged = request
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|t| t.trim().trim_start_matches("W/") == etag);
    if unchanged {
        return Ok((StatusCode::NOT_MODIFIED, out).into_response());
    }
    out.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(image.kind.mime()),
    );
    // The bytes come from elsewhere: whatever they are, they stay an image.
    out.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    out.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
    Ok((out, image.bytes).into_response())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
