//! How notifications reach the user (`docs/api-notifications.md`).

use std::fmt;

use candela_model::TimestampMs;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::http::Request;
use crate::token::Secret;
use crate::{Client, Result};

/// A way to reach the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    /// The user's topic on the operator's ntfy server.
    Ntfy,
    /// The installed web app.
    WebPush,
    /// Android, through a UnifiedPush distributor.
    UnifiedPush,
    /// An email.
    Email,
    /// Something this version does not know; it cannot be sent back.
    #[serde(other, skip_serializing)]
    Other,
}

/// The user's notification settings.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct NotificationSettings {
    /// ntfy.
    pub ntfy: NtfySettings,
    /// Web push.
    pub web_push: PushSettings,
    /// UnifiedPush.
    pub unified_push: PushSettings,
    /// Email.
    pub email: EmailSettings,
}

/// Settings of the ntfy channel. The topic is a secret: whoever knows it reads
/// the user's notifications. Show it only to the user.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct NtfySettings {
    /// Turned on by the user.
    pub enabled: bool,
    /// The operator has an ntfy server.
    pub available: bool,
    /// Its address, for the ntfy app.
    pub server_url: Option<String>,
    /// The topic to subscribe to.
    pub topic: String,
    /// Both in one, as a link or QR code.
    pub subscribe_url: Option<String>,
}

impl fmt::Debug for NtfySettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NtfySettings")
            .field("enabled", &self.enabled)
            .field("available", &self.available)
            .field("server_url", &self.server_url)
            .finish_non_exhaustive()
    }
}

/// Settings of a push channel.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PushSettings {
    /// Turned on by the user.
    pub enabled: bool,
    /// The server can send.
    pub available: bool,
    /// Registered devices.
    pub subscriptions: u32,
}

/// Settings of the email channel.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct EmailSettings {
    /// Turned on by the user.
    pub enabled: bool,
    /// The account has a verified address.
    pub available: bool,
    /// The address.
    pub address: Option<String>,
}

/// Which channels to turn on or off; `None` stays.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct NotificationChange {
    /// ntfy.
    pub ntfy: Option<bool>,
    /// Web push.
    pub web_push: Option<bool>,
    /// UnifiedPush.
    pub unified_push: Option<bool>,
    /// Email; needs a verified address.
    pub email: Option<bool>,
}

/// A device to push to, as the UnifiedPush library describes it.
#[derive(Clone, PartialEq, Eq)]
pub struct PushRegistration {
    /// `UnifiedPush` for the Android app.
    pub kind: Channel,
    /// The address the distributor gave. It is a secret too.
    pub endpoint: String,
    /// Public key, base64url.
    pub p256dh: String,
    /// Authentication secret, base64url.
    pub auth: String,
    /// Name of the device, shown in the settings.
    pub label: Option<String>,
}

impl fmt::Debug for PushRegistration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PushRegistration")
            .field("kind", &self.kind)
            .field("label", &self.label)
            .finish_non_exhaustive()
    }
}

/// A registered device.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PushSubscription {
    /// Id, to remove it later.
    pub id: String,
    /// How it is reached.
    pub kind: Channel,
    /// Origin of its push service.
    pub push_service: String,
    /// Its name.
    pub label: Option<String>,
    /// UTC ms.
    pub created_at: TimestampMs,
    /// The last accepted message, UTC ms.
    pub last_success_at: Option<TimestampMs>,
}

/// What became of a notification.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DeliveryReport {
    /// One per requested channel.
    pub channels: Vec<ChannelReport>,
}

/// What became of a notification on one channel.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChannelReport {
    /// The channel.
    pub channel: Channel,
    /// Result.
    pub status: DeliveryStatus,
    /// Why it was skipped.
    pub reason: Option<SkipReason>,
    /// Targets that accepted it.
    #[serde(default)]
    pub delivered: u32,
    /// Targets that did not.
    #[serde(default)]
    pub failed: u32,
    /// Devices that are gone and were removed.
    #[serde(default)]
    pub removed: u32,
    /// The last error.
    pub error: Option<String>,
}

