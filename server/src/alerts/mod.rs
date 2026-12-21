//! Alerts: price and Pine alerts evaluated on the server, without any
//! client open.
//!
//! - [`model`]: wire types and validation (Pine sources are compiled on
//!   create and update).
//! - [`eval`]: pure evaluation of conditions and trigger frequencies.
//! - [`runner`]: one task per active alert. It joins the market hub channel
//!   of the alert's symbol as its owner sees it (`Gateway::resolve`: their
//!   own keyed provider, or the shared/fallback one), so every alert, chart
//!   and paper feed on a symbol shares one upstream subscription and one bar
//!   aggregator per timeframe. It warms the evaluator from history, feeds it
//!   the timeframe's bar updates and records what fires.
//! - [`handlers`]: REST under `/api/v1/alerts`; WebSocket `alerts_subscribe`
//!   gets [`Notice`]s.
//!
//! A trigger is written to `alert_triggers` (conditional on the alert's
//! `revision` and state, so a task running an outdated version writes
//! nothing), then delivered by `push::Notifier` from a spawned task: delivery
//! waits for retries and never blocks evaluation. **One server process per
//! database**: replicas would each evaluate every alert.
//! Client contract: `docs/api-alerts.md`.

pub mod eval;
pub mod handlers;
pub mod model;
mod requests;
mod runner;

use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use axum::{
    Router,
    routing::{get, post},
};
use candela_model::{Instrument, Symbol, Timeframe};
use candela_pine::Limits;
use serde::Serialize;
use serde_json::Value;
use sqlx::PgPool;
use tokio::sync::{Semaphore, broadcast, oneshot};
use uuid::Uuid;

pub use model::{AlertCondition, AlertState, AlertView, Frequency, PineTrigger, TriggerView};

use crate::{
    AppState,
    error::{ApiError, ApiResult},
    market::{Gateway, Resolved},
    paper::handlers::ms,
    push::{self, Channel},
};

/// Buffered WebSocket notices per user before a slow connection lags.
const NOTICE_CAPACITY: usize = 256;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/alerts",
            get(handlers::list_alerts).post(handlers::create_alert),
        )
        .route("/alerts/log", get(handlers::list_alert_log))
        .route(
            "/alerts/{id}",
            get(handlers::get_alert)
                .patch(handlers::update_alert)
                .delete(handlers::delete_alert),
        )
        .route("/alerts/{id}/pause", post(handlers::pause_alert))
        .route("/alerts/{id}/resume", post(handlers::resume_alert))
        .route("/alerts/{id}/triggers", get(handlers::list_alert_triggers))
}

/// Tuning knobs (tests use short delays).
#[derive(Debug, Clone)]
pub struct AlertsOptions {
    /// History bars a Pine alert runs before going live.
    pub warmup_bars: usize,
    /// Limits of every Pine alert's runtime: a script over them is paused
    /// with an error.
    pub limits: Limits,
    /// Retry delays when a symbol cannot be resolved or its history loaded.
    pub retry_min: Duration,
    pub retry_max: Duration,
    /// Warm-ups (history fetch + Pine run) at the same time, so a restart
    /// does not hit the providers with every alert at once.
    pub warmup_concurrency: usize,
}

impl Default for AlertsOptions {
    fn default() -> Self {
        Self {
            warmup_bars: 1000,
            limits: Limits {
                time_budget_ms: Some(250.0),
                ..Limits::default()
            },
            retry_min: Duration::from_secs(5),
            retry_max: Duration::from_secs(300),
            warmup_concurrency: 4,
        }
    }
}

/// A change pushed to the user's WebSocket connections (`alerts_subscribe`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Notice {
    /// An alert fired; `delivery` is still `null`.
    Triggered {
        alert_id: Uuid,
        trigger: TriggerView,
    },
    /// An alert was created or changed (by the user or the server).
    State(Box<AlertView>),
    /// An alert was deleted.
    Deleted { alert_id: Uuid },
}

/// The alerts engine. Cheap to clone.
#[derive(Clone)]
pub struct Alerts(Arc<Inner>);

struct Inner {
    db: PgPool,
    market: Arc<Gateway>,
    push: push::Notifier,
    options: AlertsOptions,
    /// Running tasks by alert id. Dropping a `Task` stops it.
    tasks: Mutex<HashMap<Uuid, Task>>,
    notices: Mutex<HashMap<Uuid, broadcast::Sender<Notice>>>,
    /// Instruments by source symbol.
    instruments: Mutex<HashMap<String, Instrument>>,
    warmups: Semaphore,
    next_task: AtomicU64,
}

