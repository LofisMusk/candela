//! Live data over one WebSocket per client (`docs/api-market.md`, "Real time").
//!
//! Everything goes through one task (`actor.rs`) that owns the socket. Handles
//! talk to it through a channel, and it answers through one queue per listener.

mod actor;
mod protocol;
mod socket;
mod topics;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use candela_model::{Bar, Quote, Symbol, Tick, Timeframe};
use serde::Deserialize;
use tokio::runtime::Handle;
use tokio::sync::{Mutex, mpsc, oneshot, watch};

use self::actor::{Actor, Command, Listener};
pub use self::topics::{AccountEvent, AccountSubscription, AlertEvent, AlertSubscription};
pub(crate) use self::topics::{Notice, Topic, TopicSubscription};
use crate::Result;
use crate::error::ErrorCode;
use crate::events::{Overflow, Queue};
use crate::market::Realtime;
use crate::session::{REFRESH_REPEAT, Session};

/// Events one listener may be behind before older data is dropped.
const QUEUE: usize = 4096;

/// State of the server's connection to the data provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamStatus {
    /// Data flows.
    Live,
    /// The server lost the provider and tries again.
    Reconnecting,
    /// The server ended it because the user's keys changed; the client
    /// subscribes again by itself.
    Closed,
}

/// What a [`MarketSubscription`] receives.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum MarketEvent {
    /// The server accepted the subscription; again after every reconnect.
    Subscribed {
        /// Where the data comes from (`YAHOO:AAPL` for `ALPACA:AAPL` without keys).
        source: Symbol,
        /// How fresh it is.
        realtime: Realtime,
    },
    /// A trade.
    Trade {
        /// The trade.
        tick: Tick,
    },
    /// Best bid and ask, where the provider has them.
    Quote {
        /// The quote.
        quote: Quote,
    },
    /// A bar of the subscribed timeframe, always whole. Replace the bar with the
    /// same `time`, else append. A late update can concern the bar before the last.
    Bar {
        /// The bar.
        bar: Bar,
        /// Whether it is final.
        closed: bool,
    },
    /// The provider's connection changed.
    Status {
        /// The new state.
        status: StreamStatus,
    },
    /// Updates were lost (a dropped connection, or this listener was too slow):
    /// load the latest bars again.
    Lagged,
    /// The server refused the subscription, e.g. `UnknownSymbol`. It is not
    /// repeated until the next reconnect or `subscribe`.
    Error {
        /// The reason.
        code: ErrorCode,
        /// Explanation for people.
        message: String,
    },
}

impl Overflow for MarketEvent {
    fn droppable(&self) -> bool {
        matches!(
            self,
            Self::Trade { .. } | Self::Quote { .. } | Self::Bar { .. } | Self::Lagged
        )
    }

    fn lagged() -> Option<Self> {
        Some(Self::Lagged)
    }
}

/// State of the client's own connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    /// Nothing is subscribed, so there is no connection.
    Idle,
    /// Connecting or signing in.
    Connecting,
    /// Connected.
    Live,
    /// Not connected; the client tries again by itself, or waits for a sign-in.
    Offline,
}

/// Time limits of the stream, of `sync` and of a refresh; tests shorten them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Timing {
    /// First wait before a reconnect; doubles up to `backoff_max`.
    pub(crate) backoff_min: Duration,
    pub(crate) backoff_max: Duration,
    /// Wait after the server refused the token for the first time.
    pub(crate) rejected: Duration,
    /// Limit for connecting, for the answer to `auth` and for sending.
    pub(crate) patience: Duration,
    /// How long before the token's end a new one is sent.
    pub(crate) reauth_margin: Duration,
    /// Shortest wait before the next `auth`.
    pub(crate) reauth_min: Duration,
    /// The server pings every 30 s; after this much silence the socket is dead.
    pub(crate) silence: Duration,
    /// The same after `wake`, which asks for an answer.
    pub(crate) probe: Duration,
    /// How long a socket without subscriptions stays open.
    pub(crate) linger: Duration,
    /// How long after the last change a document is sent.
    pub(crate) debounce: Duration,
    /// First wait after a failed request of a document; doubles up to `retry_max`.
    pub(crate) retry_min: Duration,
    pub(crate) retry_max: Duration,
    /// How long a refresh may stay without an answer before it is repeated.
    pub(crate) refresh_repeat: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            backoff_min: Duration::from_secs(1),
            backoff_max: Duration::from_secs(30),
            rejected: Duration::from_millis(500),
            patience: Duration::from_secs(15),
            reauth_margin: Duration::from_secs(60),
            reauth_min: Duration::from_secs(5),
            silence: Duration::from_secs(75),
            probe: Duration::from_secs(5),
            linger: Duration::from_secs(60),
            debounce: Duration::from_secs(1),
            retry_min: Duration::from_secs(2),
            retry_max: Duration::from_secs(60),
            refresh_repeat: REFRESH_REPEAT,
        }
    }
}

