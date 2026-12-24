//! Client-side rate limiting: a token bucket plus retry backoff.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio::sync::Mutex;
use tokio::time::Instant;

/// Token bucket parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RateLimit {
    /// Maximum burst size (tokens).
    pub burst: f64,
    /// Refill rate in tokens per second.
    pub per_second: f64,
}

/// An async token bucket. Each request costs a number of tokens (its
/// "weight"); callers wait until enough tokens have refilled.
#[derive(Debug)]
pub struct TokenBucket {
    limit: RateLimit,
    state: Mutex<BucketState>,
    /// Callers waiting that do not yield ([`TokenBucket::acquire_by`]).
    urgent: AtomicUsize,
}

#[derive(Debug)]
struct BucketState {
    tokens: f64,
    refilled_at: Instant,
    /// Set after an HTTP 429: nobody may send before this instant.
    blocked_until: Option<Instant>,
}

impl TokenBucket {
    /// Creates a full bucket.
    pub fn new(limit: RateLimit) -> Self {
        Self {
            limit,
            state: Mutex::new(BucketState {
                tokens: limit.burst,
                refilled_at: Instant::now(),
                blocked_until: None,
            }),
            urgent: AtomicUsize::new(0),
        }
    }

    /// Waits until `weight` tokens are available and takes them. Weights
    /// larger than the burst size are clamped to it.
    pub async fn acquire(&self, weight: f64) {
        self.wait(weight, None, false).await;
    }

    /// Like [`TokenBucket::acquire`], but `false` as soon as it is clear that
    /// the tokens will not be there by `deadline`. A caller that `yields`
    /// leaves the tokens to those that do not.
    pub(crate) async fn acquire_by(&self, weight: f64, deadline: Instant, yields: bool) -> bool {
        self.wait(weight, Some(deadline), yields).await
    }

    async fn wait(&self, weight: f64, deadline: Option<Instant>, yields: bool) -> bool {
        let weight = weight.clamp(0.0, self.limit.burst);
        let mut queued = None;
        loop {
            let wait = {
                let mut s = self.state.lock().await;
                let now = Instant::now();
                match s.blocked_until {
                    Some(until) if until > now => until - now,
                    _ => {
                        s.blocked_until = None;
                        let elapsed = (now - s.refilled_at).as_secs_f64();
                        s.tokens =
                            (s.tokens + elapsed * self.limit.per_second).min(self.limit.burst);
                        s.refilled_at = now;
                        let missing = if s.tokens < weight {
                            weight - s.tokens
                        } else if yields && self.urgent.load(Ordering::Relaxed) > 0 {
                            1.0
                        } else {
                            s.tokens -= weight;
                            return true;
                        };
                        Duration::from_secs_f64(missing / self.limit.per_second)
                    }
                }
            };
            if deadline.is_some_and(|d| Instant::now() + wait > d) {
                return false;
            }
            if !yields && queued.is_none() {
                queued = Some(Queued::new(&self.urgent));
            }
            tokio::time::sleep(wait).await;
        }
    }

    /// Blocks every caller for `pause` (used when the provider says 429) and
    /// empties the bucket.
    pub async fn pause(&self, pause: Duration) {
        let mut s = self.state.lock().await;
        let until = Instant::now() + pause;
        let until = s.blocked_until.map_or(until, |u| u.max(until));
        s.blocked_until = Some(until);
        // Start refilling from empty only once the pause is over.
        s.tokens = 0.0;
        s.refilled_at = until;
    }
}

/// Counts a waiting caller until it is served or gives up.
struct Queued<'a>(&'a AtomicUsize);

impl<'a> Queued<'a> {
    fn new(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::Relaxed);
        Self(count)
    }
}

impl Drop for Queued<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Exponential backoff for HTTP 429 and 5xx responses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Retries after the first attempt.
    pub max_retries: u32,
    /// Delay before the first retry; doubles each time.
    pub base_delay: Duration,
    /// Upper bound for one delay (also caps `Retry-After`).
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 4,
            base_delay: Duration::from_millis(500),
            max_delay: Duration::from_secs(30),
        }
    }
}

impl RetryPolicy {
    /// Delay before retry number `attempt` (0-based).
    pub fn delay(&self, attempt: u32) -> Duration {
        let factor = 2u32.saturating_pow(attempt.min(16));
        self.base_delay.saturating_mul(factor).min(self.max_delay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn bucket_allows_burst_then_throttles() {
        let bucket = TokenBucket::new(RateLimit {
            burst: 2.0,
            per_second: 4.0,
        });
        let start = Instant::now();
        bucket.acquire(1.0).await;
        bucket.acquire(1.0).await;
        assert_eq!(Instant::now() - start, Duration::ZERO);
        bucket.acquire(1.0).await;
        assert_eq!(Instant::now() - start, Duration::from_millis(250));
        bucket.acquire(2.0).await;
        assert_eq!(Instant::now() - start, Duration::from_millis(750));
    }

    #[tokio::test(start_paused = true)]
    async fn pause_blocks_everyone() {
        let bucket = TokenBucket::new(RateLimit {
            burst: 10.0,
            per_second: 10.0,
        });
        let start = Instant::now();
        bucket.pause(Duration::from_secs(3)).await;
        bucket.acquire(1.0).await;
        assert_eq!(Instant::now() - start, Duration::from_millis(3_100));
    }

    #[tokio::test(start_paused = true)]
    async fn a_deadline_is_refused_as_soon_as_it_cannot_be_met() {
        let bucket = TokenBucket::new(RateLimit {
            burst: 2.0,
            per_second: 1.0,
        });
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        assert!(bucket.acquire_by(2.0, at(0), false).await);
        assert!(!bucket.acquire_by(2.0, at(1), false).await);
        assert_eq!(start.elapsed(), Duration::ZERO);
        assert!(bucket.acquire_by(2.0, at(3), false).await);
        assert_eq!(start.elapsed(), Duration::from_secs(2));
        bucket.pause(Duration::from_secs(30)).await;
        assert!(!bucket.acquire_by(1.0, at(20), false).await);
        assert_eq!(start.elapsed(), Duration::from_secs(2));
    }

    #[tokio::test(start_paused = true)]
    async fn patient_callers_let_the_others_go_first() {
        let bucket = TokenBucket::new(RateLimit {
            burst: 1.0,
            per_second: 1.0,
        });
        bucket.acquire(1.0).await;
        let start = Instant::now();
        let deadline = start + Duration::from_secs(60);
        let order = std::sync::Mutex::new(Vec::new());
        let call = |name, yields| {
            let (bucket, order) = (&bucket, &order);
            async move {
                assert!(bucket.acquire_by(1.0, deadline, yields).await);
                order.lock().unwrap().push(name);
            }
        };
        futures_util::join!(
            call("poll", true),
            call("chart", false),
            call("search", false)
        );
        let order = order.into_inner().unwrap();
        assert_eq!(order[2], "poll", "{order:?}");
        assert_eq!(bucket.urgent.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn backoff_doubles_and_caps() {
        let p = RetryPolicy::default();
        assert_eq!(p.delay(0), Duration::from_millis(500));
        assert_eq!(p.delay(3), Duration::from_secs(4));
        assert_eq!(p.delay(10), Duration::from_secs(30));
        assert_eq!(p.delay(u32::MAX), Duration::from_secs(30));
    }
}
