//! The market subscriptions of one WebSocket connection.
//!
//! Finding out what a symbol is (provider, metadata) and loading the history
//! its bars start from ask a data provider, which may take half a minute or
//! never answer. None of that runs in the connection's loop:
//!
//! - **Opening** a symbol is a task of its own. Until it is done, requests
//!   about that symbol wait in a queue and are answered in their order;
//!   requests about other symbols do not notice.
//! - **Seeding** the bars of a timeframe is a task too, but `subscribed` does
//!   not wait for it: prices flow at once, bars follow when the seed is there
//!   (the hub sends none before). The task belongs to everybody who waits for
//!   these bars, so it goes on when this connection is gone, and ends as soon
//!   as nobody wants them ([`Seeder::seed_with`]).
//! - An `unsubscribe` of the whole symbol ends its opening. Requests that were
//!   waiting are answered with `unsubscribed`, and a result that comes anyway
//!   is recognised by its id and dropped, which leaves the hub channel.
//!
//! Per connection and provider at most [`PARALLEL`] openings and as many seeds
//! run at once, so a long watchlist does not flood a provider, and one that
//! hangs does not take the places of the others.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use candela_model::{Instrument, Symbol, Timeframe};
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore, broadcast, mpsc},
    task::{AbortHandle, JoinError, JoinHandle, JoinSet},
};
use uuid::Uuid;

use super::{MAX_SYMBOLS, MAX_TIMEFRAMES, ServerMessage};
use crate::{
    AppState,
    error::{ApiError, ApiResult},
    market::{
        Resolved,
        databento::DATABENTO,
        hub::{HubEvent, Seeder, StreamStatus, Subscription},
        live::{LiveBars, Seed, SeedKind},
    },
};

/// Openings, and seeds, that run at once per connection and provider.
const PARALLEL: usize = 8;
/// Most requests per connection that wait for symbols to open. Every timeframe
/// of every symbol fits.
const MAX_WAITING: usize = 1000;

