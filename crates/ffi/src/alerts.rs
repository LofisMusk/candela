//! Alerts and how notifications reach the user.
//!
//! The server watches the market and sends notifications (ntfy for the Apple
//! apps, see `apps/apple/AGENTS.md`); the apps list, create and change alerts
//! and follow them live. Alerts on a Pine script are made on the web; here they
//! are listed, paused, resumed and deleted like the others, and keep their
//! script when other fields change.

use std::sync::Arc;

use candela_client::{
    Alert, AlertChange, AlertCondition, AlertEvent, AlertExpiry, AlertFrequency, AlertState,
    AlertSubscription, AlertTrigger, Channel, DeliveryStatus, NewAlert, NotificationChange,
    NotificationSettings, SkipReason,
};

use crate::types::{parse_symbol, parse_timeframe};
use crate::{CandelaCore, FfiError, FfiResult};

/// When an alert fires.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum AlertRule {
    /// The price crosses `value` either way.
    Crossing {
        /// Level.
        value: f64,
    },
    /// The price crosses `value` upwards.
    CrossingUp {
        /// Level.
        value: f64,
    },
    /// The price crosses `value` downwards.
    CrossingDown {
        /// Level.
        value: f64,
    },
    /// The price is above `value`.
    GreaterThan {
        /// Level.
        value: f64,
    },
    /// The price is below `value`.
    LessThan {
        /// Level.
        value: f64,
    },
    /// The price enters the channel.
    EnteringChannel {
        /// Lower bound.
        lower: f64,
        /// Upper bound.
        upper: f64,
    },
    /// The price leaves the channel.
    ExitingChannel {
        /// Lower bound.
        lower: f64,
        /// Upper bound.
        upper: f64,
    },
    /// The price rose `percent` within `bars` bars.
    MovingUp {
        /// Percent.
        percent: f64,
        /// Bars.
        bars: u32,
    },
    /// The price fell `percent` within `bars` bars.
    MovingDown {
        /// Percent.
        percent: f64,
        /// Bars.
        bars: u32,
    },
    /// A Pine script's condition (made on the web; cannot be sent from here).
    Script,
    /// A condition this version does not know.
    Other,
}

/// How often an alert fires.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AlertRepeat {
    /// Once, then it stops.
    Once,
    /// At most once per bar.
    OncePerBar,
    /// When a bar closes with the condition true.
    OncePerBarClose,
    /// At most once a minute.
    OncePerMinute,
    /// Something this version does not know.
    Other,
}

/// Where an alert is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum AlertStatus {
    /// Watching.
    Active,
    /// Paused by the user, or stopped by an error (see `error`).
    Paused,
    /// Fired once and stopped.
    Triggered,
    /// Its expiry passed.
    Expired,
    /// Something this version does not know.
    Other,
}

/// An alert.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AlertInfo {
    /// Id.
    pub id: String,
    /// Name (may be empty).
    pub name: String,
    /// `PROVIDER:TICKER`.
    pub symbol: String,
    /// Timeframe of the bars it watches, Pine notation.
    pub timeframe: String,
    /// When it fires.
    pub rule: AlertRule,
    /// How often.
    pub repeat: AlertRepeat,
    /// The notification text (may hold `{{...}}` placeholders).
    pub message: String,
    /// Where it is.
    pub status: AlertStatus,
    /// Why the server stopped it.
    pub error: Option<String>,
    /// When it stops, UTC ms.
    pub expires_at: Option<i64>,
    /// How often it fired.
    pub trigger_count: u64,
    /// When it last fired, UTC ms.
    pub last_triggered_at: Option<i64>,
    /// When it was made, UTC ms.
    pub created_at: i64,
}

