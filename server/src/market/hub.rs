//! Real-time fan-out: one upstream subscription per symbol, shared by every
//! WebSocket client that watches it.
//!
//! - A **channel** is one symbol as seen by one *owner*: [`Owner::Shared`] for
//!   keyless providers (all users share the data), or one user for keyed
//!   providers (Alpaca data is fetched with, and only sent to, the key's
//!   owner). Each channel is a `broadcast` channel with a subscriber count and
//!   reference counts per bar timeframe.
//! - A **group** is one upstream connection, run by its own task. Shared
//!   providers get one group per symbol; keyed providers get one group per
//!   user and provider that multiplexes all of that user's symbols, because
//!   Alpaca allows a single stream connection per key.
//! - When the last subscriber of a channel leaves, its ticker is removed from
//!   the group; when a group has no tickers left, its task ends and the
//!   upstream connection is dropped.
//! - The first subscriber of a timeframe gets a [`Seeder`] and with it the
//!   duty to bring the history its bars start from; the others wait for the
//!   same seed. A `Seeder` that is dropped instead starts the bars without
//!   history, so nobody waits forever.
//! - Upstream streams that end or fail are re-subscribed with exponential
//!   backoff; subscribers see `status` events meanwhile.
//!
//! The hub's lock is a `std` mutex that is never held across an `.await`.

use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque, hash_map::Entry},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use candela_market::{EventStream, Provider, StreamEvent, StreamRequest};
use candela_model::{Bar, Instrument, Quote, Symbol, Tick, Timeframe};
use futures_util::StreamExt;
use serde::Serialize;
use tokio::{
    sync::{broadcast, mpsc, oneshot},
    time::Instant,
};
use utoipa::ToSchema;
use uuid::Uuid;

use super::live::{LiveBars, Seed};

/// 1-minute bars feed every minute-based timeframe.
const SOURCE_TIMEFRAME: Timeframe = Timeframe::Minutes(1);
/// Recent minute bars kept per symbol to catch up aggregators created later.
const RECENT_MINUTES: usize = 5;

/// Whose data a channel carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Owner {
    /// Keyless provider: shared by all users.
    Shared,
    /// Keyed provider: fetched with this user's key, sent only to them.
    User(Uuid),
}

/// State of an upstream connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StreamStatus {
    /// Connected; events flow.
    Live,
    /// The connection failed; the server retries with backoff.
    Reconnecting,
    /// The server closed the stream (e.g. the user's keys changed); subscribe again.
    Closed,
}

/// What subscribers receive. Symbol-less: a receiver belongs to one channel.
#[derive(Debug, Clone, PartialEq)]
pub enum HubEvent {
    Trade(Tick),
    Quote(Quote),
    Bar {
        timeframe: Timeframe,
        bar: Bar,
        closed: bool,
    },
    Status(StreamStatus),
}

/// Tuning knobs (tests use short delays).
#[derive(Debug, Clone)]
pub struct HubConfig {
    /// Events buffered per channel before slow receivers lag.
    pub channel_capacity: usize,
    /// Wait after a ticker change before re-subscribing, to batch changes.
    pub resubscribe_delay: Duration,
    pub backoff_min: Duration,
    pub backoff_max: Duration,
}

