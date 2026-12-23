//! Alerts (`docs/api-alerts.md`). The server watches the market; follow what
//! happens with [`MarketStream::alerts`](crate::MarketStream::alerts).

use std::collections::BTreeMap;

use candela_model::{Symbol, Timeframe, TimestampMs};
use reqwest::Method;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;

use crate::http::Request;
use crate::notifications::{Channel, DeliveryReport};
use crate::{Client, Result};

/// When an alert fires while its condition holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertFrequency {
    /// The first time; then it stops.
    Once,
    /// At most once per bar.
    OncePerBar,
    /// When a bar closes.
    OncePerBarClose,
    /// At most once per minute.
    OncePerMinute,
    /// Something this version does not know; it cannot be sent back.
    #[serde(other, skip_serializing)]
    Other,
}

/// What an alert is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertState {
    /// It watches.
    Active,
    /// Stopped by the user, or by the server with an [`Alert::error`].
    Paused,
    /// It fired once and is done.
    Triggered,
    /// Its time is over.
    Expired,
    /// Something this version does not know.
    #[serde(other)]
    Other,
}

/// What a Pine alert listens to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PineTrigger {
    /// One `alertcondition()` of the script.
    AlertCondition {
        /// Its id, in source order from 0.
        id: u32,
    },
    /// Every `alert()` call.
    AnyAlertCall,
}

/// The condition of an alert, about the `close` of its timeframe's bars.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AlertCondition {
    /// Crosses `value` in either direction.
    Crossing {
        /// Price.
        value: f64,
    },
    /// Crosses `value` upwards.
    CrossingUp {
        /// Price.
        value: f64,
    },
    /// Crosses `value` downwards.
    CrossingDown {
        /// Price.
        value: f64,
    },
    /// Is above `value`.
    GreaterThan {
        /// Price.
        value: f64,
    },
    /// Is below `value`.
    LessThan {
        /// Price.
        value: f64,
    },
    /// Comes into the channel.
    EnteringChannel {
        /// Lower price.
        lower: f64,
        /// Upper price.
        upper: f64,
    },
    /// Leaves the channel.
    ExitingChannel {
        /// Lower price.
        lower: f64,
        /// Upper price.
        upper: f64,
    },
    /// Rises by `percent` within `bars` bars.
    MovingUp {
        /// Percent, above 0.
        percent: f64,
        /// 1 to 1000.
        bars: u32,
    },
    /// Falls by `percent` within `bars` bars.
    MovingDown {
        /// Percent, above 0.
        percent: f64,
        /// 1 to 1000.
        bars: u32,
    },
    /// A Pine script decides.
    Pine {
        /// Its source, at most 64 KiB.
        source: String,
        /// Changed inputs by input id (`"0"`).
        #[serde(default)]
        inputs: BTreeMap<String, Value>,
        /// What to listen to.
        trigger: PineTrigger,
    },
    /// Something this version does not know: show the alert, but do not offer to
    /// edit its condition.
    #[serde(other, skip_serializing)]
    Other,
}

/// An alert.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Alert {
    /// Id.
    pub id: String,
    /// Title of its notifications; empty = made from symbol and condition.
    pub name: String,
    /// The symbol.
    pub symbol: Symbol,
    /// The bars it looks at.
    pub timeframe: Timeframe,
    /// The condition.
    pub condition: AlertCondition,
    /// How often it fires.
    pub frequency: AlertFrequency,
    /// Text of its notifications, with placeholders; empty = generated.
    pub message: String,
    /// Where they go.
    pub channels: Vec<Channel>,
    /// What it is doing.
    pub state: AlertState,
    /// Why the server paused it.
    pub error: Option<String>,
    /// When it ends, UTC ms.
    pub expires_at: Option<TimestampMs>,
    /// How often it fired.
    pub trigger_count: u64,
    /// When it last did, UTC ms.
    pub last_triggered_at: Option<TimestampMs>,
    /// Pine libraries its script uses (`owner/Name/version`).
    #[serde(default)]
    pub libraries: Vec<String>,
    /// UTC ms.
    pub created_at: TimestampMs,
    /// UTC ms.
    pub updated_at: TimestampMs,
}

