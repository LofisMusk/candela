//! Databento historical API client (`hist.databento.com`), for deep 1-minute
//! history of CME futures and US equities.
//!
//! Databento is pay-per-byte, so this is **not** a [`crate::Provider`]: every
//! billable call is explicit ([`Databento::ohlcv_1m`]), and the server checks
//! the price first with the free [`Databento::cost`] and caches what it buys.
//! Only `ohlcv-1m` is ever requested; other timeframes are resampled.
//!
//! HTTP: `POST` form bodies for `timeseries.get_range`, `metadata.get_cost`
//! and `symbology.resolve`, `GET` for `metadata.get_dataset_range`; the key is
//! the Basic-auth user name with an empty password. Bars come back as
//! uncompressed DBN ([`dbn`]). The key never appears in logs or errors.

pub mod catalog;
pub mod dbn;

use std::{fmt, sync::Arc, time::Duration};

use candela_model::{Bar, TimestampMs};
use chrono::{DateTime, NaiveDate};
use reqwest::{Method, RequestBuilder, StatusCode};
use serde::Deserialize;

use crate::http::{CONNECT_TIMEOUT, USER_AGENT};
use crate::{Error, RateLimit, Result, RetryPolicy, TokenBucket};

pub use catalog::{CME_DATASET, DATABENTO, DEFAULT_EQUITY_DATASET, SType, Ticker};

/// The only schema Candela buys.
pub const SCHEMA: &str = "ohlcv-1m";

/// A Databento API key. `Debug` never prints it.
#[derive(Clone)]
pub struct ApiKey(String);

impl ApiKey {
    /// Wraps a key (`db-…`).
    pub fn new(key: impl Into<String>) -> Self {
        Self(key.into())
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(..)")
    }
}

/// Client settings.
#[derive(Debug, Clone)]
pub struct DatabentoConfig {
    /// API base, `https://hist.databento.com`.
    pub base: String,
    /// US equities dataset (default [`DEFAULT_EQUITY_DATASET`]).
    pub equity_dataset: String,
    /// Client-side request budget. Databento allows 100 time-series and 20
    /// metadata requests per second per team; we stay far below.
    pub rate_limit: RateLimit,
    /// Backoff on 429/5xx (a failed status is not billed).
    pub retry: RetryPolicy,
    /// Timeout of one `get_range` call (large ranges stream for a while).
    pub range_timeout: Duration,
}

impl Default for DatabentoConfig {
    fn default() -> Self {
        Self {
            base: "https://hist.databento.com".into(),
            equity_dataset: DEFAULT_EQUITY_DATASET.into(),
            rate_limit: RateLimit {
                burst: 5.0,
                per_second: 5.0,
            },
            retry: RetryPolicy::default(),
            range_timeout: Duration::from_secs(300),
        }
    }
}

/// One `ohlcv-1m` range of one symbol, `[from, to)` in UTC ms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangeRequest {
    /// Dataset, e.g. `GLBX.MDP3`.
    pub dataset: String,
    /// Symbol in `stype_in` symbology, e.g. `ES.c.0`.
    pub symbol: String,
    /// Symbology of `symbol`.
    pub stype_in: SType,
    /// Start (inclusive).
    pub from: TimestampMs,
    /// End (exclusive).
    pub to: TimestampMs,
}

impl RangeRequest {
    fn form(&self) -> Vec<(&'static str, String)> {
        vec![
            ("dataset", self.dataset.clone()),
            ("symbols", self.symbol.clone()),
            ("schema", SCHEMA.to_owned()),
            ("stype_in", self.stype_in.as_str().to_owned()),
            ("stype_out", "instrument_id".to_owned()),
            ("start", ns(self.from)),
            ("end", ns(self.to)),
        ]
    }
}

fn ns(ms: TimestampMs) -> String {
    (i128::from(ms) * 1_000_000).to_string()
}

/// Bars bought with one `get_range` call.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Fetched {
    /// 1-minute bars, oldest first, stamped at the minute's start.
    pub bars: Vec<Bar>,
    /// Size of the response body (uncompressed DBN, what Databento bills).
    pub bytes: u64,
    /// OHLCV records in the response.
    pub records: u64,
}

/// Where a dataset's `ohlcv-1m` data starts and ends, UTC ms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatasetRange {
    /// First available instant.
    pub start: TimestampMs,
    /// Data is available before this instant.
    pub end: TimestampMs,
}