/// A new alert on the price.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct NewPriceAlert {
    /// `PROVIDER:TICKER`.
    pub symbol: String,
    /// Timeframe, Pine notation.
    pub timeframe: String,
    /// When it fires (not `Script` or `Other`).
    pub rule: AlertRule,
    /// How often.
    pub repeat: AlertRepeat,
    /// Name (empty: the server makes one).
    pub name: String,
    /// Notification text (empty: the server's default).
    pub message: String,
    /// When it stops, UTC ms; none = never.
    pub expires_at: Option<i64>,
}

/// A change to an alert; what is none stays.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AlertEdit {
    /// New condition (not `Script` or `Other`).
    pub rule: Option<AlertRule>,
    /// New repeat.
    pub repeat: Option<AlertRepeat>,
    /// New name.
    pub name: Option<String>,
    /// New message.
    pub message: Option<String>,
    /// New expiry, UTC ms.
    pub expires_at: Option<i64>,
    /// Remove the expiry (wins over `expires_at`).
    pub never_expires: bool,
}

/// An alert that fired.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AlertFired {
    /// Id, newer ones are larger.
    pub id: i64,
    /// The alert.
    pub alert_id: String,
    /// When, UTC ms.
    pub fired_at: i64,
    /// The price then.
    pub price: f64,
    /// The notification text.
    pub message: String,
    /// How it was delivered, one line per channel (empty while unknown).
    pub delivery: Vec<String>,
}

/// A page of the alert log, newest first.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct AlertLogPage {
    /// The entries.
    pub fired: Vec<AlertFired>,
    /// Pass as `before` for older ones; none on the last page.
    pub next_before: Option<i64>,
}

/// What happens to the user's alerts, live.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum AlertNotice {
    /// Load the list again (connection started, notices lost).
    Reload,
    /// An alert fired; its new state follows.
    Fired {
        /// What happened.
        fired: AlertFired,
    },
    /// An alert was made or changed (on any device or by the server).
    Changed {
        /// Replaces the one with the same id.
        alert: AlertInfo,
    },
    /// An alert was deleted.
    Deleted {
        /// Its id.
        id: String,
    },
    /// The server refused the subscription.
    Error {
        /// For people.
        message: String,
    },
}

/// The user's alerts, live. Drop it to stop.
#[derive(uniffi::Object)]
pub struct AlertStream {
    inner: AlertSubscription,
}

#[uniffi::export(async_runtime = "tokio")]
impl AlertStream {
    /// The next notice; none once the session ended.
    pub async fn next(&self) -> Option<AlertNotice> {
        loop {
            let notice = match self.inner.next().await? {
                AlertEvent::Reload => AlertNotice::Reload,
                AlertEvent::Triggered { trigger } => AlertNotice::Fired {
                    fired: trigger.into(),
                },
                AlertEvent::Changed { alert } => AlertNotice::Changed {
                    alert: (*alert).into(),
                },
                AlertEvent::Deleted { alert } => AlertNotice::Deleted { id: alert },
                AlertEvent::Error { message, .. } => AlertNotice::Error { message },
                _ => continue,
            };
            return Some(notice);
        }
    }
}

/// How notifications reach the user, as far as the Apple apps use it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct NotificationInfo {
    /// ntfy is on for this user.
    pub ntfy_enabled: bool,
    /// The server has an ntfy server set up.
    pub ntfy_available: bool,
    /// The user's topic (private: whoever knows it reads the notifications).
    pub ntfy_topic: String,
    /// The address to subscribe to in the ntfy app.
    pub ntfy_subscribe_url: Option<String>,
    /// Email is on.
    pub email_enabled: bool,
    /// The server can send email.
    pub email_available: bool,
    /// Where email goes.
    pub email_address: Option<String>,
}