/// At most [`PARALLEL`] at a time of each name.
#[derive(Default)]
struct Permits(Mutex<HashMap<&'static str, Arc<Semaphore>>>);

impl Permits {
    async fn acquire(&self, name: &'static str) -> Option<OwnedSemaphorePermit> {
        let semaphore = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(name)
            .or_insert_with(|| Arc::new(Semaphore::new(PARALLEL)))
            .clone();
        // Never closed, so there is always a permit.
        semaphore.acquire_owned().await.ok()
    }
}

/// What the tasks of one connection share.
#[derive(Default)]
struct Limits {
    openings: Permits,
    seeds: Permits,
}

/// A symbol that is ready: its hub channel has been joined.
struct Opened {
    resolved: Resolved,
    instrument: Instrument,
    sub: Subscription,
    rx: broadcast::Receiver<HubEvent>,
}

/// Finds out who serves `symbol` for `user` and joins its channel.
async fn open(
    state: AppState,
    limits: Arc<Limits>,
    user: Uuid,
    symbol: Symbol,
) -> ApiResult<Opened> {
    // Only Databento's symbols ask the provider here; the rest is our database.
    let resolver = if symbol.provider() == DATABENTO {
        "resolve:databento"
    } else {
        "resolve"
    };
    loop {
        let resolved = {
            let _permit = limits.openings.acquire(resolver).await;
            state.market.resolve(&state.db, user, &symbol).await?
        };
        let instrument = {
            let _permit = limits.openings.acquire(resolved.provider.id()).await;
            resolved.provider.instrument(resolved.source.ticker()).await
        };
        match instrument {
            Ok(instrument) => {
                if let Some((sub, rx)) = state.market.join(&resolved, instrument.clone()) {
                    return Ok(Opened {
                        resolved,
                        instrument,
                        sub,
                        rx,
                    });
                }
            }
            Err(err) if state.market.is_current(&resolved) => return Err(err.into()),
            Err(_) => {}
        }
        tracing::debug!(%symbol, "keys changed while subscribing; starting over");
    }
}

/// A request about a symbol that is still opening.
enum Request {
    Subscribe {
        id: Option<u64>,
        /// As sent, for errors.
        symbol: String,
        timeframe: Option<Timeframe>,
    },
    Unsubscribe {
        id: Option<u64>,
        /// As sent.
        symbol: String,
        timeframe: Timeframe,
        /// As sent.
        raw_timeframe: String,
    },
}

struct Opening {
    /// Distinguishes it from other subscriptions of the same symbol.
    id: u64,
    task: AbortHandle,
    /// Oldest first; the first one started the task.
    waiting: Vec<Request>,
}

impl Drop for Opening {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct Open {
    /// As for [`Opening`].
    id: u64,
    resolved: Resolved,
    instrument: Instrument,
    sub: Subscription,
    forwarder: JoinHandle<()>,
}

impl Drop for Open {
    fn drop(&mut self) {
        self.forwarder.abort();
    }
}

enum Feed {
    Opening(Opening),
    Open(Box<Open>),
}

/// What a forwarder task hands to the connection.
enum Forward {
    Event(HubEvent),
    Lagged(u64),
    Closed,
}

/// See the module docs. Dropping it ends its tasks and leaves every channel.
pub(super) struct Feeds {
    state: AppState,
    limits: Arc<Limits>,
    /// Counted against [`MAX_SYMBOLS`], opening or open.
    feeds: HashMap<Symbol, Feed>,
    openings: JoinSet<(Symbol, u64, ApiResult<Opened>)>,
    next_id: u64,
    events_tx: mpsc::Sender<(Symbol, u64, Forward)>,
    events_rx: mpsc::Receiver<(Symbol, u64, Forward)>,
}

impl Feeds {
    pub(super) fn new(state: AppState) -> Self {
        let (events_tx, events_rx) = mpsc::channel(256);
        Self {
            state,
            limits: Arc::default(),
            feeds: HashMap::new(),
            openings: JoinSet::new(),
            next_id: 0,
            events_tx,
            events_rx,
        }
    }

    /// Waits until something is to be sent (perhaps nothing after all). May be
    /// cancelled.
    pub(super) async fn next(&mut self) -> Vec<ServerMessage> {
        tokio::select! {
            Some(done) = self.openings.join_next_with_id() => match done {
                Ok((_, (symbol, id, result))) => self.on_opened(&symbol, id, result),
                Err(err) => self.on_task_failed(&err),
            },
            Some((symbol, id, fwd)) = self.events_rx.recv() => {
                self.on_forward(symbol, id, fwd).into_iter().collect()
            }
        }
    }

    /// Handles a `subscribe`. `None`: the answer comes from [`Self::next`].
    pub(super) fn subscribe(
        &mut self,
        user: Uuid,
        id: Option<u64>,
        raw_symbol: String,
        raw_timeframe: Option<&str>,
    ) -> Option<ServerMessage> {
        let invalid = |raw_symbol: String, message: &str| {
            let mut e = ServerMessage::error(id, "validation_failed", message);
            if let ServerMessage::Error { symbol, .. } = &mut e {
                *symbol = Some(raw_symbol);
            }
            Some(e)
        };
        let Ok(symbol) = raw_symbol.parse::<Symbol>() else {
            return invalid(raw_symbol, "symbol: expected PROVIDER:TICKER");
        };
        let Ok(timeframe) = raw_timeframe.map(str::parse::<Timeframe>).transpose() else {
            return invalid(
                raw_symbol,
                "timeframe: expected Pine notation, e.g. 1, 60, 1D",
            );
        };
        if let Some(Feed::Open(open)) = self.feeds.get_mut(&symbol) {
            return Some(open.subscribe(&self.state, &self.limits, &symbol, id, timeframe));
        }
        if self.waiting() >= MAX_WAITING {
            return Some(too_many_waiting(id));
        }
        let request = Request::Subscribe {
            id,
            symbol: raw_symbol,
            timeframe,
        };
        if let Some(Feed::Opening(opening)) = self.feeds.get_mut(&symbol) {
            opening.waiting.push(request);
            return None;
        }
        if self.feeds.len() >= MAX_SYMBOLS {
            return Some(ServerMessage::error(
                id,
                "too_many_subscriptions",
                format!("at most {MAX_SYMBOLS} symbols per connection"),
            ));
        }
        self.next_id += 1;
        let feed_id = self.next_id;
        let opening = open(
            self.state.clone(),
            self.limits.clone(),
            user,
            symbol.clone(),
        );
        let name = symbol.clone();
        let task = self
            .openings
            .spawn(async move { (name, feed_id, opening.await) });
        self.feeds.insert(
            symbol,
            Feed::Opening(Opening {
                id: feed_id,
                task,
                waiting: vec![request],
            }),
        );
        None
    }

    /// Handles an `unsubscribe`: the answers to send now. None at all: they
    /// come from [`Self::next`].
    pub(super) fn unsubscribe(
        &mut self,
        id: Option<u64>,
        raw_symbol: String,
        raw_timeframe: Option<String>,
    ) -> Vec<ServerMessage> {
        let Ok(symbol) = raw_symbol.parse::<Symbol>() else {
            return vec![not_subscribed(id, raw_symbol)];
        };
        let Some(raw_timeframe) = raw_timeframe else {
            let mut out = match self.feeds.remove(&symbol) {
                None => return vec![not_subscribed(id, raw_symbol)],
                Some(Feed::Open(_)) => Vec::new(),
                Some(Feed::Opening(mut opening)) => std::mem::take(&mut opening.waiting)
                    .into_iter()
                    .map(|request| request.overtaken(&symbol))
                    .collect(),
            };
            out.push(ServerMessage::Unsubscribed {
                id,
                symbol: symbol.to_string(),
                timeframe: None,
            });
            return out;
        };
        let Ok(timeframe) = raw_timeframe.parse::<Timeframe>() else {
            return vec![not_subscribed(id, raw_symbol)];
        };
        if let Some(Feed::Opening(_)) = self.feeds.get(&symbol)
            && self.waiting() >= MAX_WAITING
        {
            return vec![too_many_waiting(id)];
        }
        match self.feeds.get_mut(&symbol) {
            None => vec![not_subscribed(id, raw_symbol)],
            Some(Feed::Open(open)) => {
                vec![open.unsubscribe(&symbol, id, raw_symbol, timeframe, raw_timeframe)]
            }
            Some(Feed::Opening(opening)) => {
                opening.waiting.push(Request::Unsubscribe {
                    id,
                    symbol: raw_symbol,
                    timeframe,
                    raw_timeframe,
                });
                Vec::new()
            }
        }
    }

    /// Requests that wait for a symbol to open.
    fn waiting(&self) -> usize {
        self.feeds
            .values()
            .map(|feed| match feed {
                Feed::Opening(opening) => opening.waiting.len(),
                Feed::Open(_) => 0,
            })
            .sum()
    }

    fn on_opened(
        &mut self,
        symbol: &Symbol,
        id: u64,
        result: ApiResult<Opened>,
    ) -> Vec<ServerMessage> {
        let waiting = match self.feeds.get_mut(symbol) {
            Some(Feed::Opening(opening)) if opening.id == id => {
                std::mem::take(&mut opening.waiting)
            }
            // Unsubscribed meanwhile; dropping the result leaves the channel.
            _ => return Vec::new(),
        };
        let opened = match result {
            Ok(opened) => opened,
            Err(err) => {
                self.feeds.remove(symbol);
                return waiting.into_iter().map(|r| r.refused(&err)).collect();
            }
        };
        let forwarder = tokio::spawn(forward(
            symbol.clone(),
            id,
            opened.rx,
            self.events_tx.clone(),
        ));
        let mut open = Box::new(Open {
            id,
            resolved: opened.resolved,
            instrument: opened.instrument,
            sub: opened.sub,
            forwarder,
        });
        let out = waiting
            .into_iter()
            .map(|request| match request {
                Request::Subscribe { id, timeframe, .. } => {
                    open.subscribe(&self.state, &self.limits, symbol, id, timeframe)
                }
                Request::Unsubscribe {
                    id,
                    symbol: raw_symbol,
                    timeframe,
                    raw_timeframe,
                } => open.unsubscribe(symbol, id, raw_symbol, timeframe, raw_timeframe),
            })
            .collect();
        self.feeds.insert(symbol.clone(), Feed::Open(open));
        out
    }

    /// An opening that was aborted, which nobody waits for, or that panicked.
    fn on_task_failed(&mut self, err: &JoinError) -> Vec<ServerMessage> {
        let failed = self.feeds.iter().find_map(|(symbol, feed)| match feed {
            Feed::Opening(o) if o.task.id() == err.id() => Some((symbol.clone(), o.id)),
            _ => None,
        });
        match failed {
            Some((symbol, id)) => {
                let err = ApiError::internal(anyhow::anyhow!("opening {symbol} failed: {err}"));
                self.on_opened(&symbol, id, Err(err))
            }
            None => Vec::new(),
        }
    }

    fn on_forward(&mut self, symbol: Symbol, id: u64, fwd: Forward) -> Option<ServerMessage> {
        let open = match self.feeds.get(&symbol) {
            Some(Feed::Open(open)) if open.id == id => open,
            _ => return None, // from an earlier subscription
        };
        let name = symbol.to_string();
        Some(match fwd {
            Forward::Event(HubEvent::Trade(tick)) => ServerMessage::Trade { symbol: name, tick },
            Forward::Event(HubEvent::Quote(quote)) => ServerMessage::Quote {
                symbol: name,
                quote,
            },
            Forward::Event(HubEvent::Bar {
                timeframe,
                bar,
                closed,
            }) => {
                if !open.sub.timeframes().contains(&timeframe) {
                    return None;
                }
                ServerMessage::Bar {
                    symbol: name,
                    timeframe: timeframe.to_string(),
                    bar,
                    closed,
                }
            }
            Forward::Event(HubEvent::Status(state)) => {
                if state == StreamStatus::Closed {
                    self.feeds.remove(&symbol);
                }
                ServerMessage::Status {
                    symbol: name,
                    state,
                }
            }
            Forward::Lagged(n) => ServerMessage::Error {
                id: None,
                code: "lagged",
                message: format!("{n} updates dropped: the connection is too slow"),
                symbol: Some(name),
                account: None,
            },
            Forward::Closed => {
                self.feeds.remove(&symbol);
                ServerMessage::Status {
                    symbol: name,
                    state: StreamStatus::Closed,
                }
            }
        })
    }
}

impl Request {
    /// The answer when an `unsubscribe` of the whole symbol came first.
    fn overtaken(self, symbol: &Symbol) -> ServerMessage {
        let (id, timeframe) = match self {
            Self::Subscribe { id, timeframe, .. } => (id, timeframe.map(|tf| tf.to_string())),
            Self::Unsubscribe {
                id, raw_timeframe, ..
            } => (id, Some(raw_timeframe)),
        };
        ServerMessage::Unsubscribed {
            id,
            symbol: symbol.to_string(),
            timeframe,
        }
    }

    /// The answer when the symbol could not be opened.
    fn refused(self, err: &ApiError) -> ServerMessage {
        match self {
            Self::Subscribe { id, symbol, .. } => ServerMessage::api_error(id, &symbol, err),
            Self::Unsubscribe { id, symbol, .. } => not_subscribed(id, symbol),
        }
    }
}

impl Open {
    fn subscribe(
        &mut self,
        state: &AppState,
        limits: &Arc<Limits>,
        symbol: &Symbol,
        id: Option<u64>,
        timeframe: Option<Timeframe>,
    ) -> ServerMessage {
        if let Some(tf) = timeframe
            && !self.sub.timeframes().contains(&tf)
        {
            if self.sub.timeframes().len() >= MAX_TIMEFRAMES {
                return ServerMessage::error(
                    id,
                    "too_many_subscriptions",
                    format!("at most {MAX_TIMEFRAMES} timeframes per symbol"),
                );
            }
            if let Some(seeder) = self.sub.add_timeframe(tf) {
                self.seed(state, limits, tf, seeder);
            }
        }
        ServerMessage::Subscribed {
            id,
            symbol: symbol.to_string(),
            source: self.resolved.source.to_string(),
            timeframe: timeframe.map(|tf| tf.to_string()),
            realtime: self.resolved.provider.capabilities().realtime,
        }
    }

    /// Loads the history that the bars of `timeframe` start from.
    fn seed(&self, state: &AppState, limits: &Arc<Limits>, timeframe: Timeframe, seeder: Seeder) {
        if LiveBars::seed_kind(timeframe) == SeedKind::None {
            seeder.seed(Seed::None);
            return;
        }
        let state = state.clone();
        let limits = limits.clone();
        let resolved = self.resolved.clone();
        let instrument = self.instrument.clone();
        // On its own: other connections may wait for these bars too.
        tokio::spawn(seeder.seed_with(async move {
            let _permit = limits.seeds.acquire(resolved.provider.id()).await;
            state
                .market
                .seed(&state.db, &resolved, &instrument, timeframe)
                .await
        }));
    }

    fn unsubscribe(
        &mut self,
        symbol: &Symbol,
        id: Option<u64>,
        raw_symbol: String,
        timeframe: Timeframe,
        raw_timeframe: String,
    ) -> ServerMessage {
        if !self.sub.timeframes().contains(&timeframe) {
            return not_subscribed(id, raw_symbol);
        }
        self.sub.remove_timeframe(timeframe);
        ServerMessage::Unsubscribed {
            id,
            symbol: symbol.to_string(),
            timeframe: Some(raw_timeframe),
        }
    }
}

fn not_subscribed(id: Option<u64>, raw_symbol: String) -> ServerMessage {
    ServerMessage::Error {
        id,
        code: "not_subscribed",
        message: "not subscribed".into(),
        symbol: Some(raw_symbol),
        account: None,
    }
}

fn too_many_waiting(id: Option<u64>) -> ServerMessage {
    ServerMessage::error(
        id,
        "too_many_subscriptions",
        format!("at most {MAX_WAITING} requests may wait for symbols to open"),
    )
}

/// Copies one channel's events into the connection's queue.
async fn forward(
    symbol: Symbol,
    id: u64,
    mut rx: broadcast::Receiver<HubEvent>,
    tx: mpsc::Sender<(Symbol, u64, Forward)>,
) {
    loop {
        let (fwd, last) = match rx.recv().await {
            Ok(event) => {
                let last = matches!(event, HubEvent::Status(StreamStatus::Closed));
                (Forward::Event(event), last)
            }
            Err(broadcast::error::RecvError::Lagged(n)) => (Forward::Lagged(n), false),
            Err(broadcast::error::RecvError::Closed) => (Forward::Closed, true),
        };
        if tx.send((symbol.clone(), id, fwd)).await.is_err() || last {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use candela_market::Provider;
    use candela_model::{InstrumentKind, Session, Timezone};
    use serde_json::{Value, json};
    use sqlx::postgres::PgPoolOptions;

    use super::*;
    use crate::{
        AuthQuotas, Config, Mailer,
        market::{
            databento::Relay,
            hub::HubConfig,
            providers::{Credentials, KeyEnvironment, ProviderFactory},
        },
    };

    const SYMBOL: &str = "BINANCE:BTCUSDT";

    /// Knows every symbol at once and never sends a price.
    struct Instant;

    impl ProviderFactory for Instant {
        fn shared(&self, _id: &str) -> Option<Arc<dyn Provider>> {
            Some(Arc::new(Relay {
                instrument: Instrument {
                    symbol: SYMBOL.parse().unwrap(),
                    name: "Bitcoin".into(),
                    kind: InstrumentKind::Crypto,
                    exchange: "BINANCE".into(),
                    currency: "USDT".into(),
                    base_currency: None,
                    tick_size: 0.01,
                    timezone: Timezone::UTC,
                    session: Session::always(),
                },
                companion: None,
            }))
        }

        fn keyed(
            &self,
            _id: &str,
            _credentials: &Credentials,
            _environment: KeyEnvironment,
        ) -> Option<Arc<dyn Provider>> {
            None
        }
    }

    struct DataDir(std::path::PathBuf);

    impl DataDir {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!("candela-feeds-{}", Uuid::new_v4())))
        }
    }

    impl Drop for DataDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// No database: Binance symbols do not need one.
    fn feeds(data_dir: &DataDir) -> Feeds {
        let config = Config::from_lookup(|key| {
            Some(match key {
                "CANDELA_PUBLIC_URL" => "https://candela.test".into(),
                "DATABASE_URL" => "postgres://127.0.0.1:9/none".into(),
                "CANDELA_JWT_SECRET" => "0123456789abcdef0123456789abcdef".into(),
                "CANDELA_SECRET_KEY" => "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=".into(),
                "CANDELA_DATA_DIR" => data_dir.0.to_string_lossy().into_owned(),
                _ => return None,
            })
        })
        .unwrap();
        let pool = PgPoolOptions::new()
            .connect_lazy("postgres://127.0.0.1:9/none")
            .unwrap();
        let state = AppState::with_providers(
            config,
            pool,
            Mailer::Capture(Arc::default()),
            AuthQuotas::unlimited(),
            Arc::new(Instant),
            HubConfig::default(),
        )
        .unwrap();
        Feeds::new(state)
    }

    fn json(messages: &[ServerMessage]) -> Vec<Value> {
        messages
            .iter()
            .map(|m| serde_json::to_value(m).unwrap())
            .collect()
    }

    /// Subscribes and waits until the opening is done, without looking at its
    /// result. The task does not pause between joining the channel and its
    /// end, and these tests have one thread.
    async fn subscribe_unseen(feeds: &mut Feeds, id: u64) {
        assert!(
            feeds
                .subscribe(Uuid::nil(), Some(id), SYMBOL.into(), None)
                .is_none()
        );
        while feeds.state.market.hub.counts() != (1, 1) {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn a_result_that_comes_after_unsubscribe_is_dropped() {
        let dir = DataDir::new();
        let mut feeds = feeds(&dir);
        subscribe_unseen(&mut feeds, 1).await;
        let answers = feeds.unsubscribe(Some(2), SYMBOL.into(), None);
        assert_eq!(
            json(&answers),
            [
                json!({ "type": "unsubscribed", "id": 1, "symbol": SYMBOL }),
                json!({ "type": "unsubscribed", "id": 2, "symbol": SYMBOL }),
            ]
        );
        assert!(feeds.next().await.is_empty(), "no second answer");
        assert!(feeds.feeds.is_empty());
        assert_eq!(feeds.state.market.hub.counts(), (0, 0));
    }

    #[tokio::test]
    async fn an_outdated_result_does_not_answer_a_new_subscription() {
        let dir = DataDir::new();
        let mut feeds = feeds(&dir);
        subscribe_unseen(&mut feeds, 1).await;
        feeds.unsubscribe(Some(2), SYMBOL.into(), None);
        assert!(
            feeds
                .subscribe(Uuid::nil(), Some(3), SYMBOL.into(), None)
                .is_none()
        );
        // The first result is there already, the second is not.
        assert!(feeds.next().await.is_empty(), "the outdated result");
        let answers = json(&feeds.next().await);
        assert_eq!(answers.len(), 1);
        assert_eq!(answers[0]["type"], "subscribed");
        assert_eq!(answers[0]["id"], 3);
        assert_eq!(feeds.state.market.hub.counts(), (1, 1));
        drop(feeds.unsubscribe(Some(4), SYMBOL.into(), None));
        assert_eq!(feeds.state.market.hub.counts(), (0, 0));
    }
}
