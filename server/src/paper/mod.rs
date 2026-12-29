//! Paper trading: users' paper accounts on top of `candela-paper`.
//!
//! - **Event-sourced.** Every account is one [`Engine`]. Commands and prices
//!   emit [`EventRecord`]s, which are appended to `paper_events` before the
//!   change is reported to anyone. On first use (and at startup) an account is
//!   rebuilt with [`Engine::restore`] from its complete log; the log is the
//!   only source of truth (no snapshots yet).
//! - **In memory.** Each loaded account sits in a [`Slot`] behind a `tokio`
//!   mutex, which serialises commands, price updates and their database
//!   writes. If a write fails, the account is reloaded from the database, so
//!   memory never runs ahead of the log. One server process owns the
//!   accounts: running several replicas against one database is not supported.
//! - **Fills run server-side.** Every symbol with open orders or a position
//!   gets a *feed*: a task that joins the market gateway's hub channel for
//!   that symbol (as the account's owner would see it: Alpaca with their keys,
//!   else the Yahoo fallback) and feeds its trades to the engines of that
//!   user's accounts. Feeds start and stop as orders and positions come and go.
//! - **Day orders** expire at the end of their instrument's session
//!   ([`session::day_order_expiry`]); a sweeper checks every
//!   [`SWEEP_INTERVAL`].
//! - **Real-time.** Changes are pushed to the user's WebSocket connections
//!   (see `ws.rs` and docs/api-paper.md): the new events, then the account
//!   state; while prices move, the state at most once per [`PUSH_INTERVAL`].

pub mod handlers;
pub mod schema;
pub mod session;

use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::Duration,
};

use axum::{
    Router,
    routing::{get, patch, post},
};
use candela_model::{Instrument, Symbol, Tick, TimestampMs};
use candela_paper::{
    AccountConfig, AccountSummary, Engine, EventRecord, Order, OrderId, PositionView, TimeInForce,
};
use serde::Serialize;
use sqlx::{PgExecutor, PgPool};
use tokio::{
    sync::{broadcast, oneshot},
    time::Instant,
};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    AppState,
    error::{ApiError, ApiResult, FieldError},
    market::{
        Gateway, Resolved,
        hub::{HubEvent, StreamStatus},
        now_ms,
    },
};

/// Paper accounts per user.
pub const MAX_ACCOUNTS_PER_USER: i64 = 20;
/// How often day orders are checked for expiry.
pub const SWEEP_INTERVAL: Duration = Duration::from_secs(15);
/// Minimum time between two state pushes caused by price moves alone.
pub const PUSH_INTERVAL: Duration = Duration::from_secs(1);
/// Wait before a feed retries a failed symbol resolution or a closed stream.
const FEED_RETRY: Duration = Duration::from_secs(5);
/// Updates buffered per user before slow WebSocket connections lag.
const PUSH_CAPACITY: usize = 256;

pub fn router() -> Router<AppState> {
    use handlers as h;
    Router::new()
        .route(
            "/paper/accounts",
            get(h::list_accounts).post(h::create_account),
        )
        .route(
            "/paper/accounts/{id}",
            get(h::get_account)
                .patch(h::update_account)
                .delete(h::delete_account),
        )
        .route("/paper/accounts/{id}/reset", post(h::reset_account))
        .route("/paper/accounts/{id}/deposit", post(h::deposit))
        .route("/paper/accounts/{id}/withdraw", post(h::withdraw))
        .route(
            "/paper/accounts/{id}/orders",
            get(h::list_orders).post(h::place_order),
        )
        .route("/paper/accounts/{id}/oco", post(h::place_oco))
        .route(
            "/paper/accounts/{id}/orders/{order_id}",
            patch(h::modify_order).delete(h::cancel_order),
        )
        .route("/paper/accounts/{id}/positions", get(h::list_positions))
        .route(
            "/paper/accounts/{id}/positions/{symbol}/close",
            post(h::close_position),
        )
        .route("/paper/accounts/{id}/fills", get(h::list_fills))
        .route("/paper/accounts/{id}/events", get(h::list_events))
}