#[uniffi::export(async_runtime = "tokio")]
impl CandelaCore {
    /// The user's alerts.
    pub async fn alerts(&self) -> FfiResult<Vec<AlertInfo>> {
        Ok(self
            .client()
            .alerts()
            .await?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    /// Makes an alert on the price; it goes to every channel that is set up.
    pub async fn create_price_alert(&self, alert: NewPriceAlert) -> FfiResult<AlertInfo> {
        let new = NewAlert {
            symbol: parse_symbol(&alert.symbol)?,
            timeframe: parse_timeframe(&alert.timeframe)?,
            condition: condition(alert.rule)?,
            frequency: frequency(alert.repeat)?,
            name: alert.name.trim().to_owned(),
            message: alert.message,
            channels: None,
            expires_at: alert.expires_at,
        };
        Ok(self.client().create_alert(new).await?.into())
    }

    /// Changes an alert.
    pub async fn update_alert(&self, id: String, edit: AlertEdit) -> FfiResult<AlertInfo> {
        let change = AlertChange {
            condition: edit.rule.map(condition).transpose()?,
            frequency: edit.repeat.map(frequency).transpose()?,
            name: edit.name,
            message: edit.message,
            expires_at: if edit.never_expires {
                Some(AlertExpiry::Never)
            } else {
                edit.expires_at.map(|time| AlertExpiry::At { time })
            },
            ..AlertChange::default()
        };
        Ok(self.client().update_alert(id, change).await?.into())
    }

    /// Pauses an alert.
    pub async fn pause_alert(&self, id: String) -> FfiResult<AlertInfo> {
        Ok(self.client().pause_alert(id).await?.into())
    }

    /// Resumes (or restarts) an alert.
    pub async fn resume_alert(&self, id: String) -> FfiResult<AlertInfo> {
        Ok(self.client().resume_alert(id).await?.into())
    }

    /// Deletes an alert.
    pub async fn delete_alert(&self, id: String) -> FfiResult<()> {
        Ok(self.client().delete_alert(id).await?)
    }

    /// What fired, over all alerts, newest first; `limit` is 50 by default.
    pub async fn alert_log(
        &self,
        before: Option<i64>,
        limit: Option<u32>,
    ) -> FfiResult<AlertLogPage> {
        let page = self.client().alert_log(before, limit).await?;
        Ok(AlertLogPage {
            fired: page.triggers.into_iter().map(Into::into).collect(),
            next_before: page.next_before,
        })
    }

    /// Follows the user's alerts live.
    pub fn watch_alerts(&self) -> Arc<AlertStream> {
        let _guard = crate::runtime::runtime().enter();
        Arc::new(AlertStream {
            inner: self.client().stream().alerts(),
        })
    }

    /// How notifications reach the user.
    pub async fn notification_settings(&self) -> FfiResult<NotificationInfo> {
        Ok(self.client().notification_settings().await?.into())
    }

    /// Turns ntfy on or off.
    pub async fn set_ntfy_enabled(&self, enabled: bool) -> FfiResult<NotificationInfo> {
        let change = NotificationChange {
            ntfy: Some(enabled),
            ..NotificationChange::default()
        };
        Ok(self
            .client()
            .update_notification_settings(change)
            .await?
            .into())
    }

    /// A new ntfy topic: whoever knew the old one reads nothing more. The ntfy
    /// app must subscribe again.
    pub async fn renew_ntfy_topic(&self) -> FfiResult<NotificationInfo> {
        Ok(self.client().renew_ntfy_topic().await?.into())
    }

    /// Sends a test notification to every channel; one line per channel.
    pub async fn test_notification(&self) -> FfiResult<Vec<String>> {
        Ok(delivery_lines(
            &self.client().test_notification(None).await?,
        ))
    }
}

fn condition(rule: AlertRule) -> FfiResult<AlertCondition> {
    Ok(match rule {
        AlertRule::Crossing { value } => AlertCondition::Crossing { value },
        AlertRule::CrossingUp { value } => AlertCondition::CrossingUp { value },
        AlertRule::CrossingDown { value } => AlertCondition::CrossingDown { value },
        AlertRule::GreaterThan { value } => AlertCondition::GreaterThan { value },
        AlertRule::LessThan { value } => AlertCondition::LessThan { value },
        AlertRule::EnteringChannel { lower, upper } => {
            AlertCondition::EnteringChannel { lower, upper }
        }
        AlertRule::ExitingChannel { lower, upper } => {
            AlertCondition::ExitingChannel { lower, upper }
        }
        AlertRule::MovingUp { percent, bars } => AlertCondition::MovingUp { percent, bars },
        AlertRule::MovingDown { percent, bars } => AlertCondition::MovingDown { percent, bars },
        AlertRule::Script | AlertRule::Other => {
            return Err(FfiError::invalid(
                "Alerts on scripts are made in the web app.",
            ));
        }
    })
}

fn rule(condition: &AlertCondition) -> AlertRule {
    match *condition {
        AlertCondition::Crossing { value } => AlertRule::Crossing { value },
        AlertCondition::CrossingUp { value } => AlertRule::CrossingUp { value },
        AlertCondition::CrossingDown { value } => AlertRule::CrossingDown { value },
        AlertCondition::GreaterThan { value } => AlertRule::GreaterThan { value },
        AlertCondition::LessThan { value } => AlertRule::LessThan { value },
        AlertCondition::EnteringChannel { lower, upper } => {
            AlertRule::EnteringChannel { lower, upper }
        }
        AlertCondition::ExitingChannel { lower, upper } => {
            AlertRule::ExitingChannel { lower, upper }
        }
        AlertCondition::MovingUp { percent, bars } => AlertRule::MovingUp { percent, bars },
        AlertCondition::MovingDown { percent, bars } => AlertRule::MovingDown { percent, bars },
        AlertCondition::Pine { .. } => AlertRule::Script,
        AlertCondition::Other => AlertRule::Other,
    }
}

fn frequency(repeat: AlertRepeat) -> FfiResult<AlertFrequency> {
    Ok(match repeat {
        AlertRepeat::Once => AlertFrequency::Once,
        AlertRepeat::OncePerBar => AlertFrequency::OncePerBar,
        AlertRepeat::OncePerBarClose => AlertFrequency::OncePerBarClose,
        AlertRepeat::OncePerMinute => AlertFrequency::OncePerMinute,
        AlertRepeat::Other => return Err(FfiError::invalid("Pick how often the alert fires.")),
    })
}

fn channel_name(channel: Channel) -> &'static str {
    match channel {
        Channel::Ntfy => "ntfy",
        Channel::WebPush => "Web Push",
        Channel::UnifiedPush => "UnifiedPush",
        Channel::Email => "Email",
        Channel::Other => "Other",
    }
}

fn delivery_lines(report: &candela_client::DeliveryReport) -> Vec<String> {
    report
        .channels
        .iter()
        .map(|c| {
            let name = channel_name(c.channel);
            let what = match c.status {
                DeliveryStatus::Sent => "sent".to_owned(),
                DeliveryStatus::Partial => format!("{} sent, {} failed", c.delivered, c.failed),
                DeliveryStatus::Failed => match &c.error {
                    Some(error) => format!("failed: {error}"),
                    None => "failed".to_owned(),
                },
                DeliveryStatus::Skipped => match c.reason {
                    Some(SkipReason::Disabled) => "off".to_owned(),
                    Some(SkipReason::NotConfigured) => "not set up on the server".to_owned(),
                    Some(SkipReason::NoTarget) => "no device or address".to_owned(),
                    Some(SkipReason::RateLimited) => "too many, try later".to_owned(),
                    Some(SkipReason::Other) | None => "skipped".to_owned(),
                },
                DeliveryStatus::Other => "unknown".to_owned(),
            };
            format!("{name}: {what}")
        })
        .collect()
}

impl From<Alert> for AlertInfo {
    fn from(a: Alert) -> Self {
        Self {
            id: a.id,
            name: a.name,
            symbol: a.symbol.to_string(),
            timeframe: a.timeframe.to_string(),
            rule: rule(&a.condition),
            repeat: match a.frequency {
                AlertFrequency::Once => AlertRepeat::Once,
                AlertFrequency::OncePerBar => AlertRepeat::OncePerBar,
                AlertFrequency::OncePerBarClose => AlertRepeat::OncePerBarClose,
                AlertFrequency::OncePerMinute => AlertRepeat::OncePerMinute,
                AlertFrequency::Other => AlertRepeat::Other,
            },
            message: a.message,
            status: match a.state {
                AlertState::Active => AlertStatus::Active,
                AlertState::Paused => AlertStatus::Paused,
                AlertState::Triggered => AlertStatus::Triggered,
                AlertState::Expired => AlertStatus::Expired,
                AlertState::Other => AlertStatus::Other,
            },
            error: a.error,
            expires_at: a.expires_at,
            trigger_count: a.trigger_count,
            last_triggered_at: a.last_triggered_at,
            created_at: a.created_at,
        }
    }
}

impl From<AlertTrigger> for AlertFired {
    fn from(t: AlertTrigger) -> Self {
        Self {
            id: t.id,
            alert_id: t.alert_id,
            fired_at: t.fired_at,
            price: t.price,
            message: t.message,
            delivery: t.delivery.as_ref().map(delivery_lines).unwrap_or_default(),
        }
    }
}

impl From<NotificationSettings> for NotificationInfo {
    fn from(s: NotificationSettings) -> Self {
        Self {
            ntfy_enabled: s.ntfy.enabled,
            ntfy_available: s.ntfy.available,
            ntfy_topic: s.ntfy.topic,
            ntfy_subscribe_url: s.ntfy.subscribe_url,
            email_enabled: s.email.enabled,
            email_available: s.email.available,
            email_address: s.email.address,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_client::{ChannelReport, DeliveryReport};

    #[test]
    fn rules_round_trip_and_scripts_stay_on_the_web() {
        let rules = [
            AlertRule::Crossing { value: 1.5 },
            AlertRule::CrossingUp { value: 2.0 },
            AlertRule::CrossingDown { value: 3.0 },
            AlertRule::GreaterThan { value: 4.0 },
            AlertRule::LessThan { value: 5.0 },
            AlertRule::EnteringChannel {
                lower: 1.0,
                upper: 2.0,
            },
            AlertRule::ExitingChannel {
                lower: 1.0,
                upper: 2.0,
            },
            AlertRule::MovingUp {
                percent: 5.0,
                bars: 3,
            },
            AlertRule::MovingDown {
                percent: 2.5,
                bars: 10,
            },
        ];
        for r in rules {
            let c = condition(r.clone()).expect("a price rule");
            assert_eq!(rule(&c), r);
        }
        assert!(condition(AlertRule::Script).is_err());
        assert!(condition(AlertRule::Other).is_err());
        assert!(frequency(AlertRepeat::Other).is_err());
        assert_eq!(rule(&AlertCondition::Other), AlertRule::Other);
    }

    #[test]
    fn delivery_reads_per_channel() {
        let report = |channel, status, reason, error: Option<&str>| ChannelReport {
            channel,
            status,
            reason,
            delivered: 1,
            failed: 2,
            removed: 0,
            error: error.map(Into::into),
        };
        let lines = delivery_lines(&DeliveryReport {
            channels: vec![
                report(Channel::Ntfy, DeliveryStatus::Sent, None, None),
                report(
                    Channel::Email,
                    DeliveryStatus::Skipped,
                    Some(SkipReason::Disabled),
                    None,
                ),
                report(Channel::WebPush, DeliveryStatus::Partial, None, None),
                report(
                    Channel::UnifiedPush,
                    DeliveryStatus::Failed,
                    None,
                    Some("gone"),
                ),
            ],
        });
        assert_eq!(
            lines,
            [
                "ntfy: sent",
                "Email: off",
                "Web Push: 1 sent, 2 failed",
                "UnifiedPush: failed: gone",
            ]
        );
    }
}
