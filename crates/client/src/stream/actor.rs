//! The task that owns the socket. The behaviour is that of the web app's
//! `apps/web/src/market/stream.ts`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use candela_model::{Symbol, Timeframe};
use futures_util::future::BoxFuture;
use futures_util::{FutureExt, SinkExt, StreamExt};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{Instant, sleep_until, timeout};
use tokio_tungstenite::tungstenite::Message;

use super::protocol::{ClientMessage, ServerMessage};
use super::socket::{self, Socket};
use super::topics::{Notice, Topic};
use super::{ConnectionState, MarketEvent, StreamStatus, Timing};
use crate::error::ErrorCode;
use crate::events::Queue;
use crate::market::Realtime;
use crate::session::{AccessToken, Session, SessionCounters};
use crate::token::Secret;
use crate::{Error, Result};

/// Close code for a missing, invalid or expired token.
const CLOSE_UNAUTHORIZED: u16 = 4401;

/// From the handles to the task.
pub(super) enum Command {
    Add {
        symbol: Symbol,
        listener: Listener,
    },
    Remove {
        symbol: Symbol,
        id: u64,
    },
    AddTopic {
        topic: Topic,
        listener: TopicListener,
    },
    RemoveTopic {
        topic: Topic,
        id: u64,
    },
    Wake,
    ShutDown(oneshot::Sender<()>),
}

/// One `MarketSubscription`.
pub(super) struct Listener {
    id: u64,
    timeframe: Option<Timeframe>,
    queue: Arc<Queue<MarketEvent>>,
    /// Sessions that had ended when it subscribed; it dies with the next one.
    ended: u64,
    /// A live socket was lost since it subscribed.
    missed: bool,
}

impl Listener {
    pub(super) fn new(
        id: u64,
        timeframe: Option<Timeframe>,
        queue: Arc<Queue<MarketEvent>>,
        ended: u64,
    ) -> Self {
        Self {
            id,
            timeframe,
            queue,
            ended,
            missed: false,
        }
    }
}

/// One `TopicSubscription`.
pub(super) struct TopicListener {
    id: u64,
    queue: Arc<Queue<Notice>>,
    /// As for [`Listener`].
    ended: u64,
}

impl TopicListener {
    pub(super) fn new(id: u64, queue: Arc<Queue<Notice>>, ended: u64) -> Self {
        Self { id, queue, ended }
    }
}

/// Everything about one topic.
#[derive(Default)]
struct Subject {
    listeners: Vec<TopicListener>,
    /// The server accepted it on this connection.
    accepted: bool,
}

impl Subject {
    fn tell(&self, notice: &Notice) {
        for listener in &self.listeners {
            listener.queue.push(notice.clone());
        }
    }
}

/// What a request on the socket asked for.
enum Asked {
    Feed(Symbol, Option<Timeframe>),
    Topic(Topic),
}

/// One subscription on the server: a symbol's trades (`None`) or one timeframe.
#[derive(Default)]
struct Feed {
    /// The server refused it; the next listener asks again.
    refused: bool,
    /// The server's answer, for listeners that come later.
    accepted: Option<(Symbol, Realtime)>,
}

/// Everything about one symbol.
#[derive(Default)]
struct Market {
    listeners: Vec<Listener>,
    feeds: HashMap<Option<Timeframe>, Feed>,
    status: Option<StreamStatus>,
}

impl Market {
    /// Sends `event` to the listeners of one timeframe, or of all (`None`).
    fn tell(&self, timeframe: Option<Option<Timeframe>>, event: &MarketEvent) {
        for listener in &self.listeners {
            if timeframe.is_none_or(|tf| tf == listener.timeframe) {
                listener.queue.push(event.clone());
            }
        }
    }
}

/// What woke the task up besides the socket.
enum Signal {
    /// A subscription came or went.
    Changed,
    Wake,
    /// The user signed in or out.
    Session,
    Stop,
}

/// Why a connection ended.
enum End {
    Stop,
    /// Nobody needs it, or it belonged to the user before.
    Unneeded,
    /// There is no session to connect with.
    SignedOut,
    Lost {
        /// The server refused the token.
        rejected: bool,
        /// Seconds the server asked to wait.
        retry_after: Option<u64>,
    },
}

const LOST: End = End::Lost {
    rejected: false,
    retry_after: None,
};

