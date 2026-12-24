//! Rate-limited JSON-over-HTTP client shared by the adapters.
//!
//! Every call has a [`Patience`]: how long its caller may wait for the
//! provider. A call for a person ([`INTERACTIVE`]) ends within about ten
//! seconds when the provider does not answer; work nobody waits for
//! ([`BACKGROUND`]) gets longer and lets the others go first.

use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{HeaderMap, RETRY_AFTER};
use reqwest::{Response, StatusCode, Url};
use serde::de::DeserializeOwned;
use tokio::time::{Instant, timeout_at};

use crate::health::Health;
use crate::{Error, RateLimit, Result, RetryPolicy, TokenBucket};

/// Default `User-Agent` for provider requests.
pub(crate) const USER_AGENT: &str = concat!("candela/", env!("CARGO_PKG_VERSION"));

/// Name lookup, TCP and TLS. Long enough for one lost packet (repeated after a
/// second); a second attempt follows on a new connection.
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// Attempts to connect in one call.
const CONNECT_ATTEMPTS: u32 = 2;
/// Silence shorter than this says nothing about the host (the caller's time
/// was nearly used up when the request went out).
const TELLING_SILENCE: Duration = Duration::from_secs(5);
/// Largest answer read, after decompression. Binance's symbol list is the
/// biggest with 18 MB.
const MAX_BODY: usize = 64 * 1024 * 1024;
/// Larger answers are decoded on a thread for blocking work.
const DECODE_INLINE: usize = 256 * 1024;

/// How long a call may take.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Patience {
    /// Until an answer begins: waiting for the token bucket, every attempt and
    /// the pauses between them.
    pub(crate) answer: Duration,
    /// Longest wait of a single attempt for the beginning of its answer.
    pub(crate) silence: Duration,
    /// Longest gap while the body arrives. A slow answer may take long, a
    /// dead one may not.
    pub(crate) stall: Duration,
    /// The whole body.
    pub(crate) body: Duration,
    /// Leaves the next tokens to callers that are not patient.
    pub(crate) yields: bool,
}

/// Somebody waits for the answer.
pub(crate) const INTERACTIVE: Patience = Patience {
    answer: Duration::from_secs(9),
    silence: Duration::from_secs(9),
    stall: Duration::from_secs(5),
    body: Duration::from_secs(30),
    yields: false,
};

/// Symbol lists and polling.
pub(crate) const BACKGROUND: Patience = Patience {
    answer: Duration::from_secs(60),
    silence: Duration::from_secs(20),
    stall: Duration::from_secs(10),
    body: Duration::from_secs(120),
    yields: true,
};

/// A GET-only HTTP client with a token bucket, retry/backoff and a memory for
/// hosts that do not answer.
#[derive(Debug, Clone)]
pub(crate) struct Http {
    client: reqwest::Client,
    bucket: Arc<TokenBucket>,
    health: Arc<Health>,
    retry: RetryPolicy,
}

impl Http {
    pub(crate) fn new(limit: RateLimit, retry: RetryPolicy, user_agent: &str) -> Self {
        let client = reqwest::Client::builder()
            .user_agent(user_agent)
            .connect_timeout(CONNECT_TIMEOUT)
            .gzip(true)
            .build()
            // Building only fails if the TLS backend cannot initialise, which
            // would make the whole crate useless; fall back to the default.
            .unwrap_or_default();
        Self {
            client,
            bucket: Arc::new(TokenBucket::new(limit)),
            health: Arc::new(Health::default()),
            retry,
        }
    }

