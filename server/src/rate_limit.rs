//! In-memory token-bucket rate limiting for the auth endpoints.
//!
//! Buckets are keyed by `(scope, key)`, where the key is a client IP or a
//! normalised account identifier. State lives in this process only, which fits
//! the single-instance self-hosted deployment.

use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::{extract::ConnectInfo, http::HeaderMap};

use crate::error::ApiError;

/// Above this many tracked buckets, idle (full) buckets are dropped.
const PRUNE_THRESHOLD: usize = 10_000;

/// Bucket size and refill speed.
#[derive(Debug, Clone, Copy)]
pub struct Quota {
    /// Requests allowed in a burst.
    pub burst: u32,
    /// Time to regain one request.
    pub per: Duration,
}

impl Quota {
    pub const fn new(burst: u32, per: Duration) -> Self {
        Self { burst, per }
    }
}

/// Quotas for each auth scope. [`AuthQuotas::default`] is what production uses.
#[derive(Debug, Clone, Copy)]
pub struct AuthQuotas {
    /// Login attempts per client IP.
    pub login_ip: Quota,
    /// Login attempts per account identifier (slows down distributed guessing).
    pub login_account: Quota,
    /// Registrations per client IP.
    pub register_ip: Quota,
    /// Verification / reset emails per client IP.
    pub email_ip: Quota,
    /// Verification / reset emails per target address.
    pub email_account: Quota,
    /// Token endpoints (refresh, verify, reset, logout) per client IP.
    pub token_ip: Quota,
}

impl Default for AuthQuotas {
    fn default() -> Self {
        Self {
            login_ip: Quota::new(10, Duration::from_secs(6)),
            login_account: Quota::new(5, Duration::from_secs(60)),
            register_ip: Quota::new(5, Duration::from_secs(120)),
            email_ip: Quota::new(5, Duration::from_secs(60)),
            email_account: Quota::new(3, Duration::from_secs(300)),
            token_ip: Quota::new(30, Duration::from_secs(2)),
        }
    }
}

impl AuthQuotas {
    /// Effectively unlimited; for tests that do not exercise rate limiting.
    pub fn unlimited() -> Self {
        let q = Quota::new(u32::MAX, Duration::from_millis(1));
        Self {
            login_ip: q,
            login_account: q,
            register_ip: q,
            email_ip: q,
            email_account: q,
            token_ip: q,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Bucket {
    tokens: f64,
    updated: Instant,
    /// Idle time after which the bucket is full again (and can be forgotten).
    full_after: Duration,
}

#[derive(Debug, Default)]
pub struct RateLimiter {
    buckets: Mutex<HashMap<(&'static str, String), Bucket>>,
}

impl RateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes one token from the `(scope, key)` bucket or fails with `429`.
    pub fn check(&self, scope: &'static str, key: &str, quota: Quota) -> Result<(), ApiError> {
        self.check_at(scope, key, quota, Instant::now())
    }

    fn check_at(
        &self,
        scope: &'static str,
        key: &str,
        quota: Quota,
        now: Instant,
    ) -> Result<(), ApiError> {
        let burst = f64::from(quota.burst);
        let per = quota.per.as_secs_f64().max(f64::EPSILON);
        let mut buckets = self
            .buckets
            .lock()
            .map_err(|_| ApiError::internal(anyhow::anyhow!("rate limiter lock poisoned")))?;

        if buckets.len() > PRUNE_THRESHOLD {
            // A bucket idle for longer than a full refill is indistinguishable from a new one.
            buckets.retain(|_, b| now.duration_since(b.updated) < b.full_after);
        }

        let bucket = buckets.entry((scope, key.to_owned())).or_insert(Bucket {
            tokens: burst,
            updated: now,
            full_after: quota.per.saturating_mul(quota.burst),
        });
        let elapsed = now.duration_since(bucket.updated).as_secs_f64();
        bucket.tokens = (bucket.tokens + elapsed / per).min(burst);
        bucket.updated = now;

        if bucket.tokens >= 1.0 {
            bucket.tokens -= 1.0;
            Ok(())
        } else {
            let wait = ((1.0 - bucket.tokens) * per).ceil();
            // `wait` is a small positive number of seconds; the cast cannot truncate meaningfully.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let retry_after_secs = (wait as u64).max(1);
            Err(ApiError::RateLimited { retry_after_secs })
        }
    }
}

/// The client IP used as rate-limit key.
///
/// With `trust_proxy`, the right-most `X-Forwarded-For` entry is used: that is the
/// address the closest (trusted) reverse proxy saw. Otherwise the TCP peer address.
pub fn client_ip(
    headers: &HeaderMap,
    connect_info: Option<&ConnectInfo<SocketAddr>>,
    trust_proxy: bool,
) -> String {
    if trust_proxy
        && let Some(ip) = headers
            .get_all("x-forwarded-for")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .filter_map(|s| s.trim().parse::<IpAddr>().ok())
            .next_back()
    {
        return ip.to_string();
    }
    connect_info.map_or_else(|| "unknown".to_owned(), |ci| ci.0.ip().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bucket_allows_burst_then_refills() {
        let rl = RateLimiter::new();
        let q = Quota::new(2, Duration::from_secs(10));
        let t0 = Instant::now();
        assert!(rl.check_at("s", "k", q, t0).is_ok());
        assert!(rl.check_at("s", "k", q, t0).is_ok());
        match rl.check_at("s", "k", q, t0) {
            Err(ApiError::RateLimited { retry_after_secs }) => assert_eq!(retry_after_secs, 10),
            other => panic!("expected rate limit, got {other:?}"),
        }
        // Other keys and scopes are independent.
        assert!(rl.check_at("s", "other", q, t0).is_ok());
        assert!(rl.check_at("t", "k", q, t0).is_ok());
        // One token back after `per`.
        let t1 = t0 + Duration::from_secs(10);
        assert!(rl.check_at("s", "k", q, t1).is_ok());
        assert!(rl.check_at("s", "k", q, t1).is_err());
    }

    #[test]
    fn client_ip_respects_trust_proxy() {
        let mut headers = HeaderMap::new();
        headers.append(
            "x-forwarded-for",
            "203.0.113.9, 198.51.100.7".parse().unwrap(),
        );
        let peer = ConnectInfo(SocketAddr::from(([172, 18, 0, 1], 5000)));
        assert_eq!(client_ip(&headers, Some(&peer), true), "198.51.100.7");
        assert_eq!(client_ip(&headers, Some(&peer), false), "172.18.0.1");
        assert_eq!(client_ip(&HeaderMap::new(), None, true), "unknown");
    }
}