pub(super) struct Actor {
    session: Arc<Session>,
    tls: Arc<rustls::ClientConfig>,
    commands: mpsc::UnboundedReceiver<Command>,
    counters: watch::Receiver<SessionCounters>,
    ended: u64,
    state: watch::Sender<ConnectionState>,
    timing: Timing,
    markets: HashMap<Symbol, Market>,
    topics: HashMap<Topic, Subject>,
    /// `subscribe` messages without an answer.
    requests: HashMap<u64, Asked>,
    next_id: u64,
    /// Signed in on the socket: only then are messages queued for it.
    live: bool,
    outbox: VecDeque<ClientMessage>,
    backoff: Duration,
    /// Whoever asked for the shutdown.
    finished: Option<oneshot::Sender<()>>,
}

impl Actor {
    pub(super) fn new(
        session: Arc<Session>,
        tls: Arc<rustls::ClientConfig>,
        commands: mpsc::UnboundedReceiver<Command>,
        state: watch::Sender<ConnectionState>,
        timing: Timing,
    ) -> Self {
        let counters = session.counters();
        let ended = counters.borrow().ended;
        Self {
            session,
            tls,
            commands,
            counters,
            ended,
            state,
            timing,
            markets: HashMap::new(),
            topics: HashMap::new(),
            requests: HashMap::new(),
            next_id: 1,
            live: false,
            outbox: VecDeque::new(),
            backoff: timing.backoff_min,
            finished: None,
        }
    }

    pub(super) async fn run(mut self) {
        self.serve().await;
        // Subscriptions made from now on end at once.
        self.commands.close();
        while let Some(command) = self.commands.recv().await {
            match command {
                Command::Add { listener, .. } => listener.queue.close(),
                Command::AddTopic { listener, .. } => listener.queue.close(),
                Command::ShutDown(done) => {
                    let _ = done.send(());
                }
                Command::Remove { .. } | Command::RemoveTopic { .. } | Command::Wake => {}
            }
        }
        self.close_listeners(u64::MAX);
        if let Some(done) = self.finished.take() {
            let _ = done.send(());
        }
    }

    async fn serve(&mut self) {
        // The token was refused, and no connection has worked since.
        let mut rejected_before = false;
        loop {
            if self.is_unused() {
                self.show(ConnectionState::Idle);
                if let Signal::Stop = self.signal().await {
                    return;
                }
                continue;
            }
            let end = self.connection(&mut rejected_before).await;
            if self.live {
                self.live = false;
                for market in self.markets.values_mut() {
                    market.status = None;
                    for listener in &mut market.listeners {
                        listener.missed = true;
                    }
                }
            }
            self.outbox.clear();
            self.requests.clear();
            for market in self.markets.values_mut() {
                for feed in market.feeds.values_mut() {
                    *feed = Feed::default();
                }
            }
            for subject in self.topics.values_mut() {
                subject.accepted = false;
            }
            let go_on = match end {
                End::Stop => false,
                End::Unneeded => true,
                End::SignedOut => {
                    self.show(ConnectionState::Offline);
                    self.pause(None).await
                }
                End::Lost {
                    rejected,
                    retry_after,
                } => {
                    self.show(ConnectionState::Offline);
                    // An expired token is normal after a sleep: a fresh one is
                    // likely to work at once.
                    let delay = if rejected && !rejected_before {
                        self.timing.rejected
                    } else {
                        let wait = self.backoff;
                        self.backoff = (wait * 2).min(self.timing.backoff_max);
                        wait.max(Duration::from_secs(retry_after.unwrap_or(0)))
                    };
                    rejected_before |= rejected;
                    self.pause(Some(delay)).await
                }
            };
            if !go_on {
                return;
            }
        }
    }

    fn show(&self, state: ConnectionState) {
        self.state.send_if_modified(|current| {
            let changed = *current != state;
            *current = state;
            changed
        });
    }

    /// Nobody needs a connection.
    fn is_unused(&self) -> bool {
        self.markets.is_empty() && self.topics.is_empty()
    }