/// A new alert.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NewAlert {
    /// The symbol.
    pub symbol: Symbol,
    /// The bars to look at.
    pub timeframe: Timeframe,
    /// The condition.
    pub condition: AlertCondition,
    /// How often it fires.
    pub frequency: AlertFrequency,
    /// Title, at most 100 characters; may be empty.
    pub name: String,
    /// Text, at most 2000 characters; may be empty.
    pub message: String,
    /// Where notifications go; `None` = everywhere, empty = nowhere.
    pub channels: Option<Vec<Channel>>,
    /// When it ends, UTC ms.
    pub expires_at: Option<TimestampMs>,
}

/// When an alert ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertExpiry {
    /// Not by itself.
    Never,
    /// At a time.
    At {
        /// UTC ms, in the future.
        time: TimestampMs,
    },
}

impl Serialize for AlertExpiry {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        match self {
            Self::Never => serializer.serialize_none(),
            Self::At { time } => serializer.serialize_i64(*time),
        }
    }
}

/// Changes to an alert; what is `None` stays. An active alert starts again, a
/// triggered one has to be resumed.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct AlertChange {
    /// Symbol.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<Symbol>,
    /// Timeframe.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeframe: Option<Timeframe>,
    /// Condition.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub condition: Option<AlertCondition>,
    /// Frequency.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frequency: Option<AlertFrequency>,
    /// Title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Channels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channels: Option<Vec<Channel>>,
    /// End.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<AlertExpiry>,
}

/// One time an alert fired.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AlertTrigger {
    /// Id; newer ones are larger.
    pub id: i64,
    /// The alert.
    pub alert_id: String,
    /// When, UTC ms.
    pub fired_at: TimestampMs,
    /// Opening time of the bar, UTC ms.
    pub bar_time: TimestampMs,
    /// The price then.
    pub price: f64,
    /// Text of the notification.
    pub message: String,
    /// What became of it; `None` while it is sent and without channels.
    pub delivery: Option<DeliveryReport>,
}

/// A page of the trigger log, newest first.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AlertTriggersPage {
    /// The triggers.
    pub triggers: Vec<AlertTrigger>,
    /// Pass it as `before` for the next, older page; `None` on the last one.
    pub next_before: Option<i64>,
}

impl Client {
    /// The user's alerts, newest first.
    pub async fn alerts(&self) -> Result<Vec<Alert>> {
        #[derive(Deserialize)]
        struct List {
            alerts: Vec<Alert>,
        }
        Ok(self.fetch::<List>(Request::get(&["alerts"])).await?.alerts)
    }

    /// One alert.
    pub async fn alert(&self, alert: String) -> Result<Alert> {
        self.fetch(Request::get(&["alerts", &alert])).await
    }

    /// Creates an alert; it is active at once.
    pub async fn create_alert(&self, alert: NewAlert) -> Result<Alert> {
        self.fetch(Request::new(Method::POST, &["alerts"]).json(&alert)?)
            .await
    }

    /// Changes an alert.
    pub async fn update_alert(&self, alert: String, change: AlertChange) -> Result<Alert> {
        self.fetch(Request::new(Method::PATCH, &["alerts", &alert]).json(&change)?)
            .await
    }

    /// Stops an active alert.
    pub async fn pause_alert(&self, alert: String) -> Result<Alert> {
        self.fetch(Request::new(Method::POST, &["alerts", &alert, "pause"]))
            .await
    }

    /// Makes an alert active again.
    pub async fn resume_alert(&self, alert: String) -> Result<Alert> {
        self.fetch(Request::new(Method::POST, &["alerts", &alert, "resume"]))
            .await
    }

    /// Deletes an alert with its log.
    pub async fn delete_alert(&self, alert: String) -> Result<()> {
        self.call(Request::new(Method::DELETE, &["alerts", &alert]))
            .await?;
        Ok(())
    }

    /// When one alert fired; `limit` is 50 by default and at most 500.
    pub async fn alert_triggers(
        &self,
        alert: String,
        before: Option<i64>,
        limit: Option<u32>,
    ) -> Result<AlertTriggersPage> {
        let req = Request::get(&["alerts", &alert, "triggers"])
            .query_opt("before", before)
            .query_opt("limit", limit);
        self.fetch(req).await
    }

    /// The same over all alerts.
    pub async fn alert_log(
        &self,
        before: Option<i64>,
        limit: Option<u32>,
    ) -> Result<AlertTriggersPage> {
        let req = Request::get(&["alerts", "log"])
            .query_opt("before", before)
            .query_opt("limit", limit);
        self.fetch(req).await
    }
}
