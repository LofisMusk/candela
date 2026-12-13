//! Push notifications: per-user channels and the delivery service.
//!
//! Channels:
//! - **ntfy**: the server publishes to a per-user secret topic on the
//!   configured ntfy server (`CANDELA_NTFY_URL`); users subscribe to it in the
//!   ntfy app (iOS, Android, desktop) or web UI.
//! - **Web Push** to the installed PWA and **UnifiedPush** to the Android app:
//!   both are RFC 8030 endpoints with RFC 8291 encryption ([`ece`]) and VAPID
//!   ([`vapid`]); they differ only in who registers them.
//! - **email**: opt-in only, never an automatic fallback.
//!
//! [`Notifier::send`] is the internal API for the alerts engine; the REST API
//! under `/api/v1/notifications` ([`handlers`]) manages settings and
//! subscriptions. Client contract: `docs/api-notifications.md`.

pub mod ece;
pub mod handlers;
pub mod net;
pub mod notifier;
pub mod vapid;

use axum::{
    Router,
    routing::{delete, get, post},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

pub use notifier::{ChannelReport, DeliveryStatus, Notifier, NotifierOptions, Report, SkipReason};

use crate::AppState;

/// A notification channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    Ntfy,
    WebPush,
    UnifiedPush,
    Email,
}

impl Channel {
    /// Every channel, in report order.
    pub const ALL: [Self; 4] = [Self::Ntfy, Self::WebPush, Self::UnifiedPush, Self::Email];
}

/// Who registered a push subscription.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SubscriptionKind {
    /// A browser (the installed PWA) through the Push API.
    WebPush,
    /// The Android app through a UnifiedPush distributor.
    UnifiedPush,
}

impl SubscriptionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::WebPush => "web_push",
            Self::UnifiedPush => "unified_push",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "web_push" => Some(Self::WebPush),
            "unified_push" => Some(Self::UnifiedPush),
            _ => None,
        }
    }
}

/// Most characters of a notification title; longer ones are cut.
pub const MAX_TITLE_CHARS: usize = 200;
/// Most characters of a notification body; longer ones are cut.
pub const MAX_BODY_CHARS: usize = 2000;
/// Most characters of a tag.
pub const MAX_TAG_CHARS: usize = 100;

/// One notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub title: String,
    pub body: String,
    /// Opened when the notification is tapped: absolute, or a path relative
    /// to `CANDELA_PUBLIC_URL` (e.g. `/chart?symbol=BINANCE:BTCUSDT`).
    pub url: Option<String>,
    /// Groups notifications: a newer one with the same tag replaces the older
    /// one on the device (Web Push `Topic`, the service worker's `tag`).
    pub tag: Option<String>,
}

impl Notification {
    /// Title, body and tag cut to their limits, control characters removed
    /// from the title (one line in every channel).
    fn normalized(&self) -> Self {
        let clip = |s: &str, max: usize| -> String {
            if s.chars().count() <= max {
                s.to_owned()
            } else {
                let mut out: String = s.chars().take(max - 1).collect();
                out.push('…');
                out
            }
        };
        let title: String = self
            .title
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        Self {
            title: clip(title.trim(), MAX_TITLE_CHARS),
            body: clip(&self.body, MAX_BODY_CHARS),
            url: self.url.clone().filter(|u| !u.is_empty()),
            tag: self
                .tag
                .as_deref()
                .filter(|t| !t.is_empty())
                .map(|t| clip(t, MAX_TAG_CHARS)),
        }
    }
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/notifications/settings",
            get(handlers::get_settings).patch(handlers::update_settings),
        )
        .route(
            "/notifications/ntfy/topic",
            post(handlers::rotate_ntfy_topic),
        )
        .route(
            "/notifications/vapid-public-key",
            get(handlers::vapid_public_key),
        )
        .route(
            "/notifications/subscriptions",
            get(handlers::list_subscriptions).post(handlers::register_subscription),
        )
        .route(
            "/notifications/subscriptions/{id}",
            delete(handlers::delete_subscription),
        )
        .route("/notifications/test", post(handlers::send_test))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_notifications() {
        let n = Notification {
            title: " BTC\nup ".into(),
            body: "x".repeat(MAX_BODY_CHARS + 5),
            url: Some(String::new()),
            tag: Some(String::new()),
        }
        .normalized();
        assert_eq!(n.title, "BTC up");
        assert_eq!(n.body.chars().count(), MAX_BODY_CHARS);
        assert!(n.body.ends_with('…'));
        assert_eq!((n.url, n.tag), (None, None));
    }

    #[test]
    fn kinds_roundtrip() {
        for kind in [SubscriptionKind::WebPush, SubscriptionKind::UnifiedPush] {
            assert_eq!(SubscriptionKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(SubscriptionKind::parse("fcm"), None);
    }
}