struct Task {
    revision: i64,
    /// Unique per task, so a task that ends never forgets its successor.
    seq: u64,
    _stop: oneshot::Sender<()>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // Every critical section leaves its map consistent.
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An `alerts` row.
#[derive(Debug, Clone)]
pub(crate) struct AlertRow {
    pub id: Uuid,
    pub user_id: Uuid,
    pub name: String,
    pub symbol: String,
    pub timeframe: String,
    pub condition: Value,
    pub frequency: String,
    pub message: String,
    pub channels: Vec<String>,
    pub state: String,
    pub error: Option<String>,
    pub expires_at: Option<time::OffsetDateTime>,
    pub revision: i64,
    pub trigger_count: i64,
    pub last_triggered_at: Option<time::OffsetDateTime>,
    pub created_at: time::OffsetDateTime,
    pub updated_at: time::OffsetDateTime,
    /// `"owner/Name/version" -> source` of the imported Pine libraries.
    pub libraries: Value,
}

fn corrupt(what: &str, id: Uuid) -> ApiError {
    ApiError::internal(anyhow::anyhow!("alert {id}: invalid stored {what}"))
}

impl AlertRow {
    pub fn condition(&self) -> ApiResult<AlertCondition> {
        serde_json::from_value(self.condition.clone()).map_err(|_| corrupt("condition", self.id))
    }

    pub fn libraries(&self) -> ApiResult<BTreeMap<String, String>> {
        serde_json::from_value(self.libraries.clone()).map_err(|_| corrupt("libraries", self.id))
    }

    pub fn state(&self) -> ApiResult<AlertState> {
        AlertState::parse(&self.state).ok_or_else(|| corrupt("state", self.id))
    }

    pub fn frequency(&self) -> ApiResult<Frequency> {
        Frequency::parse(&self.frequency).ok_or_else(|| corrupt("frequency", self.id))
    }

    pub fn channels(&self) -> ApiResult<Vec<Channel>> {
        self.channels
            .iter()
            .map(|c| model::parse_channel(c).ok_or_else(|| corrupt("channel", self.id)))
            .collect()
    }

    pub fn view(&self) -> ApiResult<AlertView> {
        Ok(AlertView {
            id: self.id,
            name: self.name.clone(),
            symbol: self.symbol.clone(),
            timeframe: self.timeframe.clone(),
            condition: self.condition()?,
            frequency: self.frequency()?,
            message: self.message.clone(),
            channels: self.channels()?,
            state: self.state()?,
            error: self.error.clone(),
            expires_at: self.expires_at.map(ms),
            trigger_count: self.trigger_count,
            last_triggered_at: self.last_triggered_at.map(ms),
            libraries: self.libraries()?.into_keys().collect(),
            created_at: ms(self.created_at),
            updated_at: ms(self.updated_at),
        })
    }
}

/// Everything a task needs about its alert.
#[derive(Debug, Clone)]
pub(crate) struct Job {
    pub id: Uuid,
    pub user: Uuid,
    pub revision: i64,
    pub name: String,
    pub symbol: Symbol,
    pub timeframe: Timeframe,
    pub condition: AlertCondition,
    pub frequency: Frequency,
    pub message: String,
    pub channels: Vec<Channel>,
    pub expires_at: Option<i64>,
    /// Imported Pine library sources by path.
    pub libraries: BTreeMap<String, String>,
}

impl Job {
    fn from_row(row: &AlertRow) -> ApiResult<Self> {
        Ok(Self {
            id: row.id,
            user: row.user_id,
            revision: row.revision,
            name: row.name.clone(),
            symbol: row.symbol.parse().map_err(|_| corrupt("symbol", row.id))?,
            timeframe: row
                .timeframe
                .parse()
                .map_err(|_| corrupt("timeframe", row.id))?,
            condition: row.condition()?,
            frequency: row.frequency()?,
            message: row.message.clone(),
            channels: row.channels()?,
            expires_at: row.expires_at.map(ms),
            libraries: row.libraries()?,
        })
    }
}

impl Alerts {
    pub fn new(db: PgPool, market: Arc<Gateway>, push: push::Notifier) -> Self {
        Self::with_options(db, market, push, AlertsOptions::default())
    }