/// The Databento historical client.
#[derive(Debug, Clone)]
pub struct Databento {
    client: reqwest::Client,
    key: ApiKey,
    config: DatabentoConfig,
    bucket: Arc<TokenBucket>,
}

impl Databento {
    /// A client with the default configuration.
    pub fn new(key: ApiKey) -> Self {
        Self::with_config(key, DatabentoConfig::default())
    }

    /// A client with a custom configuration (tests point `base` at a mock).
    pub fn with_config(key: ApiKey, config: DatabentoConfig) -> Self {
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(Duration::from_secs(30))
            // Bars come uncompressed anyway (they are billed that way).
            .no_gzip()
            .build()
            .unwrap_or_default();
        Self {
            client,
            key,
            bucket: Arc::new(TokenBucket::new(config.rate_limit)),
            config,
        }
    }

    /// The US equities dataset in use.
    pub fn equity_dataset(&self) -> &str {
        &self.config.equity_dataset
    }

    /// Price of `req` in USD (`metadata.get_cost`, free).
    pub async fn cost(&self, req: &RangeRequest) -> Result<f64> {
        let form = req.form();
        let body = self
            .send(Method::POST, "metadata.get_cost", |b| b.form(&form))
            .await?;
        let cost: f64 = serde_json::from_slice(&body)?;
        if !cost.is_finite() || cost < 0.0 {
            return Err(Error::Parse(format!("invalid cost {cost}")));
        }
        Ok(cost)
    }

    /// Buys `ohlcv-1m` bars (`timeseries.get_range`, **billable**). Bars are
    /// sorted and de-duplicated by time.
    pub async fn ohlcv_1m(&self, req: &RangeRequest) -> Result<Fetched> {
        let mut form = req.form();
        form.push(("encoding", "dbn".to_owned()));
        form.push(("compression", "none".to_owned()));
        let timeout = self.config.range_timeout;
        let body = self
            .send(Method::POST, "timeseries.get_range", |b| {
                b.form(&form).timeout(timeout)
            })
            .await?;
        let decoded = dbn::decode_ohlcv(&body)?;
        let mut bars = decoded.bars;
        bars.sort_by_key(|b| b.time);
        bars.dedup_by_key(|b| b.time);
        Ok(Fetched {
            bars,
            bytes: body.len() as u64,
            records: decoded.records,
        })
    }

    /// The `ohlcv-1m` range of a dataset (`metadata.get_dataset_range`, free).
    pub async fn dataset_range(&self, dataset: &str) -> Result<DatasetRange> {
        #[derive(Deserialize)]
        struct Span {
            start: String,
            end: String,
        }
        #[derive(Deserialize)]
        struct Resp {
            start: String,
            end: String,
            #[serde(default)]
            schema: std::collections::HashMap<String, Span>,
        }
        let query = [("dataset", dataset.to_owned())];
        let body = self
            .send(Method::GET, "metadata.get_dataset_range", |b| {
                b.query(&query)
            })
            .await?;
        let resp: Resp = serde_json::from_slice(&body)?;
        let (start, end) = match resp.schema.get(SCHEMA) {
            Some(s) => (s.start.as_str(), s.end.as_str()),
            None => (resp.start.as_str(), resp.end.as_str()),
        };
        Ok(DatasetRange {
            start: parse_time(start)?,
            end: parse_time(end)?,
        })
    }

    /// Whether `symbol` names an instrument on some UTC date in `[from, to)`
    /// (`symbology.resolve`, free).
    pub async fn symbol_exists(
        &self,
        dataset: &str,
        symbol: &str,
        stype_in: SType,
        from: TimestampMs,
        to: TimestampMs,
    ) -> Result<bool> {
        let day = |t: TimestampMs| {
            DateTime::from_timestamp_millis(t)
                .map(|d| d.date_naive().to_string())
                .ok_or_else(|| Error::Unsupported(format!("time {t} out of range")))
        };
        let (from, to) = (day(from)?, day(to)?);
        #[derive(Deserialize)]
        struct Resp {
            #[serde(default)]
            result: std::collections::HashMap<String, Vec<serde_json::Value>>,
            #[serde(default)]
            not_found: Vec<String>,
        }
        let form = [
            ("dataset", dataset.to_owned()),
            ("symbols", symbol.to_owned()),
            ("stype_in", stype_in.as_str().to_owned()),
            ("stype_out", "instrument_id".to_owned()),
            ("start_date", from),
            ("end_date", to),
        ];
        let body = self
            .send(Method::POST, "symbology.resolve", |b| b.form(&form))
            .await?;
        let resp: Resp = serde_json::from_slice(&body)?;
        Ok(!resp.not_found.iter().any(|s| s == symbol)
            && resp.result.get(symbol).is_some_and(|v| !v.is_empty()))
    }