    /// Waits before the next attempt: for `delay`, or without one until something
    /// changes. False: stop.
    async fn pause(&mut self, delay: Option<Duration>) -> bool {
        let until = delay.map(|delay| Instant::now() + delay);
        loop {
            let signal = tokio::select! {
                () = sleep_until(until.unwrap_or_else(Instant::now)), if until.is_some() => return true,
                signal = self.signal() => signal,
            };
            match signal {
                Signal::Stop => return false,
                Signal::Wake | Signal::Session => return true,
                Signal::Changed if until.is_none() || self.is_unused() => return true,
                Signal::Changed => {}
            }
        }
    }

    /// Waits for a command or a change of the session and applies it. May be
    /// cancelled while it waits.
    async fn signal(&mut self) -> Signal {
        tokio::select! {
            // The session first: a listener of the next user must not meet the
            // connection of the one before.
            biased;
            changed = self.counters.changed() => {
                if changed.is_err() {
                    return Signal::Stop;
                }
                let ended = self.counters.borrow_and_update().ended;
                if ended != self.ended {
                    self.ended = ended;
                    self.close_listeners(ended);
                }
                Signal::Session
            }
            command = self.commands.recv() => match command {
                Some(Command::Add { symbol, listener }) => {
                    if listener.ended < self.ended {
                        listener.queue.close();
                    } else {
                        self.add(symbol, listener);
                    }
                    Signal::Changed
                }
                Some(Command::Remove { symbol, id }) => {
                    self.remove(&symbol, id);
                    Signal::Changed
                }
                Some(Command::AddTopic { topic, listener }) => {
                    if listener.ended < self.ended {
                        listener.queue.close();
                    } else {
                        self.add_topic(topic, listener);
                    }
                    Signal::Changed
                }
                Some(Command::RemoveTopic { topic, id }) => {
                    self.remove_topic(&topic, id);
                    Signal::Changed
                }
                Some(Command::Wake) => Signal::Wake,
                Some(Command::ShutDown(done)) => {
                    self.finished = Some(done);
                    Signal::Stop
                }
                // Every handle is gone.
                None => Signal::Stop,
            },
        }
    }

    // ---- Subscriptions ----

    fn add(&mut self, symbol: Symbol, listener: Listener) {
        if listener.ended < self.counters.borrow().ended {
            listener.queue.close();
            return;
        }
        let timeframe = listener.timeframe;
        let market = self.markets.entry(symbol.clone()).or_default();
        let ask = match market.feeds.get_mut(&timeframe) {
            None => {
                market.feeds.insert(timeframe, Feed::default());
                true
            }
            Some(feed) => {
                if let Some((source, realtime)) = &feed.accepted {
                    listener.queue.push(MarketEvent::Subscribed {
                        source: source.clone(),
                        realtime: *realtime,
                    });
                }
                std::mem::take(&mut feed.refused)
            }
        };
        if let Some(status) = market.status {
            listener.queue.push(MarketEvent::Status { status });
        }
        market.listeners.push(listener);
        if ask {
            self.ask(symbol, timeframe);
        }
    }

    fn remove(&mut self, symbol: &Symbol, id: u64) {
        let Some(market) = self.markets.get_mut(symbol) else {
            return;
        };
        let Some(at) = market.listeners.iter().position(|l| l.id == id) else {
            return;
        };
        let timeframe = market.listeners.swap_remove(at).timeframe;
        if market.listeners.iter().any(|l| l.timeframe == timeframe) {
            return;
        }
        market.feeds.remove(&timeframe);
        if market.listeners.is_empty() {
            // Drops the trades and every timeframe at once.
            self.markets.remove(symbol);
            self.unsubscribe(symbol, None);
        } else if timeframe.is_some() {
            self.unsubscribe(symbol, timeframe);
        }
        // A subscription to the trades alone that ends while timeframes remain
        // needs no message: they keep delivering trades.
    }

    fn unsubscribe(&mut self, symbol: &Symbol, timeframe: Option<Timeframe>) {
        if !self.live {
            return;
        }
        let id = self.id();
        self.outbox.push_back(ClientMessage::Unsubscribe {
            id,
            symbol: symbol.clone(),
            timeframe,
        });
    }

    /// Asks the server for a feed; before the sign-in it waits for `ready`.
    fn ask(&mut self, symbol: Symbol, timeframe: Option<Timeframe>) {
        if !self.live {
            return;
        }
        let id = self.id();
        self.requests
            .insert(id, Asked::Feed(symbol.clone(), timeframe));
        self.outbox.push_back(ClientMessage::Subscribe {
            id,
            symbol,
            timeframe,
        });
    }