    /// GETs `url` and decodes a JSON body. `weight` is the request's cost in
    /// bucket tokens. Retries 429/418 and 5xx with backoff, honouring
    /// `Retry-After`, and a failed connection once, as long as `patience`
    /// allows. Other non-success statuses become errors.
    pub(crate) async fn get_json<T: DeserializeOwned + Send + 'static>(
        &self,
        url: &str,
        query: &[(&str, String)],
        headers: HeaderMap,
        weight: f64,
        patience: Patience,
    ) -> Result<T> {
        let host = host_of(url);
        let deadline = Instant::now() + patience.answer;
        let mut attempt = 0;
        let mut connects = 0;
        loop {
            // Before waiting for tokens: a paused host must not cost any time.
            self.health.check(&host)?;
            if !self
                .bucket
                .acquire_by(weight, deadline, patience.yields)
                .await
            {
                return Err(Error::RateLimited);
            }
            let permit = self.health.admit(&host)?;
            let request = self.client.get(url).query(query).headers(headers.clone());
            let sent = Instant::now();
            let resp = match timeout_at(deadline.min(sent + patience.silence), request.send()).await
            {
                Ok(Ok(resp)) => {
                    permit.answered();
                    resp
                }
                Ok(Err(e)) if e.is_connect() || e.is_timeout() => {
                    permit.silent();
                    connects += 1;
                    let delay = self.retry.delay(0);
                    if connects < CONNECT_ATTEMPTS
                        && self.retry.max_retries > 0
                        && Instant::now() + delay < deadline
                    {
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    return Err(Error::Transport(format!("cannot connect to {host}")));
                }
                Ok(Err(e)) => return Err(e.into()),
                Err(_) => {
                    let waited = sent.elapsed();
                    if waited >= TELLING_SILENCE {
                        permit.silent();
                    }
                    return Err(Error::Transport(format!(
                        "no answer from {host} within {} s",
                        waited.as_secs_f64().round()
                    )));
                }
            };
            let status = resp.status();
            if status.is_success() {
                return decode(read(resp, &host, patience, MAX_BODY).await?).await;
            }
            let throttled = status == StatusCode::TOO_MANY_REQUESTS || status.as_u16() == 418;
            let retry = attempt < self.retry.max_retries;
            let delay = retry_after(resp.headers())
                .unwrap_or_else(|| self.retry.delay(attempt))
                .min(self.retry.max_delay);
            if throttled {
                tracing::warn!(status = status.as_u16(), ?delay, "provider throttled us");
                self.bucket.pause(delay).await;
                if !retry {
                    return Err(Error::RateLimited);
                }
                // The bucket refuses at once if the pause outlasts our time.
                attempt += 1;
                continue;
            }
            if status.is_server_error() && retry && Instant::now() + delay < deadline {
                tokio::time::sleep(delay).await;
                attempt += 1;
                continue;
            }
            if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
                return Err(Error::Unauthorized);
            }
            let body = read(resp, &host, patience, MAX_BODY)
                .await
                .unwrap_or_default();
            return Err(Error::Http {
                status: status.as_u16(),
                message: String::from_utf8_lossy(&body).chars().take(300).collect(),
            });
        }
    }
}

/// `host` or `host:port`, for errors and [`Health`]. Never the path or query.
fn host_of(url: &str) -> String {
    let url = Url::parse(url).ok();
    let host = url.as_ref().and_then(Url::host_str).unwrap_or("provider");
    match url.as_ref().and_then(Url::port) {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    }
}

/// The decompressed body, of at most `limit` bytes, counted as it arrives.
async fn read(mut resp: Response, host: &str, patience: Patience, limit: usize) -> Result<Vec<u8>> {
    let end = Instant::now() + patience.body;
    let mut body = Vec::new();
    loop {
        let until = end.min(Instant::now() + patience.stall);
        let Ok(chunk) = timeout_at(until, resp.chunk()).await else {
            return Err(Error::Transport(format!(
                "the answer from {host} stopped arriving"
            )));
        };
        let Some(chunk) = chunk? else {
            return Ok(body);
        };
        if body.len() + chunk.len() > limit {
            return Err(Error::Parse(format!(
                "the answer from {host} is larger than {limit} bytes"
            )));
        }
        body.extend_from_slice(&chunk);
    }
}