// ---- Views ----

/// A paper account with its current state.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[schema(as = PaperAccount)]
pub struct AccountView {
    pub id: Uuid,
    #[schema(example = "Swing")]
    pub name: String,
    /// UTC ms.
    pub created_at: i64,
    #[schema(value_type = schema::AccountConfigSchema)]
    pub config: AccountConfig,
    /// Valuation at the last prices seen.
    #[schema(value_type = schema::AccountSummarySchema)]
    pub summary: AccountSummary,
    #[schema(value_type = Vec<schema::PositionViewSchema>)]
    pub positions: Vec<PositionView>,
    /// Open orders, oldest first.
    #[schema(value_type = Vec<schema::OrderSchema>)]
    pub orders: Vec<Order>,
}

/// What the server pushes to a user's WebSocket connections.
#[derive(Debug, Clone)]
pub enum Push {
    /// Events just appended to an account's log.
    Events {
        account: Uuid,
        events: Arc<[EventRecord]>,
    },
    /// The account's current state.
    State(Arc<AccountView>),
    /// The account was deleted.
    Deleted { account: Uuid },
}

// ---- Service ----

/// The paper trading service. Cheap to clone.
#[derive(Clone)]
pub struct Paper(Arc<Inner>);

struct Inner {
    db: PgPool,
    market: Arc<Gateway>,
    accounts: Mutex<HashMap<Uuid, Arc<Slot>>>,
    feeds: Mutex<HashMap<FeedKey, Feed>>,
    /// Instruments by source symbol (`YAHOO:AAPL`, ...).
    instruments: Mutex<HashMap<String, Instrument>>,
    pushes: Mutex<HashMap<Uuid, broadcast::Sender<Push>>>,
}

/// One loaded account.
pub(crate) struct Slot {
    pub id: Uuid,
    pub user_id: Uuid,
    live: Arc<tokio::sync::Mutex<Live>>,
}

pub(crate) struct Live {
    pub engine: Engine,
    pub name: String,
    pub created_at: i64,
    /// Symbols this account currently receives prices for.
    symbols: HashSet<Symbol>,
    /// Expiry of open day orders (`None`: no session end found).
    expiries: HashMap<OrderId, Option<TimestampMs>>,
    last_push: Option<Instant>,
    /// Deleted: every operation answers `not_found`.
    gone: bool,
}

impl Live {
    /// Command time: now, but never before the last event (ticks may carry
    /// provider times slightly ahead of the server clock).
    pub fn clock(&self) -> TimestampMs {
        now_ms().max(self.engine.account().last_time())
    }

    fn view(&self, id: Uuid) -> AccountView {
        AccountView {
            id,
            name: self.name.clone(),
            created_at: self.created_at,
            config: self.engine.account().config().clone(),
            summary: self.engine.summary(),
            positions: self.engine.positions(),
            orders: self.engine.account().orders().cloned().collect(),
        }
    }

    fn needed_symbols(&self) -> HashSet<Symbol> {
        if self.gone {
            return HashSet::new();
        }
        let account = self.engine.account();
        account
            .positions()
            .map(|p| p.symbol.clone())
            .chain(account.orders().map(|o| o.symbol.clone()))
            .collect()
    }
}

type FeedKey = (Uuid, Symbol);

