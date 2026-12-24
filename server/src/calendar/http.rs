//! Requests to the calendar's sources: fixed hosts ([`CalendarSettings`]), no
//! redirects, bounded in size and time, and nothing about this server or its
//! operator in them but the product name.

use std::time::Duration;

use reqwest::{
    StatusCode,
    header::{HeaderName, HeaderValue, RETRY_AFTER},
    redirect,
};
use url::Url;

use crate::config::CalendarSettings;

/// Largest answer read; Eurostat's calendar is the biggest with 0.9 MB.
const MAX_BODY: usize = 5 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    /// Without the URL.
    #[error("{0}")]
    Http(reqwest::Error),
    #[error("the answer is larger than {MAX_BODY} bytes")]
    TooLarge,
}

impl From<reqwest::Error> for FetchError {
    fn from(err: reqwest::Error) -> Self {
        Self::Http(err.without_url())
    }
}

#[derive(Debug)]
pub struct Reply {
    pub status: StatusCode,
    pub retry_after: Option<Duration>,
    pub body: Vec<u8>,
}

/// The client for all sources. `https` only, unless a test points one elsewhere.
pub fn client(settings: &CalendarSettings) -> reqwest::Result<reqwest::Client> {
    let https_only = [
        &settings.fed_url,
        &settings.bea_url,
        &settings.eurostat_url,
        &settings.finnhub_url,
    ]
    .iter()
    .all(|u| u.scheme() == "https");
    reqwest::Client::builder()
        .user_agent(concat!("candela-server/", env!("CARGO_PKG_VERSION")))
        .redirect(redirect::Policy::none())
        .https_only(https_only)
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(30))
        .no_gzip()
        .build()
}

pub async fn get(
    http: &reqwest::Client,
    url: Url,
    header: Option<(HeaderName, HeaderValue)>,
) -> Result<Reply, FetchError> {
    let mut request = http.get(url);
    if let Some((name, value)) = header {
        request = request.header(name, value);
    }
    let mut response = request.send().await?;
    let status = response.status();
    let retry_after = response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|v| v.to_str().ok()?.trim().parse().ok())
        .map(Duration::from_secs);
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if body.len() + chunk.len() > MAX_BODY {
            return Err(FetchError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Reply {
        status,
        retry_after,
        body,
    })
}