async fn decode<T: DeserializeOwned + Send + 'static>(body: Vec<u8>) -> Result<T> {
    if body.len() <= DECODE_INLINE {
        return Ok(serde_json::from_slice(&body)?);
    }
    tokio::task::spawn_blocking(move || Ok(serde_json::from_slice(&body)?))
        .await
        .map_err(|_| Error::Parse("decoding the answer stopped".into()))?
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

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use serde_json::Value;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    fn http(retry: RetryPolicy) -> Http {
        let limit = RateLimit {
            burst: 10.0,
            per_second: 10.0,
        };
        Http::new(limit, retry, USER_AGENT)
    }

    async fn get(http: &Http, url: &str, patience: Patience) -> Result<Value> {
        http.get_json(url, &[], HeaderMap::new(), 1.0, patience)
            .await
    }

    /// Sends `answer` to every request (nothing if empty) and keeps the
    /// connections open. Returns the URL and the number of requests so far.
    async fn server(answer: impl Into<Vec<u8>>) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        let answer: Arc<[u8]> = answer.into().into();
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let (seen, answer) = (seen.clone(), answer.clone());
                tokio::spawn(async move {
                    let mut buf = [0; 4096];
                    while socket.read(&mut buf).await.is_ok_and(|n| n > 0) {
                        seen.fetch_add(1, Ordering::SeqCst);
                        let _ = socket.write_all(&answer).await;
                    }
                });
            }
        });
        (url, count)
    }

    /// A port nobody listens on.
    async fn closed_port() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        format!("http://{}/", listener.local_addr().unwrap())
    }

    #[test]
    fn hosts() {
        assert_eq!(
            host_of("https://api.binance.com/api/v3/klines?symbol=X"),
            "api.binance.com"
        );
        assert_eq!(host_of("http://127.0.0.1:81/x"), "127.0.0.1:81");
        assert_eq!(host_of("nonsense"), "provider");
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_host_costs_one_budget_then_nothing() {
        let http = http(RetryPolicy::default());
        let (url, count) = server("").await;
        for _ in 0..2 {
            let start = Instant::now();
            let err = get(&http, &url, INTERACTIVE).await.unwrap_err();
            assert!(
                matches!(&err, Error::Transport(m) if m.contains("within 9 s")),
                "{err}"
            );
            assert_eq!(start.elapsed().as_secs(), 9);
        }
        // Twice in a row: the third caller is told at once.
        let start = Instant::now();
        assert!(matches!(
            get(&http, &url, INTERACTIVE).await,
            Err(Error::Transport(_))
        ));
        assert_eq!(start.elapsed(), Duration::ZERO);
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_refused_connection_is_tried_twice() {
        let http = http(RetryPolicy::default());
        let url = closed_port().await;
        let start = Instant::now();
        let err = get(&http, &url, INTERACTIVE).await.unwrap_err();
        assert!(
            matches!(&err, Error::Transport(m) if m.starts_with("cannot connect to 127.0.0.1:")),
            "{err}"
        );
        // One pause between the two attempts.
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(500) && took < Duration::from_millis(600));
        let start = Instant::now();
        let err = get(&http, &url, INTERACTIVE).await.unwrap_err();
        assert!(err.to_string().contains("asked again shortly"), "{err}");
        assert_eq!(start.elapsed(), Duration::ZERO);
    }

    #[tokio::test(start_paused = true)]
    async fn a_caller_that_gives_up_is_no_failure() {
        let http = http(RetryPolicy::default());
        let (url, _) = server("").await;
        for _ in 0..5 {
            let gave_up =
                tokio::time::timeout(Duration::from_secs(8), get(&http, &url, INTERACTIVE)).await;
            assert!(gave_up.is_err());
        }
        assert!(http.health.check(&host_of(&url)).is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn little_time_left_says_nothing_about_the_host() {
        let http = http(RetryPolicy::default());
        let (url, _) = server("").await;
        for _ in 0..3 {
            http.bucket.pause(Duration::from_secs(6)).await;
            let start = Instant::now();
            assert!(get(&http, &url, INTERACTIVE).await.is_err());
            assert_eq!(start.elapsed().as_secs(), 9);
        }
        assert!(http.health.check(&host_of(&url)).is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn a_long_pause_of_the_bucket_is_not_waited_for() {
        let http = http(RetryPolicy::default());
        let (url, count) = server("").await;
        http.bucket.pause(Duration::from_secs(20)).await;
        let start = Instant::now();
        assert!(matches!(
            get(&http, &url, INTERACTIVE).await,
            Err(Error::RateLimited)
        ));
        assert_eq!(start.elapsed(), Duration::ZERO);
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_long_retry_after_ends_the_call() {
        let http = http(RetryPolicy::default());
        let (url, count) =
            server("HTTP/1.1 429 Slow\r\nretry-after: 20\r\ncontent-length: 0\r\n\r\n").await;
        let start = Instant::now();
        for _ in 0..3 {
            assert!(matches!(
                get(&http, &url, INTERACTIVE).await,
                Err(Error::RateLimited)
            ));
        }
        assert_eq!(start.elapsed(), Duration::ZERO);
        // The others did not ask the provider again.
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn server_errors_stay_within_the_budget_and_count_as_answers() {
        let retry = RetryPolicy {
            max_retries: 10,
            ..RetryPolicy::default()
        };
        let http = http(retry);
        let (url, _) = server("HTTP/1.1 503 Busy\r\ncontent-length: 4\r\n\r\nbusy").await;
        let start = Instant::now();
        for _ in 0..3 {
            let err = get(&http, &url, INTERACTIVE).await.unwrap_err();
            assert!(
                matches!(&err, Error::Http { status: 503, message } if message == "busy"),
                "{err}"
            );
        }
        // 0.5 + 1 + 2 + 4 s of backoff each; another 8 s would not fit.
        assert_eq!(start.elapsed().as_secs(), 22);
        assert!(http.health.check(&host_of(&url)).is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn a_body_that_stops_arriving_is_given_up() {
        let http = http(RetryPolicy::default());
        let (url, _) = server("HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\n[1,").await;
        let start = Instant::now();
        let err = get(&http, &url, INTERACTIVE).await.unwrap_err();
        assert!(err.to_string().contains("stopped arriving"), "{err}");
        assert_eq!(start.elapsed().as_secs(), 5);
    }

    /// `[`, 2000 spaces and `]`.
    const GZIPPED: &[u8] = b"\x1f\x8b\x08\x00\x00\x00\x00\x00\x02\xff\x8b\x56\x18\x05\xa3\x60\
        \x14\x8c\x82\x51\x30\x0a\x46\xc1\x90\x07\xb1\x00\x2f\x5b\xf9\x28\xd2\x07\x00\x00";

    #[tokio::test]
    async fn compressed_answers_are_read_and_measured_unpacked() {
        let head = format!(
            "HTTP/1.1 200 OK\r\ncontent-encoding: gzip\r\ncontent-length: {}\r\n\r\n",
            GZIPPED.len()
        );
        let (url, _) = server([head.as_bytes(), GZIPPED].concat()).await;
        let http = http(RetryPolicy::default());
        let body = get(&http, &url, INTERACTIVE).await.unwrap();
        assert_eq!(body, serde_json::json!([]));

        let read_at_most = async |limit| {
            let resp = http.client.get(&url).send().await.unwrap();
            read(resp, "host", INTERACTIVE, limit).await
        };
        assert_eq!(read_at_most(2002).await.unwrap().len(), 2002);
        let err = read_at_most(2001).await.unwrap_err();
        assert!(err.to_string().contains("larger than 2001"), "{err}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_body_is_read_to_the_end() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0; 4096];
            let _ = socket.read(&mut buf).await;
            // Eight seconds of thinking, then five parts, four seconds apart.
            tokio::time::sleep(Duration::from_secs(8)).await;
            let head = "HTTP/1.1 200 OK\r\ncontent-length: 6\r\n\r\n[";
            socket.write_all(head.as_bytes()).await.unwrap();
            for part in ["1", "2", "3", "4", "]"] {
                tokio::time::sleep(Duration::from_secs(4)).await;
                socket.write_all(part.as_bytes()).await.unwrap();
            }
            std::future::pending::<()>().await;
        });
        let http = http(RetryPolicy::default());
        let start = Instant::now();
        let body = get(&http, &url, INTERACTIVE).await.unwrap();
        assert_eq!(body, serde_json::json!([1234]));
        assert_eq!(start.elapsed().as_secs(), 28);
    }
}