/// A running price feed of one symbol for one user's accounts.
struct Feed {
    accounts: HashSet<Uuid>,
    /// Dropping it stops the task (after the update it is processing).
    _stop: oneshot::Sender<()>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // Every critical section leaves the maps consistent.
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Paper {
    pub fn new(db: PgPool, market: Arc<Gateway>) -> Self {
        Self(Arc::new(Inner {
            db,
            market,
            accounts: Mutex::default(),
            feeds: Mutex::default(),
            instruments: Mutex::default(),
            pushes: Mutex::default(),
        }))
    }

    /// Loads every account (starting the feeds of those with open orders or
    /// positions) and starts the day-order sweeper. Needs a Tokio runtime;
    /// does nothing without one.
    pub fn start(&self) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let weak = Arc::downgrade(&self.0);
        tokio::spawn(async move {
            if let Some(paper) = weak.upgrade().map(Paper) {
                paper.load_all().await;
            }
            loop {
                tokio::time::sleep(SWEEP_INTERVAL).await;
                let Some(paper) = weak.upgrade().map(Paper) else {
                    return;
                };
                paper.expire_due(now_ms()).await;
            }
        });
    }

    async fn load_all(&self) {
        let ids = match sqlx::query_scalar!("SELECT id FROM paper_accounts")
            .fetch_all(&self.0.db)
            .await
        {
            Ok(ids) => ids,
            Err(err) => {
                tracing::error!(error = %err, "cannot list paper accounts");
                return;
            }
        };
        for id in ids {
            if let Err(err) = self.get_or_load(id).await {
                tracing::error!(account = %id, error = %err, "cannot load paper account");
            }
        }
        tracing::info!(
            accounts = lock(&self.0.accounts).len(),
            "paper accounts loaded"
        );
    }

    // ---- Loading ----

    async fn get_or_load(&self, id: Uuid) -> ApiResult<Option<Arc<Slot>>> {
        if let Some(slot) = lock(&self.0.accounts).get(&id) {
            return Ok(Some(slot.clone()));
        }
        let Some(slot) = load_slot(&self.0.db, id).await? else {
            return Ok(None);
        };
        let slot = Arc::new(slot);
        // A concurrent load may have won; it read the same log.
        let (slot, fresh) = match lock(&self.0.accounts).entry(id) {
            Entry::Occupied(e) => (e.get().clone(), false),
            Entry::Vacant(v) => (v.insert(slot).clone(), true),
        };
        if fresh {
            let mut live = slot.live.lock().await;
            self.sync_feeds(&slot, &mut live);
        }
        Ok(Some(slot))
    }

    /// The caller's account; `not_found` for unknown or foreign accounts.
    pub(crate) async fn slot(&self, user: Uuid, id: Uuid) -> ApiResult<Arc<Slot>> {
        match self.get_or_load(id).await? {
            Some(slot) if slot.user_id == user => Ok(slot),
            _ => Err(ApiError::NotFound),
        }
    }

    /// Locks the caller's account.
    pub(crate) async fn lock_account(
        &self,
        user: Uuid,
        id: Uuid,
    ) -> ApiResult<(Arc<Slot>, tokio::sync::OwnedMutexGuard<Live>)> {
        let slot = self.slot(user, id).await?;
        let live = slot.live.clone().lock_owned().await;
        if live.gone {
            return Err(ApiError::NotFound);
        }
        Ok((slot, live))
    }