    fn add_topic(&mut self, topic: Topic, listener: TopicListener) {
        if listener.ended < self.counters.borrow().ended {
            listener.queue.close();
            return;
        }
        let first = !self.topics.contains_key(&topic);
        let subject = self.topics.entry(topic.clone()).or_default();
        // The server answers a repeated subscription to an account with its state,
        // which a new listener needs.
        let ask = first || matches!(topic, Topic::Account(_));
        if !ask && subject.accepted {
            listener.queue.push(Notice::Subscribed);
        }
        subject.listeners.push(listener);
        if ask {
            self.ask_topic(topic);
        }
    }

    fn remove_topic(&mut self, topic: &Topic, id: u64) {
        let Some(subject) = self.topics.get_mut(topic) else {
            return;
        };
        subject.listeners.retain(|l| l.id != id);
        if !subject.listeners.is_empty() {
            return;
        }
        self.topics.remove(topic);
        if self.live {
            let id = self.id();
            self.outbox.push_back(match topic.clone() {
                Topic::Account(account) => ClientMessage::AccountUnsubscribe { id, account },
                Topic::Alerts => ClientMessage::AlertsUnsubscribe { id },
                Topic::Drawings => ClientMessage::DrawingsUnsubscribe { id },
                Topic::Scripts => ClientMessage::ScriptsUnsubscribe { id },
                Topic::Workspace => ClientMessage::WorkspaceUnsubscribe { id },
            });
        }
    }

    fn ask_topic(&mut self, topic: Topic) {
        if !self.live {
            return;
        }
        let id = self.id();
        self.outbox.push_back(match topic.clone() {
            Topic::Account(account) => ClientMessage::AccountSubscribe { id, account },
            Topic::Alerts => ClientMessage::AlertsSubscribe { id },
            Topic::Drawings => ClientMessage::DrawingsSubscribe { id },
            Topic::Scripts => ClientMessage::ScriptsSubscribe { id },
            Topic::Workspace => ClientMessage::WorkspaceSubscribe { id },
        });
        self.requests.insert(id, Asked::Topic(topic));
    }

    fn id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Ends the listeners of sessions before the `ended`th end.
    fn close_listeners(&mut self, ended: u64) {
        self.markets.retain(|_, market| {
            market.listeners.retain(|listener| {
                let keep = listener.ended >= ended;
                if !keep {
                    listener.queue.close();
                }
                keep
            });
            let used: HashSet<_> = market.listeners.iter().map(|l| l.timeframe).collect();
            market.feeds.retain(|timeframe, _| used.contains(timeframe));
            !market.listeners.is_empty()
        });
        self.topics.retain(|_, subject| {
            subject.listeners.retain(|listener| {
                let keep = listener.ended >= ended;
                if !keep {
                    listener.queue.close();
                }
                keep
            });
            !subject.listeners.is_empty()
        });
    }

    // ---- Connection ----

    async fn connection(&mut self, rejected_before: &mut bool) -> End {
        self.show(ConnectionState::Connecting);
        // The listeners' session, not a newer one that `signal` has not seen yet.
        let user = self.ended;
        let mut opening = open(
            Arc::clone(&self.session),
            user,
            Arc::clone(&self.tls),
            self.timing,
        )
        .boxed();
        let (mut socket, access) = loop {
            tokio::select! {
                opened = &mut opening => match opened {
                    Ok(opened) => break opened,
                    Err(Error::NotSignedIn) => return End::SignedOut,
                    Err(Error::ShutDown) => return End::Stop,
                    Err(err) => {
                        tracing::debug!(error = %err, "the live connection failed");
                        return End::Lost {
                            rejected: false,
                            retry_after: err.retry_after_secs(),
                        };
                    }
                },
                signal = self.signal() => match signal {
                    Signal::Stop => return End::Stop,
                    _ if self.is_unused() || self.is_over(user) => return End::Unneeded,
                    _ => {}
                },
            }
        };
        let end = self.talk(&mut socket, access, user, rejected_before).await;
        if !matches!(end, End::Lost { .. }) {
            // Says goodbye, but does not wait long for a dead peer.
            let _ = timeout(Duration::from_secs(1), socket.close(None)).await;
        }
        end
    }

    /// Whether the session a connection was opened for has ended.
    fn is_over(&self, user: u64) -> bool {
        self.ended != user
    }