    /// Sends one request with retries on 429/5xx and connection failures.
    /// Errors never contain the key or the URL.
    async fn send(
        &self,
        method: Method,
        endpoint: &str,
        build: impl Fn(RequestBuilder) -> RequestBuilder,
    ) -> Result<Vec<u8>> {
        let url = format!("{}/v0/{endpoint}", self.config.base.trim_end_matches('/'));
        let retry = self.config.retry;
        let mut attempt = 0;
        loop {
            self.bucket.acquire(1.0).await;
            let req = self
                .client
                .request(method.clone(), &url)
                .basic_auth(&self.key.0, Some(""))
                .header(reqwest::header::ACCEPT, "application/json");
            let resp = match build(req).send().await {
                Ok(r) => r,
                // Nothing reached the server: safe to retry, nothing billed.
                // Once is enough: somebody waits for the chart.
                Err(e) if attempt == 0 && retry.max_retries > 0 && e.is_connect() => {
                    tokio::time::sleep(retry.delay(attempt)).await;
                    attempt += 1;
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            let status = resp.status();
            if status.is_success() {
                return Ok(resp.bytes().await?.to_vec());
            }
            let throttled = status == StatusCode::TOO_MANY_REQUESTS;
            if (throttled || status.is_server_error()) && attempt < retry.max_retries {
                let delay = retry_after(&resp).unwrap_or_else(|| retry.delay(attempt));
                let delay = delay.min(retry.max_delay);
                if throttled {
                    tracing::warn!(?delay, "Databento throttled us");
                    self.bucket.pause(delay).await;
                } else {
                    tokio::time::sleep(delay).await;
                }
                attempt += 1;
                continue;
            }
            let message = detail(&resp.bytes().await.unwrap_or_default());
            return Err(match status {
                StatusCode::TOO_MANY_REQUESTS => Error::RateLimited,
                StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Error::Unauthorized,
                StatusCode::NOT_FOUND => Error::NotFound(message),
                StatusCode::UNPROCESSABLE_ENTITY => Error::Unsupported(message),
                _ => Error::Http {
                    status: status.as_u16(),
                    message,
                },
            });
        }
    }
}

fn retry_after(resp: &reqwest::Response) -> Option<Duration> {
    let secs: u64 = resp
        .headers()
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some(Duration::from_secs(secs))
}

/// The `detail` of a JSON error body, else the start of the text.
fn detail(body: &[u8]) -> String {
    let text = match serde_json::from_slice::<serde_json::Value>(body) {
        Ok(serde_json::Value::Object(map)) => match map.get("detail") {
            Some(serde_json::Value::String(s)) => s.clone(),
            Some(other) => other.to_string(),
            None => String::from_utf8_lossy(body).into_owned(),
        },
        _ => String::from_utf8_lossy(body).into_owned(),
    };
    text.chars().take(300).collect()
}

/// RFC 3339 with up to nanoseconds (`2010-06-06T00:00:00.000000000Z`) or a
/// plain date.
fn parse_time(s: &str) -> Result<TimestampMs> {
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Ok(t.timestamp_millis());
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .ok()
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(|t| t.and_utc().timestamp_millis())
        .ok_or_else(|| Error::Parse(format!("invalid time `{s}`")))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn times_and_details() {
        assert_eq!(
            parse_time("2010-06-06T00:00:00.000000000Z").unwrap(),
            1_275_782_400_000
        );
        assert_eq!(parse_time("2010-06-06").unwrap(), 1_275_782_400_000);
        assert!(parse_time("soon").is_err());
        assert_eq!(detail(br#"{"detail":"nope"}"#), "nope");
        assert_eq!(detail(b"plain"), "plain");
        assert_eq!(ns(1_500), "1500000000");
        assert!(!format!("{:?}", ApiKey::new("db-secret")).contains("secret"));
    }
}