    /// The caller's accounts, oldest first.
    pub(crate) async fn list(&self, user: Uuid) -> ApiResult<Vec<AccountView>> {
        let ids = sqlx::query_scalar!(
            "SELECT id FROM paper_accounts WHERE user_id = $1 ORDER BY created_at, id",
            user
        )
        .fetch_all(&self.0.db)
        .await?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            match self.lock_account(user, id).await {
                Ok((slot, live)) => out.push(live.view(slot.id)),
                Err(ApiError::NotFound) => {} // deleted meanwhile
                Err(err) => return Err(err),
            }
        }
        Ok(out)
    }

    /// The caller's account state.
    pub async fn view(&self, user: Uuid, id: Uuid) -> ApiResult<AccountView> {
        let (slot, live) = self.lock_account(user, id).await?;
        Ok(live.view(slot.id))
    }

    /// Registers a freshly created account (its opening events are persisted).
    pub(crate) fn insert(
        &self,
        id: Uuid,
        user_id: Uuid,
        name: String,
        created_at: i64,
        engine: Engine,
    ) {
        let slot = Arc::new(Slot {
            id,
            user_id,
            live: Arc::new(tokio::sync::Mutex::new(Live {
                engine,
                name,
                created_at,
                symbols: HashSet::new(),
                expiries: HashMap::new(),
                last_push: None,
                gone: false,
            })),
        });
        lock(&self.0.accounts).insert(id, slot);
    }

    /// Starts the price feeds of an account that was inserted with open
    /// positions, and returns its state.
    pub(crate) async fn start_account(&self, user: Uuid, id: Uuid) -> ApiResult<AccountView> {
        let (slot, mut live) = self.lock_account(user, id).await?;
        self.sync_feeds(&slot, &mut live);
        Ok(live.view(slot.id))
    }

    /// Swaps in an engine that continues this account's and whose new events
    /// are persisted already. Watchers get the new state, not the events: an
    /// import can have thousands of them.
    pub(crate) fn replace_engine(&self, slot: &Slot, live: &mut Live, engine: Engine) {
        live.engine = engine;
        self.sync_feeds(slot, live);
        self.push_state(slot, live, true);
    }

    /// Forgets a deleted account: stops its feeds and tells its watchers.
    pub(crate) fn remove(&self, slot: &Slot, live: &mut Live) {
        live.gone = true;
        self.sync_feeds(slot, live);
        lock(&self.0.accounts).remove(&slot.id);
        self.push(slot.user_id, Push::Deleted { account: slot.id });
    }

    // ---- Instruments ----

    /// Resolves `symbol` for `user` and returns its instrument (cached by
    /// source symbol).
    pub(crate) async fn instrument(
        &self,
        user: Uuid,
        symbol: &Symbol,
    ) -> ApiResult<(Resolved, Instrument)> {
        let resolved = self.0.market.resolve(&self.0.db, user, symbol).await?;
        let key = resolved.source.to_string();
        if let Some(instrument) = lock(&self.0.instruments).get(&key).cloned() {
            return Ok((resolved, instrument));
        }
        let instrument = resolved
            .provider
            .instrument(resolved.source.ticker())
            .await?;
        lock(&self.0.instruments).insert(key, instrument.clone());
        Ok((resolved, instrument))
    }

    // ---- Committing changes ----

    /// Persists the engine's pending events, then updates feeds and pushes
    /// the change. On a database error the account is reloaded from its log.
    pub(crate) async fn commit(&self, slot: &Slot, live: &mut Live) -> ApiResult<()> {
        let events = live.engine.take_events();
        if events.is_empty() {
            return Ok(());
        }
        if let Err(err) = persist(&self.0.db, slot.id, &events).await {
            tracing::error!(account = %slot.id, error = %err, "cannot persist paper events; reloading");
            match load_engine(&self.0.db, slot.id).await {
                Ok(Some(engine)) => live.engine = engine,
                Ok(None) => live.gone = true,
                Err(reload) => {
                    tracing::error!(account = %slot.id, error = %reload, "cannot reload paper account");
                }
            }
            live.expiries.clear();
            self.sync_feeds(slot, live);
            return Err(err);
        }
        if let Err(err) = crate::journal::orders::follow(&self.0.db, slot.id, &events).await {
            // The events are stored; only the journal misses these fills.
            tracing::warn!(account = %slot.id, error = %err, "cannot add fills to journal entries");
        }
        let open: HashSet<OrderId> = live.engine.account().orders().map(|o| o.id).collect();
        live.expiries.retain(|id, _| open.contains(id));
        self.sync_feeds(slot, live);
        self.push(
            slot.user_id,
            Push::Events {
                account: slot.id,
                events: events.into(),
            },
        );
        self.push_state(slot, live, true);
        Ok(())
    }

    // ---- Push ----

    /// A receiver of every push for `user`'s accounts.
    pub fn subscribe_user(&self, user: Uuid) -> broadcast::Receiver<Push> {
        lock(&self.0.pushes)
            .entry(user)
            .or_insert_with(|| broadcast::channel(PUSH_CAPACITY).0)
            .subscribe()
    }

    fn wants_push(&self, user: Uuid) -> bool {
        let mut pushes = lock(&self.0.pushes);
        match pushes.get(&user) {
            Some(tx) if tx.receiver_count() > 0 => true,
            Some(_) => {
                pushes.remove(&user);
                false
            }
            None => false,
        }
    }

    fn push(&self, user: Uuid, msg: Push) {
        if self.wants_push(user)
            && let Some(tx) = lock(&self.0.pushes).get(&user)
        {
            let _ = tx.send(msg);
        }
    }

    /// Pushes the account state; without `force` at most once per [`PUSH_INTERVAL`].
    pub(crate) fn push_state(&self, slot: &Slot, live: &mut Live, force: bool) {
        if !self.wants_push(slot.user_id) {
            return;
        }
        let now = Instant::now();
        if !force
            && live
                .last_push
                .is_some_and(|t| now.duration_since(t) < PUSH_INTERVAL)
        {
            return;
        }
        live.last_push = Some(now);
        self.push(slot.user_id, Push::State(Arc::new(live.view(slot.id))));
    }

    // ---- Feeds ----

    /// Starts and stops feeds so `live` gets prices for exactly the symbols
    /// it has orders or positions in.
    fn sync_feeds(&self, slot: &Slot, live: &mut Live) {
        let needed = live.needed_symbols();
        if needed == live.symbols {
            return;
        }
        let mut feeds = lock(&self.0.feeds);
        for symbol in needed.difference(&live.symbols) {
            feeds
                .entry((slot.user_id, symbol.clone()))
                .or_insert_with(|| self.spawn_feed(slot.user_id, symbol.clone()))
                .accounts
                .insert(slot.id);
        }
        for symbol in live.symbols.difference(&needed) {
            if let Entry::Occupied(mut e) = feeds.entry((slot.user_id, symbol.clone())) {
                e.get_mut().accounts.remove(&slot.id);
                if e.get().accounts.is_empty() {
                    e.remove();
                }
            }
        }
        live.symbols = needed;
    }

    fn spawn_feed(&self, user: Uuid, symbol: Symbol) -> Feed {
        let (stop_tx, stop_rx) = oneshot::channel();
        tokio::spawn(run_feed(Arc::downgrade(&self.0), user, symbol, stop_rx));
        Feed {
            accounts: HashSet::new(),
            _stop: stop_tx,
        }
    }

    /// Number of running feeds (for tests and metrics).
    pub fn feed_count(&self) -> usize {
        lock(&self.0.feeds).len()
    }

    /// Feeds a trade of `symbol` to `user`'s accounts that trade it.
    async fn on_trade(&self, user: Uuid, symbol: &Symbol, tick: Tick) {
        let ids: Vec<Uuid> = lock(&self.0.feeds)
            .get(&(user, symbol.clone()))
            .map(|f| f.accounts.iter().copied().collect())
            .unwrap_or_default();
        for id in ids {
            let Some(slot) = lock(&self.0.accounts).get(&id).cloned() else {
                continue;
            };
            let mut live = slot.live.lock().await;
            if live.gone {
                continue;
            }
            let tick = Tick {
                time: tick.time.max(live.engine.account().last_time()),
                ..tick
            };
            if let Err(err) = live.engine.on_tick(symbol, &tick) {
                tracing::debug!(account = %id, %symbol, error = %err, "trade rejected by paper engine");
            }
            if live.engine.pending_events().is_empty() {
                self.push_state(&slot, &mut live, false);
            } else if let Err(err) = self.commit(&slot, &mut live).await {
                tracing::error!(account = %id, error = %err, "paper fill not persisted");
            }
        }
    }

    // ---- Day orders ----

    /// Expires every day order whose session ended at or before `now`. Runs
    /// every [`SWEEP_INTERVAL`]; public for tests.
    pub async fn expire_due(&self, now: TimestampMs) {
        let slots: Vec<Arc<Slot>> = lock(&self.0.accounts).values().cloned().collect();
        for slot in slots {
            let missing: Vec<(OrderId, Symbol, TimestampMs)> = {
                let live = slot.live.lock().await;
                if live.gone {
                    continue;
                }
                live.engine
                    .account()
                    .orders()
                    .filter(|o| {
                        o.time_in_force == TimeInForce::Day && !live.expiries.contains_key(&o.id)
                    })
                    .map(|o| (o.id, o.symbol.clone(), o.created_at))
                    .collect()
            };
            // Instruments may need a provider round trip: not under the lock.
            let mut computed = Vec::with_capacity(missing.len());
            for (id, symbol, placed_at) in missing {
                match self.instrument(slot.user_id, &symbol).await {
                    Ok((_, instrument)) => {
                        computed.push((id, session::day_order_expiry(&instrument, placed_at)));
                    }
                    Err(err) => {
                        tracing::debug!(%symbol, error = %err, "no session for day order; retrying later");
                    }
                }
            }
            let mut live = slot.live.lock().await;
            if live.gone {
                continue;
            }
            live.expiries.extend(computed);
            let due: Vec<(OrderId, TimestampMs)> = live
                .engine
                .account()
                .orders()
                .filter_map(|o| match live.expiries.get(&o.id) {
                    Some(Some(at)) if *at <= now => Some((o.id, *at)),
                    _ => None,
                })
                .collect();
            if due.is_empty() {
                continue;
            }
            for (id, at) in due {
                let time = at.max(live.engine.account().last_time());
                if let Err(err) = live.engine.expire_order(id, time) {
                    tracing::debug!(order = %id, error = %err, "day order not expired");
                }
            }
            if let Err(err) = self.commit(&slot, &mut live).await {
                tracing::error!(account = %slot.id, error = %err, "day order expiry not persisted");
            }
        }
    }
}