    async fn talk(
        &mut self,
        socket: &mut Socket,
        access: AccessToken,
        user: u64,
        rejected_before: &mut bool,
    ) -> End {
        let timing = self.timing;
        let ready_until = Instant::now() + timing.patience;
        let mut heard = Instant::now();
        let mut allowed_silence = timing.silence;
        let mut reauth_at = Instant::now() + self.reauth_in(&access);
        let mut token = access.token;
        let mut reauth: Option<BoxFuture<'static, Result<AccessToken>>> = None;
        let mut unused_since: Option<Instant> = None;
        let mut rejected = false;

        loop {
            while let Some(message) = self.outbox.pop_front() {
                if send(socket, &message, timing.patience).await.is_err() {
                    return LOST;
                }
            }
            if !self.is_unused() {
                unused_since = None;
            } else if unused_since.is_none() {
                unused_since = Some(Instant::now());
            }
            let close_at = unused_since.unwrap_or_else(Instant::now) + timing.linger;

            tokio::select! {
                frame = socket.next() => {
                    heard = Instant::now();
                    allowed_silence = timing.silence;
                    match frame {
                        Some(Ok(Message::Text(text))) => {
                            match serde_json::from_str::<ServerMessage>(text.as_str()) {
                                Ok(ServerMessage::Ready {}) => {
                                    *rejected_before = false;
                                    self.on_ready();
                                }
                                Ok(ServerMessage::Error { code, .. })
                                    if code == "token_expired" || code == "unauthorized" =>
                                {
                                    rejected = true;
                                }
                                Ok(message) => self.on_message(message),
                                Err(err) => {
                                    tracing::debug!(error = %err, "unreadable live message");
                                }
                            }
                        }
                        Some(Ok(Message::Close(frame))) => {
                            rejected |= frame.is_some_and(|f| u16::from(f.code) == CLOSE_UNAUTHORIZED);
                            return self.lost(rejected, &token);
                        }
                        Some(Ok(_)) => {} // Pings are answered by the library.
                        Some(Err(_)) | None => return self.lost(rejected, &token),
                    }
                }
                signal = self.signal() => match signal {
                    Signal::Stop => return End::Stop,
                    _ if self.is_over(user) => return End::Unneeded,
                    Signal::Wake => {
                        if timeout(timing.patience, socket.send(Message::Ping(Vec::new().into())))
                            .await
                            .is_ok_and(|sent| sent.is_ok())
                        {
                            heard = Instant::now();
                            allowed_silence = timing.probe;
                        } else {
                            return LOST;
                        }
                    }
                    Signal::Changed | Signal::Session => {}
                },
                fresh = wait_for(&mut reauth), if reauth.is_some() => {
                    reauth = None;
                    match fresh {
                        Ok(access) => {
                            reauth_at = Instant::now() + self.reauth_in(&access);
                            token = access.token.clone();
                            self.outbox.push_back(ClientMessage::Auth { token: access.token });
                        }
                        // Signed out: the session's signal comes too. Else the
                        // server closes in time if it never works.
                        Err(_) => reauth_at = Instant::now() + timing.reauth_min,
                    }
                }
                () = sleep_until(reauth_at), if reauth.is_none() => {
                    let session = Arc::clone(&self.session);
                    let margin = fresh_margin(timing);
                    let ended = user;
                    reauth = Some(async move { session.access_token(ended, margin).await }.boxed());
                }
                () = sleep_until(ready_until), if !self.live => return LOST,
                () = sleep_until(heard + allowed_silence) => return LOST,
                () = sleep_until(close_at), if unused_since.is_some() => return End::Unneeded,
            }
        }
    }

    fn lost(&self, rejected: bool, token: &Secret) -> End {
        if rejected {
            self.session.reject(token);
        }
        End::Lost {
            rejected,
            retry_after: None,
        }
    }

    /// When to send the next token. From the token's own lifetime rather than
    /// the server's `expires_at`, so a wrong clock on this side does no harm.
    fn reauth_in(&self, access: &AccessToken) -> Duration {
        access
            .remaining
            .saturating_sub(self.timing.reauth_margin)
            .max(self.timing.reauth_min)
    }