impl Default for HubConfig {
    fn default() -> Self {
        Self {
            channel_capacity: 1024,
            resubscribe_delay: Duration::from_millis(250),
            backoff_min: Duration::from_secs(1),
            backoff_max: Duration::from_secs(60),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ChannelKey {
    owner: Owner,
    symbol: Symbol,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct GroupKey {
    owner: Owner,
    provider: String,
    /// `Some` for per-symbol groups (shared providers).
    ticker: Option<String>,
}

struct Channel {
    /// Distinguishes a channel from a later one with the same key.
    id: u64,
    tx: broadcast::Sender<HubEvent>,
    subscribers: usize,
    timeframes: HashMap<Timeframe, Bars>,
    group: GroupKey,
    ticker: String,
}

/// The bars of one timeframe of a channel.
struct Bars {
    subscribers: usize,
    /// Set until the seed is there.
    seeding: Option<Seeding>,
}

/// Which [`Seeder`] is to start the bars.
struct Seeding {
    /// Distinguishes it from the seeder of earlier bars of this timeframe.
    id: u64,
    /// Dropped, which the seeder notices, when the last subscriber leaves.
    _wanted: oneshot::Sender<()>,
}

struct Group {
    cmd: mpsc::UnboundedSender<Command>,
    tickers: usize,
}

#[derive(Default)]
struct State {
    channels: HashMap<ChannelKey, Channel>,
    groups: HashMap<GroupKey, Group>,
    next_id: u64,
}

enum Command {
    AddTicker {
        instrument: Box<Instrument>,
        tx: broadcast::Sender<HubEvent>,
    },
    RemoveTicker {
        ticker: String,
    },
    /// Reserve an aggregator; it starts with the following `Seed`.
    AddTimeframe {
        ticker: String,
        timeframe: Timeframe,
    },
    Seed {
        ticker: String,
        timeframe: Timeframe,
        seed: Seed,
    },
    RemoveTimeframe {
        ticker: String,
        timeframe: Timeframe,
    },
    Close,
}

/// The fan-out hub. Cheap to clone.
#[derive(Clone)]
pub struct Hub {
    state: Arc<Mutex<State>>,
    config: HubConfig,
}

impl Hub {
    pub fn new(config: HubConfig) -> Self {
        Self {
            state: Arc::default(),
            config,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // The state stays consistent between statements, so a panic elsewhere
        // does not invalidate it.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn next_id(&self) -> u64 {
        let mut state = self.lock();
        state.next_id += 1;
        state.next_id
    }

    /// Joins (or creates) the channel of `instrument` for `owner`, starting
    /// the upstream subscription if needed.
    pub fn subscribe(
        &self,
        owner: Owner,
        provider: Arc<dyn Provider>,
        instrument: Instrument,
    ) -> (Subscription, broadcast::Receiver<HubEvent>) {
        let key = ChannelKey {
            owner,
            symbol: instrument.symbol.clone(),
        };
        let mut state = self.lock();
        if let Some(channel) = state.channels.get_mut(&key) {
            channel.subscribers += 1;
            let rx = channel.tx.subscribe();
            let id = channel.id;
            drop(state);
            return (self.handle(key, id), rx);
        }

        let ticker = instrument.symbol.ticker().to_owned();
        let group_key = GroupKey {
            owner,
            provider: instrument.symbol.provider().to_owned(),
            ticker: matches!(owner, Owner::Shared).then(|| ticker.clone()),
        };
        let (tx, rx) = broadcast::channel(self.config.channel_capacity);
        let config = self.config.clone();
        let group = state.groups.entry(group_key.clone()).or_insert_with(|| {
            let (cmd, cmd_rx) = mpsc::unbounded_channel();
            tokio::spawn(run_group(provider, cmd_rx, config));
            Group { cmd, tickers: 0 }
        });
        group.tickers += 1;
        let _ = group.cmd.send(Command::AddTicker {
            instrument: Box::new(instrument),
            tx: tx.clone(),
        });
        state.next_id += 1;
        let id = state.next_id;
        state.channels.insert(
            key.clone(),
            Channel {
                id,
                tx,
                subscribers: 1,
                timeframes: HashMap::new(),
                group: group_key,
                ticker,
            },
        );
        drop(state);
        (self.handle(key, id), rx)
    }

    fn handle(&self, key: ChannelKey, id: u64) -> Subscription {
        Subscription {
            hub: self.clone(),
            key,
            id,
            timeframes: HashSet::new(),
        }
    }

    /// Sends `cmd` to the group of a live channel; `f` may update the channel.
    fn with_channel(
        &self,
        key: &ChannelKey,
        id: u64,
        f: impl FnOnce(&mut Channel) -> Option<Command>,
    ) {
        let mut state = self.lock();
        let State {
            channels, groups, ..
        } = &mut *state;
        if let Some(channel) = channels.get_mut(key).filter(|c| c.id == id)
            && let Some(cmd) = f(channel)
            && let Some(group) = groups.get(&channel.group)
        {
            let _ = group.cmd.send(cmd);
        }
    }

    fn release(&self, key: &ChannelKey, id: u64, timeframes: &HashSet<Timeframe>) {
        let mut state = self.lock();
        let State {
            channels, groups, ..
        } = &mut *state;
        let Some(channel) = channels.get_mut(key).filter(|c| c.id == id) else {
            return; // already closed by the server
        };
        let group = groups.get_mut(&channel.group);
        for tf in timeframes {
            if let Some(bars) = channel.timeframes.get_mut(tf) {
                bars.subscribers -= 1;
                if bars.subscribers == 0 {
                    channel.timeframes.remove(tf);
                    if let Some(g) = &group {
                        let _ = g.cmd.send(Command::RemoveTimeframe {
                            ticker: channel.ticker.clone(),
                            timeframe: *tf,
                        });
                    }
                }
            }
        }
        channel.subscribers -= 1;
        if channel.subscribers > 0 {
            return;
        }
        let ticker = channel.ticker.clone();
        let group_key = channel.group.clone();
        channels.remove(key);
        if let Some(group) = groups.get_mut(&group_key) {
            group.tickers -= 1;
            if group.tickers == 0 {
                let _ = group.cmd.send(Command::Close);
                groups.remove(&group_key);
            } else {
                let _ = group.cmd.send(Command::RemoveTicker { ticker });
            }
        }
    }

    /// Ends every upstream of `user` for `provider` (their keys changed).
    /// Subscribers get a `closed` status and must subscribe again.
    pub fn close_user(&self, user: Uuid, provider: &str) {
        let mut state = self.lock();
        let owner = Owner::User(user);
        let doomed: Vec<GroupKey> = state
            .groups
            .keys()
            .filter(|k| k.owner == owner && k.provider == provider)
            .cloned()
            .collect();
        for key in &doomed {
            if let Some(group) = state.groups.remove(key) {
                let _ = group.cmd.send(Command::Close);
            }
        }
        state.channels.retain(|_, c| !doomed.contains(&c.group));
    }

    /// Number of live upstream groups and channels (for tests and metrics).
    pub fn counts(&self) -> (usize, usize) {
        let state = self.lock();
        (state.groups.len(), state.channels.len())
    }
}

/// One client's membership in a channel. Dropping it leaves the channel.
pub struct Subscription {
    hub: Hub,
    key: ChannelKey,
    id: u64,
    timeframes: HashSet<Timeframe>,
}

impl Subscription {
    /// The symbol of the channel (the data source).
    pub fn symbol(&self) -> &Symbol {
        &self.key.symbol
    }

    pub fn timeframes(&self) -> &HashSet<Timeframe> {
        &self.timeframes
    }

    /// Adds bar updates of `timeframe`. Returns a [`Seeder`] if the channel
    /// has no aggregator for it yet: the bars, everybody's, start with its
    /// seed.
    #[must_use = "dropping the seeder starts the bars without history"]
    pub fn add_timeframe(&mut self, timeframe: Timeframe) -> Option<Seeder> {
        if !self.timeframes.insert(timeframe) {
            return None;
        }
        let id = self.hub.next_id();
        let (wanted, unwanted) = oneshot::channel();
        let mut created = false;
        self.hub.with_channel(&self.key, self.id, |channel| {
            match channel.timeframes.entry(timeframe) {
                Entry::Occupied(mut bars) => {
                    bars.get_mut().subscribers += 1;
                    None
                }
                Entry::Vacant(slot) => {
                    slot.insert(Bars {
                        subscribers: 1,
                        seeding: Some(Seeding {
                            id,
                            _wanted: wanted,
                        }),
                    });
                    created = true;
                    Some(Command::AddTimeframe {
                        ticker: channel.ticker.clone(),
                        timeframe,
                    })
                }
            }
        });
        created.then(|| Seeder {
            hub: self.hub.clone(),
            key: self.key.clone(),
            channel: self.id,
            timeframe,
            id,
            unwanted,
        })
    }

    /// Stops bar updates of `timeframe` for this subscriber.
    pub fn remove_timeframe(&mut self, timeframe: Timeframe) {
        if !self.timeframes.remove(&timeframe) {
            return;
        }
        self.hub.with_channel(&self.key, self.id, |channel| {
            let bars = channel.timeframes.get_mut(&timeframe)?;
            bars.subscribers -= 1;
            if bars.subscribers > 0 {
                return None;
            }
            channel.timeframes.remove(&timeframe);
            Some(Command::RemoveTimeframe {
                ticker: channel.ticker.clone(),
                timeframe,
            })
        });
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.hub.release(&self.key, self.id, &self.timeframes);
    }
}

/// The duty to start the bars of one timeframe with history. It does not
/// depend on the [`Subscription`] it came from: others may be waiting for the
/// same bars. Dropping it starts them without history.
pub struct Seeder {
    hub: Hub,
    key: ChannelKey,
    /// Id of the channel.
    channel: u64,
    timeframe: Timeframe,
    /// Id of the [`Seeding`] it answers.
    id: u64,
    unwanted: oneshot::Receiver<()>,
}

impl Seeder {
    /// Starts the bars (with [`Seed::None`] if history is unavailable). Does
    /// nothing if all who wanted them have left, even if others came since:
    /// they have a seeder of their own.
    pub fn seed(self, seed: Seed) {
        self.start(seed);
    }

    /// Starts the bars with what `load` gives, or stops loading as soon as
    /// nobody wants them any more.
    pub async fn seed_with(mut self, load: impl Future<Output = Seed>) {
        tokio::select! {
            seed = load => self.start(seed),
            _ = &mut self.unwanted => {}
        }
    }

    fn start(&self, seed: Seed) {
        self.hub.with_channel(&self.key, self.channel, |channel| {
            let bars = channel.timeframes.get_mut(&self.timeframe)?;
            if bars.seeding.as_ref()?.id != self.id {
                return None;
            }
            bars.seeding = None;
            Some(Command::Seed {
                ticker: channel.ticker.clone(),
                timeframe: self.timeframe,
                seed,
            })
        });
    }
}

impl Drop for Seeder {
    fn drop(&mut self) {
        // Nothing happens after a seed: the bars have started.
        self.start(Seed::None);
    }
}

// ---- Upstream task ----

struct TickerState {
    instrument: Instrument,
    tx: broadcast::Sender<HubEvent>,
    /// `None` while waiting for the seed.
    bars: HashMap<Timeframe, Option<LiveBars>>,
    recent: VecDeque<Bar>,
}

impl TickerState {
    fn send(&self, event: HubEvent) {
        // No receivers is fine: the hub removes the ticker shortly.
        let _ = self.tx.send(event);
    }

    fn remember(&mut self, bar: Bar) {
        match self.recent.back_mut() {
            Some(last) if last.time == bar.time => *last = bar,
            Some(last) if last.time > bar.time => {}
            _ => {
                self.recent.push_back(bar);
                if self.recent.len() > RECENT_MINUTES {
                    self.recent.pop_front();
                }
            }
        }
    }

    fn on_event(&mut self, event: StreamEvent) {
        match event {
            StreamEvent::Trade { tick, .. } => {
                self.send(HubEvent::Trade(tick));
                let updates: Vec<_> = self
                    .bars
                    .iter_mut()
                    .filter_map(|(tf, live)| Some((*tf, live.as_mut()?.push_trade(tick))))
                    .collect();
                self.send_bars(updates);
            }
            StreamEvent::Quote { quote, .. } => self.send(HubEvent::Quote(quote)),
            StreamEvent::Bar { timeframe, bar, .. } if timeframe == SOURCE_TIMEFRAME => {
                self.remember(bar);
                let updates: Vec<_> = self
                    .bars
                    .iter_mut()
                    .filter_map(|(tf, live)| Some((*tf, live.as_mut()?.push_minute(bar))))
                    .collect();
                self.send_bars(updates);
            }
            StreamEvent::Bar { .. } => {}
        }
    }

    fn send_bars(&self, updates: Vec<(Timeframe, Vec<super::live::Update>)>) {
        for (timeframe, list) in updates {
            for u in list {
                self.send(HubEvent::Bar {
                    timeframe,
                    bar: u.bar,
                    closed: u.closed,
                });
            }
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

async fn next_event(
    stream: &mut Option<EventStream>,
) -> Option<candela_market::Result<StreamEvent>> {
    match stream {
        Some(s) => s.next().await,
        None => std::future::pending().await,
    }
}

async fn sleep_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

fn broadcast_status(tickers: &BTreeMap<String, TickerState>, status: StreamStatus) {
    for t in tickers.values() {
        t.send(HubEvent::Status(status));
    }
}

/// One upstream connection for a set of tickers of one provider.
async fn run_group(
    provider: Arc<dyn Provider>,
    mut commands: mpsc::UnboundedReceiver<Command>,
    config: HubConfig,
) {
    let mut tickers: BTreeMap<String, TickerState> = BTreeMap::new();
    let mut stream: Option<EventStream> = None;
    let mut resubscribe_at: Option<Instant> = None;
    let mut backoff = config.backoff_min;

    loop {
        tokio::select! {
            cmd = commands.recv() => {
                let Some(cmd) = cmd else { break };
                match cmd {
                    Command::Close => {
                        broadcast_status(&tickers, StreamStatus::Closed);
                        break;
                    }
                    Command::AddTicker { instrument, tx } => {
                        let ticker = instrument.symbol.ticker().to_owned();
                        tickers.insert(ticker, TickerState {
                            instrument: *instrument,
                            tx,
                            bars: HashMap::new(),
                            recent: VecDeque::new(),
                        });
                        resubscribe_at = Some(Instant::now() + config.resubscribe_delay);
                    }
                    Command::RemoveTicker { ticker } => {
                        tickers.remove(&ticker);
                        if tickers.is_empty() {
                            break;
                        }
                        resubscribe_at = Some(Instant::now() + config.resubscribe_delay);
                    }
                    Command::AddTimeframe { ticker, timeframe } => {
                        if let Some(t) = tickers.get_mut(&ticker) {
                            t.bars.insert(timeframe, None);
                        }
                    }
                    Command::Seed { ticker, timeframe, seed } => {
                        if let Some(t) = tickers.get_mut(&ticker)
                            && let Some(slot @ None) = t.bars.get_mut(&timeframe)
                        {
                            let mut live = LiveBars::new(timeframe, &t.instrument);
                            live.seed(seed, now_ms());
                            for bar in &t.recent {
                                live.push_minute(*bar);
                            }
                            *slot = Some(live);
                        }
                    }
                    Command::RemoveTimeframe { ticker, timeframe } => {
                        if let Some(t) = tickers.get_mut(&ticker) {
                            t.bars.remove(&timeframe);
                        }
                    }
                }
            }
            item = next_event(&mut stream) => match item {
                Some(Ok(event)) => {
                    backoff = config.backoff_min;
                    let ticker = match &event {
                        StreamEvent::Trade { symbol, .. }
                        | StreamEvent::Quote { symbol, .. }
                        | StreamEvent::Bar { symbol, .. } => symbol.ticker(),
                    };
                    if let Some(t) = tickers.get_mut(ticker) {
                        t.on_event(event);
                    }
                }
                // Polling streams report a failed poll and keep going;
                // socket streams end right after.
                Some(Err(err)) => {
                    tracing::warn!(provider = provider.id(), error = %err, "market stream error");
                }
                None => {
                    stream = None;
                    broadcast_status(&tickers, StreamStatus::Reconnecting);
                    resubscribe_at = Some(Instant::now() + backoff);
                    backoff = (backoff * 2).min(config.backoff_max);
                }
            },
            () = sleep_until(resubscribe_at) => {
                resubscribe_at = None;
                // Close the old connection first: Alpaca allows one per key.
                stream = None;
                let request = StreamRequest {
                    tickers: tickers.keys().cloned().collect(),
                    trades: true,
                    quotes: provider.capabilities().quotes,
                    bars: Some(SOURCE_TIMEFRAME),
                };
                match provider.subscribe(request).await {
                    Ok(s) => {
                        stream = Some(s);
                        broadcast_status(&tickers, StreamStatus::Live);
                    }
                    Err(err) => {
                        tracing::warn!(provider = provider.id(), error = %err, "market subscribe failed");
                        broadcast_status(&tickers, StreamStatus::Reconnecting);
                        resubscribe_at = Some(Instant::now() + backoff);
                        backoff = (backoff * 2).min(config.backoff_max);
                    }
                }
            }
        }
    }
}