/// Feeds trades of `symbol` (as `user` sees it) to the user's accounts until
/// `stop` fires. Resubscribes when the hub closes the channel (e.g. the
/// user's provider keys changed) or the symbol cannot be resolved.
async fn run_feed(inner: Weak<Inner>, user: Uuid, symbol: Symbol, mut stop: oneshot::Receiver<()>) {
    loop {
        let Some(paper) = inner.upgrade().map(Paper) else {
            return;
        };
        let subscribed = match paper.instrument(user, &symbol).await {
            Ok((resolved, instrument)) => Some(paper.0.market.hub.subscribe(
                resolved.owner,
                resolved.provider.clone(),
                instrument,
            )),
            Err(err) => {
                tracing::warn!(%symbol, error = %err, "paper feed cannot resolve symbol");
                None
            }
        };
        drop(paper);
        if let Some((_subscription, mut rx)) = subscribed {
            loop {
                let event = tokio::select! {
                    _ = &mut stop => return,
                    event = rx.recv() => event,
                };
                let tick = match event {
                    Ok(HubEvent::Trade(tick)) => tick,
                    Ok(HubEvent::Status(StreamStatus::Closed))
                    | Err(broadcast::error::RecvError::Closed) => break,
                    Ok(_) => continue,
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        tracing::warn!(%symbol, skipped = n, "paper feed lagged");
                        continue;
                    }
                };
                let Some(paper) = inner.upgrade().map(Paper) else {
                    return;
                };
                paper.on_trade(user, &symbol, tick).await;
            }
        }
        tokio::select! {
            _ = &mut stop => return,
            () = tokio::time::sleep(FEED_RETRY) => {}
        }
    }
}