    pub fn with_options(
        db: PgPool,
        market: Arc<Gateway>,
        push: push::Notifier,
        options: AlertsOptions,
    ) -> Self {
        let warmups = Semaphore::new(options.warmup_concurrency.max(1));
        Self(Arc::new(Inner {
            db,
            market,
            push,
            options,
            tasks: Mutex::default(),
            notices: Mutex::default(),
            instruments: Mutex::default(),
            warmups,
            next_task: AtomicU64::new(0),
        }))
    }

    /// Starts every active alert (each warms up from history first). Needs
    /// a Tokio runtime; does nothing without one.
    pub fn start(&self) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let alerts = self.clone();
        tokio::spawn(async move {
            if let Err(err) = alerts.load_all().await {
                tracing::error!(error = %err, "cannot load alerts");
            }
        });
    }

    async fn load_all(&self) -> ApiResult<()> {
        let rows = sqlx::query_as!(
            AlertRow,
            "SELECT * FROM alerts WHERE state = 'active' ORDER BY created_at"
        )
        .fetch_all(&self.0.db)
        .await?;
        for row in &rows {
            self.sync(row);
        }
        tracing::info!(count = rows.len(), "alerts started");
        Ok(())
    }

    /// Number of running alert tasks (for tests and metrics).
    pub fn running(&self) -> usize {
        lock(&self.0.tasks).len()
    }

    /// Makes the running task match `row` (after a write through the API):
    /// stops the old task and starts a new one if the alert is active.
    /// Rows not newer than the running task's revision are ignored (every
    /// write through the API bumps the revision).
    pub(crate) fn sync(&self, row: &AlertRow) {
        let mut tasks = lock(&self.0.tasks);
        if tasks
            .get(&row.id)
            .is_some_and(|t| t.revision >= row.revision)
        {
            return;
        }
        tasks.remove(&row.id);
        if row.state != AlertState::Active.as_str() {
            return;
        }
        let job = match Job::from_row(row) {
            Ok(job) => job,
            Err(err) => {
                tracing::error!(alert = %row.id, error = %err, "cannot start alert");
                return;
            }
        };
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let (stop, stopped) = oneshot::channel();
        let seq = self.0.next_task.fetch_add(1, Ordering::Relaxed);
        tasks.insert(
            row.id,
            Task {
                revision: row.revision,
                seq,
                _stop: stop,
            },
        );
        tokio::spawn(runner::run(Arc::downgrade(&self.0), job, seq, stopped));
    }

    /// Stops a deleted alert's task.
    pub(crate) fn forget(&self, id: Uuid) {
        lock(&self.0.tasks).remove(&id);
    }

    /// A receiver of `user`'s alert notices.
    pub fn subscribe(&self, user: Uuid) -> broadcast::Receiver<Notice> {
        lock(&self.0.notices)
            .entry(user)
            .or_insert_with(|| broadcast::channel(NOTICE_CAPACITY).0)
            .subscribe()
    }

    pub(crate) fn notify(&self, user: Uuid, notice: Notice) {
        self.0.notify(user, notice);
    }
}

impl Inner {
    fn notify(&self, user: Uuid, notice: Notice) {
        let mut channels = lock(&self.notices);
        if let Some(tx) = channels.get(&user)
            && tx.send(notice).is_err()
        {
            channels.remove(&user);
        }
    }

    /// Resolves `symbol` for `user` and fetches its instrument (cached by
    /// source symbol).
    async fn instrument(&self, user: Uuid, symbol: &Symbol) -> ApiResult<(Resolved, Instrument)> {
        let resolved = self.market.resolve(&self.db, user, symbol).await?;
        let key = resolved.source.to_string();
        if let Some(instrument) = lock(&self.instruments).get(&key).cloned() {
            return Ok((resolved, instrument));
        }
        let instrument = resolved
            .provider
            .instrument(resolved.source.ticker())
            .await?;
        lock(&self.instruments).insert(key, instrument.clone());
        Ok((resolved, instrument))
    }

    /// Forgets a task that ended by itself.
    fn finished(&self, id: Uuid, seq: u64) {
        let mut tasks = lock(&self.tasks);
        if tasks.get(&id).is_some_and(|t| t.seq == seq) {
            tasks.remove(&id);
        }
    }
}

impl AppState {
    /// Checks an alert's symbol for `user` (resolvable, instrument known).
    pub(crate) async fn check_alert_symbol(&self, user: Uuid, symbol: &Symbol) -> ApiResult<()> {
        self.alerts.0.instrument(user, symbol).await.map(|_| ())
    }
}
