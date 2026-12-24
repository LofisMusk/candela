//! Delivery: [`Notifier::send`] sends one notification to a user over the
//! channels the caller asks for, as far as the user has them turned on.
//!
//! Every channel and every device is tried concurrently. Transient failures
//! (network errors, timeouts, `408`, `429`, `5xx`) are retried with
//! exponential backoff (honouring a short `Retry-After`); a Web Push or
//! UnifiedPush endpoint that answers `404` or `410` is gone and its
//! subscription is deleted. A per-user token bucket stops floods. Logs name
//! push services by origin only: an endpoint's path is a capability, and keys
//! and ntfy topics are secrets.

use std::{future::Future, sync::Arc, time::Duration};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64URL};
use futures_util::future::join_all;
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::sync::OnceCell;
use url::Url;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    Channel, Notification, SubscriptionKind,
    ece::{self, ReceiverKeys},
    net::{self, EndpointPolicy},
    vapid::{self, VapidError, VapidKeys},
};
use crate::{
    config::{Config, NtfyConfig},
    email::{Email, Mailer},
    market::crypto::SecretBox,
    rate_limit::{Quota, RateLimiter},
};

/// Largest ntfy message body; longer ones would become attachments.
const NTFY_MAX_MESSAGE: usize = 4000;
/// ntfy priority `high`: alerts should not wait for a batched delivery.
const NTFY_PRIORITY: u8 = 4;
/// Timeout of one ntfy request.
const NTFY_TIMEOUT: Duration = Duration::from_secs(15);

/// Tunables; [`NotifierOptions::default`] is what production uses.
#[derive(Debug, Clone, Copy)]
pub struct NotifierOptions {
    /// Attempts per target, including the first.
    pub attempts: u32,
    /// Wait before the first retry; doubles per retry.
    pub backoff_min: Duration,
    /// Longest wait between attempts (also caps `Retry-After`).
    pub backoff_max: Duration,
    /// How long a push service keeps an undelivered message (`TTL`).
    pub ttl: Duration,
    /// Notifications per user: burst and refill.
    pub rate: Quota,
}

impl Default for NotifierOptions {
    fn default() -> Self {
        Self {
            attempts: 3,
            backoff_min: Duration::from_secs(1),
            backoff_max: Duration::from_secs(10),
            ttl: Duration::from_secs(24 * 60 * 60),
            rate: Quota::new(30, Duration::from_secs(6)),
        }
    }
}

/// What happened on one channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryStatus {
    /// Every target accepted the message.
    Sent,
    /// Some targets accepted it, some failed.
    Partial,
    /// No target accepted it.
    Failed,
    /// Not attempted; see `reason`.
    Skipped,
}

/// Why a channel was skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SkipReason {
    /// The user turned the channel off.
    Disabled,
    /// The server has no ntfy server configured.
    NotConfigured,
    /// Nothing to send to: no subscription, no ntfy topic yet, no verified email.
    NoTarget,
    /// The user's notification rate limit was hit.
    RateLimited,
}

/// The result on one channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ChannelReport {
    pub channel: Channel,
    pub status: DeliveryStatus,
    /// Set when `status` is `skipped`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<SkipReason>,
    /// Targets (devices, topic, address) that accepted the message.
    pub delivered: u32,
    /// Targets that failed after retries.
    pub failed: u32,
    /// Subscriptions removed because the push service said they are gone.
    pub removed: u32,
    /// The last error, without endpoints or keys.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl ChannelReport {
    fn skipped(channel: Channel, reason: SkipReason) -> Self {
        Self {
            channel,
            status: DeliveryStatus::Skipped,
            reason: Some(reason),
            delivered: 0,
            failed: 0,
            removed: 0,
            error: None,
        }
    }

    fn tally(channel: Channel, results: &[Result<(), Failure>]) -> Self {
        let mut report = Self::skipped(channel, SkipReason::NoTarget);
        report.reason = None;
        for result in results {
            match result {
                Ok(()) => report.delivered += 1,
                Err(Failure::Gone) => report.removed += 1,
                Err(Failure::Error(err)) => {
                    report.failed += 1;
                    report.error = Some(err.clone());
                }
            }
        }
        report.status = match (report.delivered, report.failed) {
            (0, _) => DeliveryStatus::Failed,
            (_, 0) => DeliveryStatus::Sent,
            _ => DeliveryStatus::Partial,
        };
        if report.status == DeliveryStatus::Failed && report.error.is_none() {
            report.error = Some("every subscription has expired".into());
        }
        report
    }
}

