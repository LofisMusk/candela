//! Messages on the wire (`docs/api-market.md#real-time-websocket-apiv1ws`).

use candela_model::{Bar, Quote, Symbol, Tick, Timeframe};
use candela_paper::EventRecord;
use serde::{Deserialize, Serialize};

use super::StreamStatus;
use crate::alerts::{Alert, AlertTrigger};
use crate::market::Realtime;
use crate::paper::{PaperAccount, known_events};
use crate::token::Secret;

/// Client → server.
#[derive(Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub(super) enum ClientMessage {
    Auth {
        token: Secret,
    },
    Subscribe {
        id: u64,
        symbol: Symbol,
        #[serde(skip_serializing_if = "Option::is_none")]
        timeframe: Option<Timeframe>,
    },
    Unsubscribe {
        id: u64,
        symbol: Symbol,
        #[serde(skip_serializing_if = "Option::is_none")]
        timeframe: Option<Timeframe>,
    },
    AccountSubscribe {
        id: u64,
        account: String,
    },
    AccountUnsubscribe {
        id: u64,
        account: String,
    },
    AlertsSubscribe {
        id: u64,
    },
    AlertsUnsubscribe {
        id: u64,
    },
    DrawingsSubscribe {
        id: u64,
    },
    DrawingsUnsubscribe {
        id: u64,
    },
    ScriptsSubscribe {
        id: u64,
    },
    ScriptsUnsubscribe {
        id: u64,
    },
    WorkspaceSubscribe {
        id: u64,
    },
    WorkspaceUnsubscribe {
        id: u64,
    },
}

/// Server → client.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(super) enum ServerMessage {
    Ready {},
    Subscribed {
        id: Option<u64>,
        symbol: Symbol,
        source: Symbol,
        timeframe: Option<Timeframe>,
        realtime: Realtime,
    },
    Trade {
        symbol: Symbol,
        #[serde(flatten)]
        tick: Tick,
    },
    Quote {
        symbol: Symbol,
        #[serde(flatten)]
        quote: Quote,
    },
    Bar {
        symbol: Symbol,
        timeframe: Timeframe,
        bar: Bar,
        closed: bool,
    },
    Status {
        symbol: Symbol,
        state: StreamStatus,
    },
    AccountSubscribed {
        id: Option<u64>,
    },
    Account {
        account: Box<PaperAccount>,
    },
    AccountEvents {
        account: String,
        #[serde(deserialize_with = "known_events")]
        events: Vec<EventRecord>,
    },
    AccountDeleted {
        account: String,
    },
    AlertsSubscribed {
        id: Option<u64>,
    },
    AlertTriggered {
        trigger: AlertTrigger,
    },
    AlertState {
        alert: Box<Alert>,
    },
    AlertDeleted {
        alert_id: String,
    },
    AlertsLagged {},
    DrawingsSubscribed {
        id: Option<u64>,
    },
    DrawingsChanged {
        symbol: String,
        version: i64,
    },
    DrawingsLagged {},
    ScriptsSubscribed {
        id: Option<u64>,
    },
    ScriptsChanged {
        id: String,
        version: i64,
        deleted: bool,
    },
    ScriptsLagged {},
    WorkspaceSubscribed {
        id: Option<u64>,
    },
    WorkspaceChanged {
        kind: String,
        id: String,
        version: i64,
        deleted: bool,
    },
    WorkspaceLagged {},
    Error {
        id: Option<u64>,
        code: String,
        message: String,
        /// As sent, so it need not be a valid symbol.
        symbol: Option<String>,
    },
    /// Answers nobody waits for, and messages of newer servers.
    #[serde(other)]
    Other,
}