    fn on_ready(&mut self) {
        if self.live {
            return; // The answer to a later `auth`.
        }
        self.live = true;
        self.backoff = self.timing.backoff_min;
        self.show(ConnectionState::Live);
        let feeds: Vec<_> = self
            .markets
            .iter()
            .flat_map(|(symbol, market)| market.feeds.keys().map(|tf| (symbol.clone(), *tf)))
            .collect();
        for (symbol, timeframe) in feeds {
            self.ask(symbol, timeframe);
        }
        let topics: Vec<_> = self.topics.keys().cloned().collect();
        for topic in topics {
            self.ask_topic(topic);
        }
        for listener in self.markets.values_mut().flat_map(|m| &mut m.listeners) {
            if std::mem::take(&mut listener.missed) {
                listener.queue.push(MarketEvent::Lagged);
            }
        }
    }

    fn on_message(&mut self, message: ServerMessage) {
        match message {
            ServerMessage::Subscribed {
                id,
                symbol,
                source,
                timeframe,
                realtime,
            } => {
                if let Some(id) = id {
                    self.requests.remove(&id);
                }
                if let Some(market) = self.markets.get_mut(&symbol)
                    && let Some(feed) = market.feeds.get_mut(&timeframe)
                {
                    feed.refused = false;
                    feed.accepted = Some((source.clone(), realtime));
                    let event = MarketEvent::Subscribed { source, realtime };
                    market.tell(Some(timeframe), &event);
                }
            }
            ServerMessage::Trade { symbol, tick } => {
                self.tell(&symbol, None, &MarketEvent::Trade { tick });
            }
            ServerMessage::Quote { symbol, quote } => {
                self.tell(&symbol, None, &MarketEvent::Quote { quote });
            }
            ServerMessage::Bar {
                symbol,
                timeframe,
                bar,
                closed,
            } => {
                let event = MarketEvent::Bar { bar, closed };
                self.tell(&symbol, Some(Some(timeframe)), &event);
            }
            ServerMessage::Status { symbol, state } => {
                let Some(market) = self.markets.get_mut(&symbol) else {
                    return;
                };
                market.status = Some(state);
                market.tell(None, &MarketEvent::Status { status: state });
                if state == StreamStatus::Closed {
                    // The user's keys changed: subscribe again with the new ones.
                    let feeds: Vec<_> = market.feeds.keys().copied().collect();
                    for timeframe in feeds {
                        self.ask(symbol.clone(), timeframe);
                    }
                }
            }
            ServerMessage::AccountSubscribed { id }
            | ServerMessage::AlertsSubscribed { id }
            | ServerMessage::DrawingsSubscribed { id }
            | ServerMessage::ScriptsSubscribed { id }
            | ServerMessage::WorkspaceSubscribed { id } => {
                if let Some(Asked::Topic(topic)) = id.and_then(|id| self.requests.remove(&id))
                    && let Some(subject) = self.topics.get_mut(&topic)
                {
                    subject.accepted = true;
                    subject.tell(&Notice::Subscribed);
                }
            }
            ServerMessage::Account { account } => {
                let topic = Topic::Account(account.id.clone());
                self.tell_topic(&topic, &Notice::Account(account));
            }
            ServerMessage::AccountEvents { account, events } => {
                self.tell_topic(&Topic::Account(account), &Notice::AccountEvents(events));
            }
            ServerMessage::AccountDeleted { account } => {
                if let Some(subject) = self.topics.remove(&Topic::Account(account)) {
                    subject.tell(&Notice::AccountDeleted);
                    for listener in subject.listeners {
                        listener.queue.close();
                    }
                }
            }
            ServerMessage::AlertTriggered { trigger } => {
                self.tell_topic(&Topic::Alerts, &Notice::AlertTriggered(trigger));
            }
            ServerMessage::AlertState { alert } => {
                self.tell_topic(&Topic::Alerts, &Notice::AlertState(alert));
            }
            ServerMessage::AlertDeleted { alert_id } => {
                self.tell_topic(&Topic::Alerts, &Notice::AlertDeleted(alert_id));
            }
            ServerMessage::DrawingsChanged { symbol, version } => {
                let notice = Notice::Document {
                    key: symbol,
                    version,
                    deleted: false,
                };
                self.tell_topic(&Topic::Drawings, &notice);
            }
            ServerMessage::ScriptsChanged {
                id,
                version,
                deleted,
            } => {
                let notice = Notice::Document {
                    key: id,
                    version,
                    deleted,
                };
                self.tell_topic(&Topic::Scripts, &notice);
            }
            ServerMessage::WorkspaceChanged {
                kind,
                id,
                version,
                deleted,
            } => {
                let notice = Notice::Document {
                    key: format!("{kind}/{id}"),
                    version,
                    deleted,
                };
                self.tell_topic(&Topic::Workspace, &notice);
            }
            ServerMessage::WorkspaceLagged {} => {
                self.tell_topic(&Topic::Workspace, &Notice::Lagged);
            }
            ServerMessage::AlertsLagged {} => self.tell_topic(&Topic::Alerts, &Notice::Lagged),
            ServerMessage::DrawingsLagged {} => self.tell_topic(&Topic::Drawings, &Notice::Lagged),
            ServerMessage::ScriptsLagged {} => self.tell_topic(&Topic::Scripts, &Notice::Lagged),
            ServerMessage::Error {
                id,
                code,
                message,
                symbol,
            } => self.on_error(id, &code, message, symbol),
            ServerMessage::Ready {} | ServerMessage::Other => {}
        }
    }