/// The result of [`Notifier::send`], one entry per requested channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Report {
    pub channels: Vec<ChannelReport>,
}

impl Report {
    /// The entry for `channel`, if it was requested.
    pub fn channel(&self, channel: Channel) -> Option<&ChannelReport> {
        self.channels.iter().find(|c| c.channel == channel)
    }

    /// Whether at least one target accepted the message.
    pub fn delivered(&self) -> bool {
        self.channels.iter().any(|c| c.delivered > 0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Failure {
    /// The subscription no longer exists (404/410).
    Gone,
    Error(String),
}

/// One attempt's outcome.
enum Attempt {
    Done,
    Gone,
    Retry {
        error: String,
        after: Option<Duration>,
    },
    Fatal(String),
}

/// Sends notifications; cheap to clone.
#[derive(Clone)]
pub struct Notifier(Arc<Inner>);

struct Inner {
    db: PgPool,
    mailer: Mailer,
    /// `CANDELA_WEB_URL`: relative notification URLs are web-app routes below it.
    web_url: Url,
    ntfy: Option<NtfyConfig>,
    ntfy_client: reqwest::Client,
    push_client: reqwest::Client,
    policy: EndpointPolicy,
    vapid_env: Option<VapidKeys>,
    vapid_stored: OnceCell<VapidKeys>,
    vapid_subject: String,
    secret: SecretBox,
    limiter: RateLimiter,
    options: NotifierOptions,
}

struct Subscription {
    id: Uuid,
    kind: String,
    endpoint: String,
    p256dh: Vec<u8>,
    auth: Vec<u8>,
}

impl Notifier {
    pub fn new(
        db: PgPool,
        mailer: Mailer,
        config: &Config,
        options: NotifierOptions,
    ) -> anyhow::Result<Self> {
        let push = &config.push;
        let mut trusted_hosts = std::collections::HashSet::new();
        if let Some(ntfy) = &push.ntfy {
            for url in [&ntfy.url, &ntfy.public_url] {
                if let Some(host) = url.host_str() {
                    trusted_hosts.insert(host.to_ascii_lowercase());
                }
            }
        }
        let policy = EndpointPolicy {
            allow_private: push.allow_private_endpoints,
            trusted_hosts,
        };
        let vapid_env = match push.vapid_private_key {
            Some(key) => Some(
                VapidKeys::from_private_bytes(&key)
                    .ok_or_else(|| anyhow::anyhow!("invalid CANDELA_VAPID_PRIVATE_KEY"))?,
            ),
            None => None,
        };
        Ok(Self(Arc::new(Inner {
            db,
            mailer,
            web_url: config.web_url.clone(),
            ntfy: push.ntfy.clone(),
            ntfy_client: reqwest::Client::builder()
                .timeout(NTFY_TIMEOUT)
                .no_gzip()
                .user_agent(concat!("candela-server/", env!("CARGO_PKG_VERSION")))
                .build()?,
            push_client: policy.client()?,
            policy,
            vapid_env,
            vapid_stored: OnceCell::new(),
            vapid_subject: push.vapid_subject.clone(),
            secret: SecretBox::new(&config.secret_key),
            limiter: RateLimiter::new(),
            options,
        })))
    }

    /// Which endpoints may be registered.
    pub fn policy(&self) -> &EndpointPolicy {
        &self.0.policy
    }

    /// The ntfy server, if configured.
    pub fn ntfy(&self) -> Option<&NtfyConfig> {
        self.0.ntfy.as_ref()
    }

    /// The VAPID key pair: from the environment, else loaded from (or first
    /// generated into) the database.
    pub async fn vapid(&self) -> Result<&VapidKeys, VapidError> {
        if let Some(keys) = &self.0.vapid_env {
            return Ok(keys);
        }
        self.0
            .vapid_stored
            .get_or_try_init(|| vapid::load_or_create(&self.0.db, &self.0.secret))
            .await
    }

    /// Sends `notification` to `user` over `channels` (each at most once, in
    /// [`Channel::ALL`] order), skipping channels the user turned off. Fails
    /// only when the database cannot be read; delivery problems are in the report.
    pub async fn send(
        &self,
        user: Uuid,
        notification: &Notification,
        channels: &[Channel],
    ) -> Result<Report, sqlx::Error> {
        let requested: Vec<Channel> = Channel::ALL
            .into_iter()
            .filter(|c| channels.contains(c))
            .collect();
        if requested.is_empty() {
            return Ok(Report {
                channels: Vec::new(),
            });
        }
        if self
            .0
            .limiter
            .check("push", &user.to_string(), self.0.options.rate)
            .is_err()
        {
            tracing::warn!(%user, "notification rate limit hit, notification dropped");
            return Ok(Report {
                channels: requested
                    .into_iter()
                    .map(|c| ChannelReport::skipped(c, SkipReason::RateLimited))
                    .collect(),
            });
        }

        let Some(target) = sqlx::query!(
            r#"SELECT u.email AS "email?", u.email_verified_at IS NOT NULL AS "email_verified!",
                      s.ntfy_topic AS "ntfy_topic?",
                      COALESCE(s.ntfy_enabled, true) AS "ntfy_enabled!",
                      COALESCE(s.web_push_enabled, true) AS "web_push_enabled!",
                      COALESCE(s.unified_push_enabled, true) AS "unified_push_enabled!",
                      COALESCE(s.email_enabled, false) AS "email_enabled!"
               FROM users u LEFT JOIN notification_settings s ON s.user_id = u.id
               WHERE u.id = $1"#,
            user
        )
        .fetch_optional(&self.0.db)
        .await?
        else {
            return Ok(Report {
                channels: requested
                    .into_iter()
                    .map(|c| ChannelReport::skipped(c, SkipReason::NoTarget))
                    .collect(),
            });
        };

        let wants_push = requested
            .iter()
            .any(|c| matches!(c, Channel::WebPush | Channel::UnifiedPush));
        let subscriptions = if wants_push {
            sqlx::query_as!(
                Subscription,
                "SELECT id, kind, endpoint, p256dh, auth FROM push_subscriptions
                 WHERE user_id = $1 ORDER BY created_at",
                user
            )
            .fetch_all(&self.0.db)
            .await?
        } else {
            Vec::new()
        };

        let notification = notification.normalized();
        let reports = requested.into_iter().map(|channel| {
            let subscriptions = &subscriptions;
            let notification = &notification;
            let target = &target;
            async move {
                match channel {
                    Channel::Ntfy => {
                        if !target.ntfy_enabled {
                            ChannelReport::skipped(channel, SkipReason::Disabled)
                        } else if self.0.ntfy.is_none() {
                            ChannelReport::skipped(channel, SkipReason::NotConfigured)
                        } else if let Some(topic) = &target.ntfy_topic {
                            let result = self.send_ntfy(topic, notification).await;
                            ChannelReport::tally(channel, &[result])
                        } else {
                            ChannelReport::skipped(channel, SkipReason::NoTarget)
                        }
                    }
                    Channel::WebPush | Channel::UnifiedPush => {
                        let (enabled, kind) = if channel == Channel::WebPush {
                            (target.web_push_enabled, SubscriptionKind::WebPush)
                        } else {
                            (target.unified_push_enabled, SubscriptionKind::UnifiedPush)
                        };
                        if !enabled {
                            return ChannelReport::skipped(channel, SkipReason::Disabled);
                        }
                        let subs: Vec<&Subscription> = subscriptions
                            .iter()
                            .filter(|s| s.kind == kind.as_str())
                            .collect();
                        if subs.is_empty() {
                            return ChannelReport::skipped(channel, SkipReason::NoTarget);
                        }
                        self.send_push(channel, &subs, notification).await
                    }
                    Channel::Email => match (&target.email, target.email_verified) {
                        _ if !target.email_enabled => {
                            ChannelReport::skipped(channel, SkipReason::Disabled)
                        }
                        (Some(address), true) => {
                            let result = self.send_email(address, notification).await;
                            ChannelReport::tally(channel, &[result])
                        }
                        _ => ChannelReport::skipped(channel, SkipReason::NoTarget),
                    },
                }
            }
        });
        Ok(Report {
            channels: join_all(reports).await,
        })
    }

    /// Runs `attempt` until it succeeds, fails for good or runs out of attempts.
    async fn retry<F, Fut>(&self, mut attempt: F) -> Result<(), Failure>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Attempt>,
    {
        let opts = &self.0.options;
        let mut backoff = opts.backoff_min;
        for n in 1..=opts.attempts.max(1) {
            match attempt().await {
                Attempt::Done => return Ok(()),
                Attempt::Gone => return Err(Failure::Gone),
                Attempt::Fatal(error) => return Err(Failure::Error(error)),
                Attempt::Retry { error, after } => {
                    if n >= opts.attempts {
                        return Err(Failure::Error(error));
                    }
                    let wait = after.unwrap_or(backoff).min(opts.backoff_max);
                    tokio::time::sleep(wait).await;
                    backoff = backoff.saturating_mul(2).min(opts.backoff_max);
                }
            }
        }
        Err(Failure::Error("no attempt was made".into()))
    }

    async fn send_ntfy(&self, topic: &str, n: &Notification) -> Result<(), Failure> {
        let Some(ntfy) = &self.0.ntfy else {
            return Err(Failure::Error("ntfy is not configured".into()));
        };
        let mut message = json!({
            "topic": topic,
            "title": n.title,
            "message": truncate_bytes(&n.body, NTFY_MAX_MESSAGE),
            "priority": NTFY_PRIORITY,
        });
        if let Some(click) = self.absolute_url(n.url.as_deref()) {
            message["click"] = click.into();
        }
        let result = self
            .retry(|| {
                let mut req = self.0.ntfy_client.post(ntfy.url.clone()).json(&message);
                if let Some(token) = &ntfy.token {
                    req = req.bearer_auth(token);
                }
                async move {
                    match req.send().await {
                        Ok(res) => classify(&res, false),
                        Err(err) => request_error(&err),
                    }
                }
            })
            .await;
        if let Err(Failure::Error(err)) = &result {
            tracing::warn!(service = %net::redact(&ntfy.url), error = %err, "ntfy delivery failed");
        }
        result
    }

    async fn send_push(
        &self,
        channel: Channel,
        subs: &[&Subscription],
        n: &Notification,
    ) -> ChannelReport {
        let keys = match self.vapid().await {
            Ok(keys) => keys,
            Err(err) => {
                tracing::error!(error = %err, "VAPID keys unavailable, Web Push is disabled");
                let failure = Err(Failure::Error(
                    "push is not available on this server".into(),
                ));
                return ChannelReport::tally(channel, &vec![failure; subs.len()]);
            }
        };
        let payload = push_payload(n);
        let topic = n.tag.as_deref().map(topic_for);
        let results = join_all(
            subs.iter()
                .map(|sub| self.send_one_push(keys, sub, &payload, topic.as_deref())),
        )
        .await;

        let gone: Vec<Uuid> = subs
            .iter()
            .zip(&results)
            .filter(|(_, r)| matches!(r, Err(Failure::Gone)))
            .map(|(s, _)| s.id)
            .collect();
        let ok: Vec<Uuid> = subs
            .iter()
            .zip(&results)
            .filter(|(_, r)| r.is_ok())
            .map(|(s, _)| s.id)
            .collect();
        if !gone.is_empty()
            && let Err(err) =
                sqlx::query!("DELETE FROM push_subscriptions WHERE id = ANY($1)", &gone)
                    .execute(&self.0.db)
                    .await
        {
            tracing::error!(error = %err, "cannot delete expired push subscriptions");
        }
        if !ok.is_empty()
            && let Err(err) = sqlx::query!(
                "UPDATE push_subscriptions SET last_success_at = now() WHERE id = ANY($1)",
                &ok
            )
            .execute(&self.0.db)
            .await
        {
            tracing::warn!(error = %err, "cannot record push delivery");
        }
        ChannelReport::tally(channel, &results)
    }

    async fn send_one_push(
        &self,
        keys: &VapidKeys,
        sub: &Subscription,
        payload: &[u8],
        topic: Option<&str>,
    ) -> Result<(), Failure> {
        // Checked again on every send: the policy may have changed since registration.
        let url = self
            .0
            .policy
            .check(&sub.endpoint)
            .map_err(|e| Failure::Error(e.into()))?;
        let receiver =
            ReceiverKeys::new(&sub.p256dh, &sub.auth).map_err(|e| Failure::Error(e.to_string()))?;
        let body = ece::encrypt(&receiver, payload).map_err(|e| Failure::Error(e.to_string()))?;
        let ttl = self.0.options.ttl.as_secs().to_string();
        let result = self
            .retry(|| {
                let mut req = self
                    .0
                    .push_client
                    .post(url.clone())
                    .header("TTL", &ttl)
                    .header("Urgency", "high")
                    .header("Content-Encoding", "aes128gcm")
                    .header("Content-Type", "application/octet-stream")
                    .header(
                        "Authorization",
                        keys.authorization(&url, &self.0.vapid_subject, unix_now()),
                    )
                    .body(body.clone());
                if let Some(topic) = topic {
                    req = req.header("Topic", topic);
                }
                async move {
                    match req.send().await {
                        Ok(res) => classify(&res, true),
                        Err(err) => request_error(&err),
                    }
                }
            })
            .await;
        match &result {
            Err(Failure::Error(err)) => tracing::warn!(
                kind = %sub.kind, service = %net::redact(&url), error = %err,
                "push delivery failed"
            ),
            Err(Failure::Gone) => tracing::info!(
                kind = %sub.kind, service = %net::redact(&url),
                "push subscription expired, removed"
            ),
            Ok(()) => {}
        }
        result
    }

    async fn send_email(&self, address: &str, n: &Notification) -> Result<(), Failure> {
        let mut body = n.body.clone();
        if let Some(url) = self.absolute_url(n.url.as_deref()) {
            body.push_str("\n\n");
            body.push_str(&url);
        }
        body.push_str(
            "\n\n--\nYou get this email because email notifications are turned on in Candela (Settings, Notifications).\n",
        );
        let email = Email {
            to: address.to_owned(),
            subject: n.title.clone(),
            body,
        };
        let result = self
            .retry(|| {
                let email = &email;
                async move {
                    match self.0.mailer.send(email).await {
                        Ok(()) => Attempt::Done,
                        Err(err) => Attempt::Retry {
                            error: format!("{err:#}"),
                            after: None,
                        },
                    }
                }
            })
            .await;
        if let Err(Failure::Error(err)) = &result {
            tracing::warn!(error = %err, "email notification failed");
        }
        result
    }

    /// `url` as an absolute URL: relative paths are web-app routes below
    /// `CANDELA_WEB_URL` ([`crate::config::web_link`]).
    fn absolute_url(&self, url: Option<&str>) -> Option<String> {
        let url = url?;
        let parsed = match Url::parse(url) {
            Ok(u) => u,
            Err(url::ParseError::RelativeUrlWithoutBase) => {
                Url::parse(&crate::config::web_link(&self.0.web_url, url)).ok()?
            }
            Err(_) => return None,
        };
        matches!(parsed.scheme(), "http" | "https").then(|| parsed.to_string())
    }
}

/// Maps a push service or ntfy response to an attempt outcome.
fn classify(res: &reqwest::Response, push_endpoint: bool) -> Attempt {
    let status = res.status();
    if status.is_success() {
        return Attempt::Done;
    }
    let code = status.as_u16();
    if push_endpoint && matches!(code, 404 | 410) {
        return Attempt::Gone;
    }
    let error = format!("the service answered {code}");
    if matches!(code, 408 | 429) || status.is_server_error() {
        let after = res
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(Duration::from_secs);
        Attempt::Retry { error, after }
    } else {
        Attempt::Fatal(error)
    }
}

/// A request that got no response: always worth retrying. The message never
/// contains the URL.
fn request_error(err: &reqwest::Error) -> Attempt {
    let error = if err.is_timeout() {
        "the request timed out"
    } else if err.is_connect() {
        "cannot connect to the service"
    } else {
        "the request failed"
    };
    Attempt::Retry {
        error: error.into(),
        after: None,
    }
}

/// The JSON a Web Push / UnifiedPush message carries, cut to fit one record.
pub fn push_payload(n: &Notification) -> Vec<u8> {
    let mut n = n.clone();
    loop {
        let mut value = json!({ "title": n.title, "body": n.body });
        if let Some(url) = &n.url {
            value["url"] = url.clone().into();
        }
        if let Some(tag) = &n.tag {
            value["tag"] = tag.clone().into();
        }
        let bytes = value.to_string().into_bytes();
        let excess = bytes.len().saturating_sub(ece::MAX_PLAINTEXT);
        if excess == 0 {
            return bytes;
        }
        // Each removed byte of text shortens the JSON by at least one byte.
        if !n.body.is_empty() {
            n.body = cut_bytes(&n.body, excess);
        } else if !n.title.is_empty() {
            n.title = cut_bytes(&n.title, excess);
        } else {
            n.url = None;
            n.tag = None;
        }
    }
}

/// `s` at least `remove` bytes shorter, ending in "…" when anything is left.
fn cut_bytes(s: &str, remove: usize) -> String {
    let keep = s.len().saturating_sub(remove + '…'.len_utf8());
    if keep == 0 {
        return String::new();
    }
    let mut out = truncate_bytes(s, keep).to_owned();
    out.push('…');
    out
}

/// `s` cut to at most `max` bytes on a character boundary.
fn truncate_bytes(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// RFC 8030 `Topic` for a notification tag: a newer message with the same
/// topic replaces an undelivered older one. At most 32 base64url characters.
fn topic_for(tag: &str) -> String {
    let digest = Sha256::digest(tag.as_bytes());
    B64URL.encode(&digest[..24])
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn payload_fits_one_record() {
        let n = Notification {
            title: "BTCUSDT crossed 100 000".into(),
            body: "€".repeat(5000),
            url: Some("/chart?symbol=BINANCE:BTCUSDT".into()),
            tag: Some("alert-1".into()),
        };
        let payload = push_payload(&n);
        assert!(payload.len() <= ece::MAX_PLAINTEXT, "{}", payload.len());
        let value: serde_json::Value = serde_json::from_slice(&payload).unwrap();
        assert_eq!(value["title"], "BTCUSDT crossed 100 000");
        let body = value["body"].as_str().unwrap();
        assert!(body.ends_with('…'));
        assert!(body.len() > 3500, "cut too much: {}", body.len());
        assert_eq!(value["tag"], "alert-1");

        let short = push_payload(&Notification {
            title: "t".into(),
            body: "b".into(),
            url: None,
            tag: None,
        });
        assert_eq!(short, br#"{"body":"b","title":"t"}"#);
    }

    #[test]
    fn topics_are_short_and_url_safe() {
        let t = topic_for("alert:7f6c2c1e-1f5a-4bfe-9a35-0c1b5f9e2f10");
        assert_eq!(t.len(), 32);
        assert!(
            t.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
        assert_eq!(t, topic_for("alert:7f6c2c1e-1f5a-4bfe-9a35-0c1b5f9e2f10"));
    }

    #[test]
    fn truncates_on_char_boundaries() {
        assert_eq!(truncate_bytes("aé", 2), "a");
        assert_eq!(truncate_bytes("abc", 5), "abc");
        assert_eq!(cut_bytes("abcdefgh", 2), "abc…");
        assert_eq!(cut_bytes("ab", 5), "");
    }

    #[test]
    fn tally_statuses() {
        let ok: Result<(), Failure> = Ok(());
        let err = Err(Failure::Error("boom".into()));
        let gone = Err(Failure::Gone);
        let r = ChannelReport::tally(Channel::WebPush, &[ok.clone(), gone.clone()]);
        assert_eq!(
            (r.status, r.delivered, r.removed),
            (DeliveryStatus::Sent, 1, 1)
        );
        let r = ChannelReport::tally(Channel::WebPush, &[ok, err.clone()]);
        assert_eq!(r.status, DeliveryStatus::Partial);
        let r = ChannelReport::tally(Channel::WebPush, &[err]);
        assert_eq!(
            (r.status, r.error.as_deref()),
            (DeliveryStatus::Failed, Some("boom"))
        );
        let r = ChannelReport::tally(Channel::WebPush, &[gone]);
        assert_eq!(r.status, DeliveryStatus::Failed);
        assert_eq!(r.removed, 1);
    }
}