/// Result of a delivery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryStatus {
    /// Every target accepted it.
    Sent,
    /// Some did.
    Partial,
    /// None did.
    Failed,
    /// It was not tried.
    Skipped,
    /// Something this version does not know.
    #[serde(other)]
    Other,
}

/// Why a channel was skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipReason {
    /// The user turned it off.
    Disabled,
    /// The operator has not set it up.
    NotConfigured,
    /// No device, topic or address.
    NoTarget,
    /// Too many notifications.
    RateLimited,
    /// Something this version does not know.
    #[serde(other)]
    Other,
}

#[derive(Serialize)]
struct RegistrationBody {
    kind: Channel,
    endpoint: Secret,
    keys: RegistrationKeys,
    label: Option<String>,
}

#[derive(Serialize)]
struct RegistrationKeys {
    p256dh: String,
    auth: Secret,
}

impl Client {
    /// The notification settings.
    pub async fn notification_settings(&self) -> Result<NotificationSettings> {
        self.fetch(Request::get(&["notifications", "settings"]))
            .await
    }

    /// Turns channels on or off.
    pub async fn update_notification_settings(
        &self,
        change: NotificationChange,
    ) -> Result<NotificationSettings> {
        let path = ["notifications", "settings"];
        self.fetch(Request::new(Method::PATCH, &path).json(&change)?)
            .await
    }

    /// Replaces the ntfy topic; the user has to subscribe to the new one.
    pub async fn renew_ntfy_topic(&self) -> Result<NotificationSettings> {
        let path = ["notifications", "ntfy", "topic"];
        self.fetch(Request::new(Method::POST, &path)).await
    }

    /// The server's public key for push messages (VAPID, base64url).
    pub async fn push_public_key(&self) -> Result<String> {
        #[derive(Deserialize)]
        struct Key {
            public_key: String,
        }
        let key: Key = self
            .fetch(Request::get(&["notifications", "vapid-public-key"]))
            .await?;
        Ok(key.public_key)
    }

    /// The registered devices, oldest first.
    pub async fn push_subscriptions(&self) -> Result<Vec<PushSubscription>> {
        #[derive(Deserialize)]
        struct List {
            subscriptions: Vec<PushSubscription>,
        }
        let list: List = self
            .fetch(Request::get(&["notifications", "subscriptions"]))
            .await?;
        Ok(list.subscriptions)
    }

    /// Registers this device. Repeat it at every start: the same endpoint keeps
    /// its id.
    pub async fn register_push(&self, device: PushRegistration) -> Result<PushSubscription> {
        let body = RegistrationBody {
            kind: device.kind,
            endpoint: Secret::new(device.endpoint),
            keys: RegistrationKeys {
                p256dh: device.p256dh,
                auth: Secret::new(device.auth),
            },
            label: device.label,
        };
        let path = ["notifications", "subscriptions"];
        self.fetch(Request::new(Method::POST, &path).json(&body)?)
            .await
    }

    /// Removes a device.
    pub async fn unregister_push(&self, subscription: String) -> Result<()> {
        let path = ["notifications", "subscriptions", &subscription];
        self.call(Request::new(Method::DELETE, &path)).await?;
        Ok(())
    }

    /// Sends a test notification to `channels`, or to all.
    pub async fn test_notification(
        &self,
        channels: Option<Vec<Channel>>,
    ) -> Result<DeliveryReport> {
        // Checked here: `json!` would panic on a channel that cannot be sent.
        let body = serde_json::to_value(channels)
            .map_err(|_| crate::Error::invalid("This channel is not supported"))?;
        let path = ["notifications", "test"];
        self.fetch(Request::new(Method::POST, &path).json(&json!({ "channels": body }))?)
            .await
    }
}