    fn on_error(&mut self, id: Option<u64>, code: &str, message: String, symbol: Option<String>) {
        let code = ErrorCode::from_code(code);
        if code == ErrorCode::Lagged {
            for market in self.markets.values() {
                market.tell(None, &MarketEvent::Lagged);
            }
            // The server does not say what was dropped; it may be account events.
            for (topic, subject) in &self.topics {
                if matches!(topic, Topic::Account(_)) {
                    subject.tell(&Notice::Lagged);
                }
            }
            return;
        }
        if let Some(id) = id {
            match self.requests.remove(&id) {
                Some(Asked::Feed(symbol, timeframe)) => {
                    let Some(market) = self.markets.get_mut(&symbol) else {
                        return;
                    };
                    if let Some(feed) = market.feeds.get_mut(&timeframe) {
                        feed.refused = true;
                        feed.accepted = None;
                    }
                    market.tell(Some(timeframe), &MarketEvent::Error { code, message });
                }
                Some(Asked::Topic(topic)) => {
                    self.tell_topic(&topic, &Notice::Refused { code, message });
                }
                // It answers an `unsubscribe`: nobody listens.
                None => {}
            }
            return;
        }
        let event = MarketEvent::Error { code, message };
        if let Some(symbol) = symbol.and_then(|s| s.parse().ok()) {
            self.tell(&symbol, None, &event);
        }
    }

    fn tell_topic(&self, topic: &Topic, notice: &Notice) {
        if let Some(subject) = self.topics.get(topic) {
            subject.tell(notice);
        }
    }

    fn tell(&self, symbol: &Symbol, timeframe: Option<Option<Timeframe>>, event: &MarketEvent) {
        if let Some(market) = self.markets.get(symbol) {
            market.tell(timeframe, event);
        }
    }
}

/// The result of a refresh under way; never without one.
async fn wait_for(
    reauth: &mut Option<BoxFuture<'static, Result<AccessToken>>>,
) -> Result<AccessToken> {
    match reauth {
        Some(refresh) => refresh.await,
        None => futures_util::future::pending().await,
    }
}

/// A token for the socket has to outlast the time before the next `auth`.
fn fresh_margin(timing: Timing) -> Duration {
    timing.reauth_margin + timing.reauth_margin / 2
}

/// Connects and sends the token of the session `ended`.
async fn open(
    session: Arc<Session>,
    ended: u64,
    tls: Arc<rustls::ClientConfig>,
    timing: Timing,
) -> Result<(Socket, AccessToken)> {
    let access = session.access_token(ended, fresh_margin(timing)).await?;
    let connecting = socket::connect(session.http().server(), tls);
    let mut socket = timeout(timing.patience, connecting)
        .await
        .map_err(|_| Error::Timeout)??;
    let auth = ClientMessage::Auth {
        token: access.token.clone(),
    };
    send(&mut socket, &auth, timing.patience).await?;
    Ok((socket, access))
}

async fn send(socket: &mut Socket, message: &ClientMessage, patience: Duration) -> Result<()> {
    let text = serde_json::to_string(message).map_err(Error::network)?;
    timeout(patience, socket.send(Message::Text(text.into())))
        .await
        .map_err(|_| Error::Timeout)?
        .map_err(Error::network)
}