// ---- Persistence ----

/// Appends `events` to the account's log.
pub(crate) async fn persist(
    db: impl PgExecutor<'_>,
    account: Uuid,
    events: &[EventRecord],
) -> ApiResult<()> {
    let mut seqs = Vec::with_capacity(events.len());
    let mut times = Vec::with_capacity(events.len());
    let mut bodies = Vec::with_capacity(events.len());
    for record in events {
        seqs.push(i64::try_from(record.seq).map_err(ApiError::internal)?);
        times.push(record.time);
        bodies.push(serde_json::to_value(&record.event).map_err(ApiError::internal)?);
    }
    sqlx::query!(
        "INSERT INTO paper_events (account_id, seq, time, event)
         SELECT $1, * FROM UNNEST($2::bigint[], $3::bigint[], $4::jsonb[])",
        account,
        &seqs,
        &times,
        &bodies,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// The account's complete log, oldest first.
async fn load_events(db: &PgPool, account: Uuid) -> ApiResult<Vec<EventRecord>> {
    sqlx::query!(
        "SELECT seq, time, event FROM paper_events WHERE account_id = $1 ORDER BY seq",
        account
    )
    .fetch_all(db)
    .await?
    .into_iter()
    .map(|r| record(r.seq, r.time, r.event))
    .collect()
}

pub(crate) fn record(seq: i64, time: i64, event: serde_json::Value) -> ApiResult<EventRecord> {
    Ok(EventRecord {
        seq: u64::try_from(seq).map_err(ApiError::internal)?,
        time,
        event: serde_json::from_value(event).map_err(ApiError::internal)?,
    })
}

async fn load_engine(db: &PgPool, account: Uuid) -> ApiResult<Option<Engine>> {
    let events = load_events(db, account).await?;
    if events.is_empty() {
        return Ok(None);
    }
    Engine::restore(&events)
        .map(Some)
        .map_err(ApiError::internal)
}

async fn load_slot(db: &PgPool, id: Uuid) -> ApiResult<Option<Slot>> {
    let Some(row) = sqlx::query!(
        "SELECT user_id, name, created_at FROM paper_accounts WHERE id = $1",
        id
    )
    .fetch_optional(db)
    .await?
    else {
        return Ok(None);
    };
    let Some(engine) = load_engine(db, id).await? else {
        return Err(ApiError::internal(anyhow::anyhow!(
            "paper account {id} has no events"
        )));
    };
    Ok(Some(Slot {
        id,
        user_id: row.user_id,
        live: Arc::new(tokio::sync::Mutex::new(Live {
            engine,
            name: row.name,
            created_at: crate::paper::handlers::ms(row.created_at),
            symbols: HashSet::new(),
            expiries: HashMap::new(),
            last_push: None,
            gone: false,
        })),
    }))
}

/// Maps engine errors to API errors.
pub(crate) fn engine_error(err: candela_paper::Error) -> ApiError {
    use candela_paper::Error as E;
    let field = |field: &'static str, message: String| {
        ApiError::Validation(vec![FieldError { field, message }])
    };
    match err {
        E::InvalidConfig(msg) => field("config", msg),
        E::InvalidQuantity(q) => field("quantity", format!("invalid quantity {q}")),
        E::InvalidPrice(p) => field("price", format!("invalid price {p}")),
        E::InvalidAmount(a) => field("amount", format!("invalid amount {a}")),
        E::InvalidModify(msg) => field("order", msg),
        E::InvalidBracket(msg) => field("bracket", msg),
        E::UnknownOrder(_) => ApiError::NotFound,
        E::InsufficientFunds => ApiError::InsufficientFunds,
        e @ (E::ReduceOnlyWithoutPosition | E::SymbolInUse(_) | E::InsufficientMargin { .. }) => {
            ApiError::OrderRejected(e.to_string())
        }
        e @ (E::InvalidBar(_) | E::Replay(_)) => ApiError::internal(e),
    }
}
