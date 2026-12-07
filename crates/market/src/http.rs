//! Rate-limited JSON-over-HTTP client shared by the adapters.

use std::sync::Arc;
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::{HeaderMap, RETRY_AFTER};
use serde::de::DeserializeOwned;

use crate::{Error, RateLimit, Result, RetryPolicy, TokenBucket};

/// Default `User-Agent` for provider requests.
pub(crate) const USER_AGENT: &str = concat!("candela/", env!("CARGO_PKG_VERSION"));

/// A GET-only HTTP client with a token bucket and retry/backoff.
#[derive(Debug, Clone)]
pub(crate) struct Http {
    client: reqwest::Client,
    bucket: Arc<TokenBucket>,
    retry: RetryPolicy,
}

impl Http {
    pub(crate) fn new(limit: RateLimit, retry: RetryPolicy, user_agent: &str) -> Self {
        let client = reqwest::Client::builder()
            .user_agent(user_agent)
            .timeout(Duration::from_secs(30))
            .build()
            // Building only fails if the TLS backend cannot initialise, which
            // would make the whole crate useless; fall back to the default.
            .unwrap_or_default();
        Self {
            client,
            bucket: Arc::new(TokenBucket::new(limit)),
            retry,
        }
    }

    /// GETs `url` and decodes a JSON body. `weight` is the request's cost in
    /// bucket tokens. Retries 429/418 and 5xx with backoff, honouring
    /// `Retry-After`. Other non-success statuses become errors.
    pub(crate) async fn get_json<T: DeserializeOwned>(
        &self,
        url: &str,
        query: &[(&str, String)],
        headers: HeaderMap,
        weight: f64,
    ) -> Result<T> {
        let mut attempt = 0;
        loop {
            self.bucket.acquire(weight).await;
            let resp = self
                .client
                .get(url)
                .query(query)
                .headers(headers.clone())
                .send()
                .await;
            let resp = match resp {
                Ok(r) => r,
                Err(e)
                    if attempt < self.retry.max_retries && (e.is_timeout() || e.is_connect()) =>
                {
                    tokio::time::sleep(self.retry.delay(attempt)).await;
                    attempt += 1;
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            let status = resp.status();
            if status.is_success() {
                let bytes = resp.bytes().await?;
                return Ok(serde_json::from_slice(&bytes)?);
            }
            let throttled = status == StatusCode::TOO_MANY_REQUESTS || status.as_u16() == 418;
            if (throttled || status.is_server_error()) && attempt < self.retry.max_retries {
                let delay = retry_after(resp.headers())
                    .unwrap_or_else(|| self.retry.delay(attempt))
                    .min(self.retry.max_delay);
                if throttled {
                    tracing::warn!(status = status.as_u16(), ?delay, "provider throttled us");
                    self.bucket.pause(delay).await;
                } else {
                    tokio::time::sleep(delay).await;
                }
                attempt += 1;
                continue;
            }
            if throttled {
                return Err(Error::RateLimited);
            }
            if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
                return Err(Error::Unauthorized);
            }
            let body = resp.text().await.unwrap_or_default();
            return Err(Error::Http {
                status: status.as_u16(),
                message: body.chars().take(300).collect(),
            });
        }
    }
}

fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    let secs: u64 = headers
        .get(RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some(Duration::from_secs(secs))
}