/// An id for a listener.
fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The live stream of a client: one connection for everything on screen. It
/// opens with the first subscription, reconnects by itself, keeps the session
/// alive and closes some time after the last subscription.
#[derive(Clone)]
pub struct MarketStream {
    commands: mpsc::UnboundedSender<Command>,
    session: Arc<Session>,
    state: watch::Receiver<ConnectionState>,
}

impl MarketStream {
    pub(crate) fn start(session: Arc<Session>, handle: &Handle, timing: Timing) -> Result<Self> {
        let (commands, inbox) = mpsc::unbounded_channel();
        let (state_tx, state) = watch::channel(ConnectionState::Idle);
        let actor = Actor::new(
            Arc::clone(&session),
            socket::tls()?,
            inbox,
            state_tx,
            timing,
        );
        handle.spawn(actor.run());
        Ok(Self {
            commands,
            session,
            state,
        })
    }

    /// Follows a symbol: trades and quotes, plus the bars of `timeframe` when
    /// given. Subscriptions to the same thing share one on the server (at most
    /// 100 symbols, 8 timeframes each). Dropping the result unsubscribes.
    ///
    /// Subscribing while signed out is fine: it starts after the sign-in.
    pub fn subscribe(&self, symbol: Symbol, timeframe: Option<Timeframe>) -> MarketSubscription {
        let id = next_id();
        let queue = Queue::new(QUEUE);
        let listener = Listener::new(id, timeframe, Arc::clone(&queue), self.session.ended());
        let add = Command::Add {
            symbol: symbol.clone(),
            listener,
        };
        if self.commands.send(add).is_err() {
            queue.close();
        }
        MarketSubscription {
            id,
            symbol,
            timeframe,
            queue,
            commands: self.commands.clone(),
        }
    }

    /// The connection's state now.
    pub fn state(&self) -> ConnectionState {
        *self.state.borrow()
    }

    /// Follows the connection's state, starting with the current one.
    pub fn state_events(&self) -> ConnectionEvents {
        let mut state = self.state.clone();
        state.mark_changed();
        ConnectionEvents {
            state: Mutex::new(state),
        }
    }

    /// Call it when the app comes back to the foreground, the computer wakes up or
    /// the network changes: checks the connection and reconnects without waiting.
    pub fn wake(&self) {
        let _ = self.commands.send(Command::Wake);
    }

    pub(crate) async fn shut_down(&self) {
        let (done, finished) = oneshot::channel();
        if self.commands.send(Command::ShutDown(done)).is_ok() {
            let _ = finished.await;
        }
    }
}

/// Live data of one symbol for one listener. Dropping it unsubscribes.
pub struct MarketSubscription {
    id: u64,
    symbol: Symbol,
    timeframe: Option<Timeframe>,
    queue: Arc<Queue<MarketEvent>>,
    commands: mpsc::UnboundedSender<Command>,
}

impl MarketSubscription {
    /// Waits for the next event. `None`: the user signed out or the client was
    /// shut down, and nothing will come any more.
    pub async fn next(&self) -> Option<MarketEvent> {
        self.queue.next().await
    }

    /// The symbol.
    pub fn symbol(&self) -> Symbol {
        self.symbol.clone()
    }

    /// The timeframe of the bars.
    pub fn timeframe(&self) -> Option<Timeframe> {
        self.timeframe
    }
}

impl Drop for MarketSubscription {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Remove {
            symbol: self.symbol.clone(),
            id: self.id,
        });
    }
}

/// The connection's states for one listener.
pub struct ConnectionEvents {
    state: Mutex<watch::Receiver<ConnectionState>>,
}

impl ConnectionEvents {
    /// The current state at first, then waits for the next change. Short-lived
    /// states may be skipped. `None` once the client was shut down.
    pub async fn next(&self) -> Option<ConnectionState> {
        let mut state = self.state.lock().await;
        state.changed().await.ok()?;
        Some(*state.borrow_and_update())
    }
}
