//! Messages on the wire (`docs/api-market.md#real-time-websocket-apiv1ws`).

use candela_model::{Bar, Quote, Symbol, Tick, Timeframe};
use serde::{Deserialize, Serialize};

use super::StreamStatus;
use crate::market::Realtime;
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
