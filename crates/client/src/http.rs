//! Plain HTTP: builds requests under `/api/v1` and reads whole answers. Tokens
//! and retries are the session's business (`session.rs`).

use std::time::Duration;

use reqwest::header::{
    ACCEPT, AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue,
    IF_MATCH, IF_NONE_MATCH,
};
use reqwest::{Method, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::ApiError;
use crate::token::Secret;
use crate::{Error, Result, ServerUrl, random};

/// Including TLS. The repeat of a refresh counts on it (`session.rs`).
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Long, because the server may have to buy or page history before it answers.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

/// One request below `/api/v1`. It can be sent again (after a token refresh).
#[derive(Clone)]
pub(crate) struct Request {
    method: Method,
    /// Path below the server's address, not encoded.
    path: Vec<String>,
    query: Vec<(&'static str, String)>,
    /// Media type and bytes, serialised once.
    body: Option<(String, Vec<u8>)>,
    /// `If-Match` or `If-None-Match`.
    condition: Option<(HeaderName, String)>,
    accept: &'static str,
    timeout: Duration,
}

impl Request {
    /// A request to `/api/v1/<path>`.
    pub(crate) fn new(method: Method, path: &[&str]) -> Self {
        let mut full = vec!["api".to_owned(), "v1".to_owned()];
        full.extend(path.iter().map(|&s| s.to_owned()));
        Self {
            method,
            path: full,
            query: Vec::new(),
            body: None,
            condition: None,
            accept: "application/json",
            timeout: REQUEST_TIMEOUT,
        }
    }

    pub(crate) fn get(path: &[&str]) -> Self {
        Self::new(Method::GET, path)
    }

    /// `GET /healthz`, the only path outside `/api/v1`.
    pub(crate) fn healthz() -> Self {
        Self {
            path: vec!["healthz".to_owned()],
            ..Self::get(&[])
        }
    }

    pub(crate) fn query(mut self, name: &'static str, value: impl ToString) -> Self {
        self.query.push((name, value.to_string()));
        self
    }

    pub(crate) fn query_opt(self, name: &'static str, value: Option<impl ToString>) -> Self {
        match value {
            Some(value) => self.query(name, value),
            None => self,
        }
    }

    pub(crate) fn json(mut self, body: &impl Serialize) -> Result<Self> {
        let body = serde_json::to_vec(body).map_err(|err| Error::invalid(err.to_string()))?;
        self.body = Some(("application/json".to_owned(), body));
        Ok(self)
    }

    /// One file as `multipart/form-data`, in the part `file`. The server ignores
    /// the part's media type and looks at the bytes.
    pub(crate) fn file(mut self, name: &str, bytes: &[u8]) -> Result<Self> {
        let boundary = random::id()?;
        // As browsers write names (WHATWG form data): nothing ends the header.
        let name = name
            .replace('"', "%22")
            .replace('\r', "%0D")
            .replace('\n', "%0A");
        let mut body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        self.body = Some((format!("multipart/form-data; boundary={boundary}"), body));
        Ok(self)
    }

    /// Writes only when the document still has `version` (0: when there is none).
    pub(crate) fn if_match(mut self, version: i64) -> Self {
        self.condition = Some((IF_MATCH, format!("\"{version}\"")));
        self
    }

    /// Answers `304` when the document still has `version`.
    pub(crate) fn if_none_match(mut self, version: i64) -> Self {
        self.condition = Some((IF_NONE_MATCH, format!("\"{version}\"")));
        self
    }

    pub(crate) fn accept(mut self, accept: &'static str) -> Self {
        self.accept = accept;
        self
    }

    pub(crate) fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

/// A whole answer, successful or not.
pub(crate) struct Response {
    pub(crate) status: StatusCode,
    headers: HeaderMap,
    pub(crate) body: Vec<u8>,
}

impl Response {
    pub(crate) fn json<T: DeserializeOwned>(&self) -> Result<T> {
        serde_json::from_slice(&self.body).map_err(|err| Error::InvalidResponse {
            // serde names fields and positions, never the values around them,
            // except for a value of the wrong type. Tokens are strings where
            // strings are expected, so they cannot end up in here.
            message: err.to_string(),
        })
    }

    fn header(&self, name: impl reqwest::header::AsHeaderName) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }

    /// Media type without parameters, lower-cased.
    pub(crate) fn content_type(&self) -> String {
        self.header(CONTENT_TYPE)
            .and_then(|v| v.split(';').next())
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
    }

    /// `max-age` of `Cache-Control`; 0 for `no-store` and when there is none.
    pub(crate) fn max_age_secs(&self) -> u32 {
        self.header(CACHE_CONTROL)
            .into_iter()
            .flat_map(|v| v.split(','))
            .find_map(|part| part.trim().strip_prefix("max-age="))
            .and_then(|secs| secs.parse().ok())
            .unwrap_or(0)
    }

    /// The error of a non-2xx answer, and whether a Candela server wrote it.
    pub(crate) fn api_error(&self) -> (ApiError, bool) {
        let retry = self
            .header(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.trim().parse().ok())
            .filter(|&secs| secs > 0);
        ApiError::from_parts(self.status.as_u16(), retry, &self.body)
    }

    /// The document has not changed (`if_none_match`).
    pub(crate) fn is_unchanged(&self) -> bool {
        self.status == StatusCode::NOT_MODIFIED
    }

    pub(crate) fn into_result(self) -> Result<Self> {
        if self.status.is_success() || self.is_unchanged() {
            Ok(self)
        } else {
            Err(Error::Api(self.api_error().0))
        }
    }
}

/// The connection pool for one server.
pub(crate) struct Http {
    client: reqwest::Client,
    /// Opens a connection for every request.
    apart: reqwest::Client,
    server: ServerUrl,
}

impl Http {
    pub(crate) fn new(server: ServerUrl, user_agent: &str) -> Result<Self> {
        let user_agent = HeaderValue::from_str(user_agent)
            .map_err(|_| Error::invalid("The app name has characters a header cannot carry"))?;
        let builder = || {
            reqwest::Client::builder()
                .user_agent(user_agent.clone())
                .connect_timeout(CONNECT_TIMEOUT)
                // Following a redirect could hand a password or a refresh token
                // (in the body of a 307) to another host.
                .redirect(reqwest::redirect::Policy::none())
                // Another crate in the build may switch compression on, and a
                // proxy that compresses changes the `ETag`s we send back.
                .no_gzip()
        };
        Ok(Self {
            client: builder().build()?,
            apart: builder().pool_max_idle_per_host(0).http1_only().build()?,
            server,
        })
    }

    pub(crate) fn server(&self) -> &ServerUrl {
        &self.server
    }

    /// Sends once. `Err` only when no whole answer arrived.
    pub(crate) async fn send(&self, req: &Request, token: Option<&Secret>) -> Result<Response> {
        Ok(deliver(self.prepare(&self.client, req, token)?).await?)
    }

    /// The request on a connection of its own, for [`deliver`]: one from the pool
    /// may have died while the computer slept, and nothing would say so.
    pub(crate) fn apart(&self, req: &Request) -> Result<reqwest::RequestBuilder> {
        self.prepare(&self.apart, req, None)
    }

    fn prepare(
        &self,
        client: &reqwest::Client,
        req: &Request,
        token: Option<&Secret>,
    ) -> Result<reqwest::RequestBuilder> {
        let path: Vec<&str> = req.path.iter().map(String::as_str).collect();
        let mut url = self.server.join(&path)?;
        if !req.query.is_empty() {
            url.query_pairs_mut().extend_pairs(&req.query);
        }
        let mut builder = client
            .request(req.method.clone(), url)
            .timeout(req.timeout)
            .header(ACCEPT, req.accept);
        if let Some((media_type, body)) = &req.body {
            builder = builder.header(CONTENT_TYPE, media_type).body(body.clone());
        }
        if let Some((name, value)) = &req.condition {
            builder = builder.header(name, value);
        }
        if let Some(token) = token {
            let mut value = HeaderValue::from_str(&format!("Bearer {}", token.expose()))
                .map_err(|_| Error::NotSignedIn)?;
            value.set_sensitive(true);
            builder = builder.header(AUTHORIZATION, value);
        }
        Ok(builder)
    }
}

/// Sends once and reads the whole answer.
pub(crate) async fn deliver(req: reqwest::RequestBuilder) -> reqwest::Result<Response> {
    let res = req.send().await?;
    let status = res.status();
    let headers = res.headers().clone();
    let body = res.bytes().await?.to_vec();
    Ok(Response {
        status,
        headers,
        body,
    })
}
