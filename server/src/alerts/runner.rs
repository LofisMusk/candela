//! One task per active alert: subscribe, warm up, evaluate, record.

use std::{
    sync::{Arc, Weak},
    time::Duration,
};

use candela_model::{Bar, Instrument, InstrumentKind, Symbol};
use candela_pine::{DataRequest, HostContext, RuntimeError, SymInfo};
use tokio::{
    sync::{broadcast, oneshot},
    time::Instant,
};

use super::{
    AlertRow, Inner, Job, Notice,
    eval::{Evaluator, Fire, Gate, PineEval},
    model::{self, AlertCondition, PineTrigger, TriggerView},
    requests::{self, Pending, SetupError},
};
use crate::{
    error::ApiError,
    market::{
        hub::{HubEvent, StreamStatus},
        now_ms,
    },
    paper::handlers::ms,
    push::Notification,
};

/// Longest stored error message.
const MAX_ERROR_CHARS: usize = 1000;

/// How a session ended.
enum Outcome {
    /// [`super::Alerts`] stopped the task (it may already run a newer one).
    Stopped,
    /// The alert stopped by itself (paused, triggered, expired, changed or
    /// deleted).
    Stop,
    /// The hub closed the channel (e.g. the owner's keys changed): start over.
    Resubscribe,
    /// Something failed that may work later.
    Retry(String),
    /// The script reached `request.*` series that were not loaded: start
    /// over at once and load them too.
    Reload,
}

/// Runs `job` until `stop` fires (dropped by [`super::Alerts::sync`]) or
/// the alert stops by itself.
pub(super) async fn run(inner: Weak<Inner>, job: Job, task: u64, mut stop: oneshot::Receiver<()>) {
    let (retry_min, retry_max) = match inner.upgrade() {
        Some(i) => (i.options.retry_min, i.options.retry_max),
        None => return,
    };
    let mut delay = retry_min;
    // `request.*` series found while running (not by the first-bar
    // discovery); every new session loads them up front.
    let mut known = Vec::new();
    loop {
        let outcome = session(&inner, &job, &mut stop, &mut known).await;
        let wait = match outcome {
            Outcome::Stopped => return,
            Outcome::Stop => break,
            Outcome::Resubscribe => {
                delay = retry_min;
                retry_min
            }
            Outcome::Reload => Duration::ZERO,
            Outcome::Retry(reason) => {
                tracing::warn!(alert = %job.id, symbol = %job.symbol, %reason, "alert retrying");
                let wait = delay;
                delay = (delay * 2).min(retry_max);
                wait
            }
        };
        tokio::select! {
            _ = &mut stop => return,
            () = tokio::time::sleep(wait) => {}
        }
    }
    if let Some(inner) = inner.upgrade() {
        inner.finished(job.id, task);
    }
}

/// `syminfo.*` and `timeframe.period` as the web app sets them for the
/// chart (`apps/web/src/chart/scriptContext.ts`), so a script computes the
/// same values on the server.
pub(crate) fn host_context(job: &Job, instrument: &Instrument) -> HostContext {
    HostContext {
        syminfo: syminfo(&job.symbol, instrument),
        timeframe: job.timeframe.to_string(),
        inputs: Default::default(),
    }
}

/// `syminfo.*` of `symbol` (also for symbols requested with `request.*`).
pub(crate) fn syminfo(symbol: &Symbol, instrument: &Instrument) -> SymInfo {
    let kind = match instrument.kind {
        InstrumentKind::Perpetual => "crypto".to_owned(),
        other => serde_json::to_value(other)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| "other".to_owned()),
    };
    let json = serde_json::to_value(instrument).unwrap_or_default();
    let text = |key: &str| {
        json.get(key)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_owned()
    };
    let defaults = SymInfo::default();
    SymInfo {
        ticker: symbol.ticker().to_owned(),
        prefix: if instrument.exchange.is_empty() {
            symbol.provider().to_owned()
        } else {
            instrument.exchange.clone()
        },
        description: instrument.name.clone(),
        currency: if instrument.currency.is_empty() {
            defaults.currency
        } else {
            instrument.currency.clone()
        },
        basecurrency: instrument.base_currency.clone().unwrap_or_default(),
        kind,
        mintick: if instrument.tick_size > 0.0 {
            instrument.tick_size
        } else {
            defaults.mintick
        },
        pointvalue: 1.0,
        timezone: text("timezone"),
        session: text("session"),
    }
}

/// The evaluator of `job` and the default notification title.
fn evaluator(
    inner: &Inner,
    job: &Job,
    instrument: &Instrument,
    last: Option<(i64, i64)>,
) -> Result<(Evaluator, String), String> {
    let gate = Gate::new(job.frequency, last);
    let host = host_context(job, instrument);
    match &job.condition {
        AlertCondition::Pine {
            source,
            inputs,
            trigger,
        } => {
            let spec =
                model::compile_pine(source, inputs, trigger, &job.libraries).map_err(|errs| {
                    let first = errs.first().map(|e| e.message.clone()).unwrap_or_default();
                    format!("the script no longer compiles: {first}")
                })?;
            let info = spec.program.info();
            let what = match trigger {
                PineTrigger::AlertCondition { id } => info
                    .alert_conditions
                    .iter()
                    .find(|a| a.id == *id)
                    .map(|a| a.title.clone())
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| info.shorttitle.clone()),
                PineTrigger::AnyAlertCall => info.shorttitle.clone(),
            };
            let title = format!("{}: {what}", job.symbol);
            let eval = PineEval::new(spec, host, inner.options.limits.clone(), &job.message);
            Ok((Evaluator::pine(eval, gate), title))
        }
        cond => {
            let title = format!("{}: {}", job.symbol, cond.describe());
            Ok((
                Evaluator::price(cond.clone(), host, &job.message, gate),
                title,
            ))
        }
    }
}

fn runtime_error(err: &RuntimeError) -> String {
    let mut msg = format!(
        "Pine runtime error on bar {}: {}",
        err.bar_index, err.message
    );
    if msg.chars().count() > MAX_ERROR_CHARS {
        msg = msg.chars().take(MAX_ERROR_CHARS - 1).collect();
        msg.push('…');
    }
    msg
}

async fn sleep_until_ms(at: Option<i64>) {
    match at {
        Some(at) => {
            let left = u64::try_from(at.saturating_sub(now_ms())).unwrap_or(0);
            tokio::time::sleep_until(Instant::now() + Duration::from_millis(left)).await;
        }
        None => std::future::pending().await,
    }
}

/// After a runtime error: adds the `request.*` series the script reached
/// without data to `known`; `true` if there were new ones (start over and
/// load them).
fn late_requests(eval: &mut Evaluator, known: &mut Vec<DataRequest>) -> bool {
    let Some(rt) = eval.pine_runtime() else {
        return false;
    };
    let missing = rt.missing_requests();
    let before = known.len();
    requests::merge(known, &missing);
    known.len() > before
}

/// Handles an event of the requested series' feeds; `Some` ends the session.
fn feed_event(event: Option<requests::Event>, pending: &mut Pending) -> Option<Outcome> {
    match event? {
        requests::Event::Bar(update) => {
            pending.push(update);
            None
        }
        // A requested series with a hole: warm up again, like the chart's own.
        requests::Event::Gap | requests::Event::Closed => Some(Outcome::Resubscribe),
    }
}

/// Notices when bar updates may have been lost.
#[derive(Debug, Default)]
struct GapWatch {
    upstream_down: bool,
}

impl GapWatch {
    /// Whether `event` means updates were lost: the receiver lagged behind
    /// the channel, or the upstream is live again after reconnecting (trades
    /// of the outage never reached the bar aggregator).
    fn lost(&mut self, event: &Result<HubEvent, broadcast::error::RecvError>) -> bool {
        match event {
            Err(broadcast::error::RecvError::Lagged(_)) => true,
            Ok(HubEvent::Status(StreamStatus::Reconnecting)) => {
                self.upstream_down = true;
                false
            }
            Ok(HubEvent::Status(StreamStatus::Live)) => std::mem::take(&mut self.upstream_down),
            _ => false,
        }
    }
}

/// Keeps closed updates and the newest update of each bar: intermediate
/// ticks of a bar are skipped when evaluation falls behind (bar updates are
/// whole bars, so only the latest matters).
fn coalesce(batch: Vec<(Bar, bool)>) -> Vec<(Bar, bool)> {
    let mut out: Vec<(Bar, bool)> = Vec::with_capacity(batch.len());
    for (bar, closed) in batch {
        if let Some(last) = out.last_mut()
            && !last.1
            && last.0.time == bar.time
        {
            *last = (bar, closed);
            continue;
        }
        out.push((bar, closed));
    }
    out
}

/// Evaluates a batch; returns the fires and the first runtime error.
fn evaluate(eval: &mut Evaluator, batch: &[(Bar, bool)]) -> (Vec<Fire>, Option<RuntimeError>) {
    let mut fires = Vec::new();
    for (bar, closed) in batch {
        match eval.update(bar, *closed, now_ms()) {
            Ok(Some(fire)) => {
                let last = fire.last;
                fires.push(fire);
                if last {
                    break;
                }
            }
            Ok(None) => {}
            Err(err) => return (fires, Some(err)),
        }
    }
    (fires, None)
}

/// Runs `f` on the evaluator, on a blocking thread for Pine alerts.
async fn with_eval<T: Send + 'static>(
    eval: Evaluator,
    f: impl FnOnce(&mut Evaluator) -> T + Send + 'static,
) -> Option<(Evaluator, T)> {
    if eval.is_heavy() {
        tokio::task::spawn_blocking(move || {
            let mut eval = eval;
            let out = f(&mut eval);
            (eval, out)
        })
        .await
        .ok()
    } else {
        let mut eval = eval;
        let out = f(&mut eval);
        Some((eval, out))
    }
}

/// One subscription: resolve, subscribe, warm up, then evaluate live bars.
async fn session(
    inner: &Weak<Inner>,
    job: &Job,
    stop: &mut oneshot::Receiver<()>,
    known: &mut Vec<DataRequest>,
) -> Outcome {
    let Some(alerts) = inner.upgrade() else {
        return Outcome::Stop;
    };
    if job.expires_at.is_some_and(|t| t <= now_ms()) {
        alerts.expire(job).await;
        return Outcome::Stop;
    }
    let (resolved, instrument) = match alerts.instrument(job.user, &job.symbol).await {
        Ok(found) => found,
        Err(err) => return Outcome::Retry(err.to_string()),
    };
    let last = match alerts.last_fire(job).await {
        Ok(last) => last,
        Err(err) => return Outcome::Retry(err.to_string()),
    };
    let (eval, title) = match evaluator(&alerts, job, &instrument, last) {
        Ok(found) => found,
        Err(reason) => {
            alerts.pause_with_error(job, reason).await;
            return Outcome::Stop;
        }
    };
    // Join the channel first so no update between history and live is lost.
    let (mut sub, mut rx) = alerts.market.hub.subscribe(
        resolved.owner,
        resolved.provider.clone(),
        instrument.clone(),
    );
    if let Some(seeder) = sub.add_timeframe(job.timeframe) {
        let seed = alerts
            .market
            .seed(&alerts.db, &resolved, &instrument, job.timeframe)
            .await;
        seeder.seed(seed);
    }

    // Warm up (bounded concurrency).
    let eval = {
        let Ok(_permit) = alerts.warmups.acquire().await else {
            return Outcome::Stop;
        };
        let now = now_ms();
        let needed = eval.history_needed(alerts.options.warmup_bars);
        let history = match alerts
            .market
            .last_bars(&alerts.db, &resolved, job.timeframe, now + 1, needed, now)
            .await
        {
            Ok(bars) => bars,
            // Second timeframes and some ranges have no history: start empty.
            Err(ApiError::Unsupported(_)) => Vec::new(),
            Err(err) => return Outcome::Retry(err.to_string()),
        };
        // Other symbols and timeframes (`request.*`), before the warm-up.
        let mut eval = eval;
        let start = history.first().map(|b| b.time);
        let feeds = match requests::setup(&alerts, job, &mut eval, known, start).await {
            Ok(feeds) => feeds,
            Err(SetupError::Pause(reason)) => {
                alerts.pause_with_error(job, reason).await;
                return Outcome::Stop;
            }
            Err(SetupError::Retry(reason)) => return Outcome::Retry(reason),
        };
        match with_eval(eval, move |e| e.warm(&history, now)).await {
            Some((eval, Ok(()))) => (eval, feeds),
            Some((mut eval, Err(err))) => {
                if late_requests(&mut eval, known) {
                    return Outcome::Reload;
                }
                alerts.pause_with_error(job, runtime_error(&err)).await;
                return Outcome::Stop;
            }
            None => return Outcome::Retry("warm-up task failed".into()),
        }
    };
    drop(alerts);
    let (eval, mut feeds) = eval;
    let names = Arc::new(feeds.names());
    let mut pending = Pending::default();

    let mut eval = Some(eval);
    // Pine state depends on every bar: updates lost to a lag, or bars the
    // upstream missed while it reconnected, leave a hole that the next bar
    // cannot fill. A Pine alert then starts over and warms up from history
    // again (a full recompute, like a chart reload: `varip` state and the
    // realtime ticks seen so far are gone). Price conditions only need the
    // closes they keep and catch up with the next bar.
    let rewarm_on_gap = eval.as_ref().is_some_and(Evaluator::is_heavy);
    let mut watch = GapWatch::default();
    loop {
        let mut batch = Vec::new();
        let mut closed_channel = false;
        let mut gap = false;
        let mut take = |event: Result<HubEvent, broadcast::error::RecvError>,
                        batch: &mut Vec<(Bar, bool)>| {
            if watch.lost(&event) {
                tracing::debug!(alert = %job.id, ?event, "alert missed updates");
                gap = true;
            }
            match event {
                Ok(HubEvent::Bar {
                    timeframe,
                    bar,
                    closed,
                }) if timeframe == job.timeframe => batch.push((bar, closed)),
                Ok(HubEvent::Status(StreamStatus::Closed))
                | Err(broadcast::error::RecvError::Closed) => closed_channel = true,
                _ => {}
            }
        };
        tokio::select! {
            _ = &mut *stop => return Outcome::Stopped,
            () = sleep_until_ms(job.expires_at) => {
                if let Some(alerts) = inner.upgrade() {
                    alerts.expire(job).await;
                }
                return Outcome::Stop;
            }
            event = rx.recv() => take(event, &mut batch),
            event = feeds.recv() => {
                if let Some(outcome) = feed_event(event, &mut pending) {
                    return outcome;
                }
            }
        }
        // Requested updates received so far run before the chart's.
        while let Some(event) = feeds.try_recv() {
            if let Some(outcome) = feed_event(Some(event), &mut pending) {
                return outcome;
            }
        }
        loop {
            use broadcast::error::{RecvError, TryRecvError};
            match rx.try_recv() {
                Ok(event) => take(Ok(event), &mut batch),
                Err(TryRecvError::Lagged(n)) => take(Err(RecvError::Lagged(n)), &mut batch),
                Err(TryRecvError::Closed) => {
                    take(Err(RecvError::Closed), &mut batch);
                    break;
                }
                Err(TryRecvError::Empty) => break,
            }
        }
        if gap && rewarm_on_gap {
            // Bars after the hole would run on state that misses bars.
            tracing::info!(alert = %job.id, "alert missed bar updates: warming up again");
            return Outcome::Resubscribe;
        }
        if closed_channel && batch.is_empty() {
            return Outcome::Resubscribe;
        }
        if batch.is_empty() {
            continue;
        }
        let Some(current) = eval.take() else {
            return Outcome::Stop;
        };
        // Price conditions are cheap: they see every tick.
        let batch = if current.is_heavy() {
            coalesce(batch)
        } else {
            batch
        };
        let updates = pending.take();
        let names = names.clone();
        let Some((back, (fires, error))) = with_eval(current, move |e| {
            requests::apply(e, &names, &updates);
            evaluate(e, &batch)
        })
        .await
        else {
            return Outcome::Retry("evaluation task failed".into());
        };
        eval = Some(back);
        let Some(alerts) = inner.upgrade() else {
            return Outcome::Stop;
        };
        for fire in fires {
            match alerts.record(job, &title, fire).await {
                Ok(true) => {}
                // The alert changed, stopped or fired its only time.
                Ok(false) => return Outcome::Stop,
                Err(err) => {
                    tracing::error!(alert = %job.id, error = %err, "cannot record alert trigger")
                }
            }
        }
        if let Some(err) = error {
            if eval.as_mut().is_some_and(|e| late_requests(e, known)) {
                return Outcome::Reload;
            }
            alerts.pause_with_error(job, runtime_error(&err)).await;
            return Outcome::Stop;
        }
        if closed_channel {
            return Outcome::Resubscribe;
        }
    }
}

impl Inner {
    /// Bar time and wall time of the alert's latest trigger.
    async fn last_fire(&self, job: &Job) -> Result<Option<(i64, i64)>, sqlx::Error> {
        let row = sqlx::query!(
            "SELECT bar_time, fired_at FROM alert_triggers
             WHERE alert_id = $1 ORDER BY id DESC LIMIT 1",
            job.id
        )
        .fetch_optional(&self.db)
        .await?;
        Ok(row.map(|r| (r.bar_time, ms(r.fired_at))))
    }

    /// Records a fire, notifies WebSocket subscribers and starts delivery.
    /// `Ok(false)`: nothing to do any more (the alert is not active at this
    /// revision, or this was its `once`).
    async fn record(&self, job: &Job, title: &str, fire: Fire) -> Result<bool, sqlx::Error> {
        let fired_at =
            time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(now_ms()) * 1_000_000)
                .unwrap_or_else(|_| time::OffsetDateTime::now_utc());
        let row = sqlx::query!(
            r#"WITH a AS (
                 UPDATE alerts
                 SET trigger_count = trigger_count + 1, last_triggered_at = $3,
                     state = CASE WHEN $4 THEN 'triggered' ELSE state END,
                     updated_at = CASE WHEN $4 THEN now() ELSE updated_at END
                 WHERE id = $1 AND revision = $2 AND state = 'active'
                 RETURNING id, user_id)
               INSERT INTO alert_triggers (alert_id, user_id, fired_at, bar_time, price, message)
               SELECT id, user_id, $3, $5, $6, $7 FROM a
               RETURNING id, fired_at"#,
            job.id,
            job.revision,
            fired_at,
            fire.last,
            fire.bar.time,
            fire.bar.close,
            fire.message,
        )
        .fetch_optional(&self.db)
        .await?;
        let Some(row) = row else {
            return Ok(false);
        };
        let trigger = TriggerView {
            id: row.id,
            alert_id: job.id,
            fired_at: ms(row.fired_at),
            bar_time: fire.bar.time,
            price: fire.bar.close,
            message: fire.message.clone(),
            delivery: None,
        };
        self.notify(
            job.user,
            Notice::Triggered {
                alert_id: job.id,
                trigger,
            },
        );
        if fire.last {
            self.notify_state(job).await;
        }
        if !job.channels.is_empty() {
            let notification = Notification {
                title: if job.name.is_empty() {
                    title.to_owned()
                } else {
                    job.name.clone()
                },
                body: fire.message,
                url: Some(format!(
                    "/?symbol={}&interval={}&alert={}",
                    job.symbol, job.timeframe, job.id
                )),
                tag: Some(format!("alert-{}", job.id)),
            };
            tokio::spawn(deliver(
                self.db.clone(),
                self.push.clone(),
                job.user,
                job.channels.clone(),
                row.id,
                notification,
            ));
        }
        Ok(!fire.last)
    }

    /// Sends the current view of the alert to WebSocket subscribers.
    async fn notify_state(&self, job: &Job) {
        let row = sqlx::query_as!(AlertRow, "SELECT * FROM alerts WHERE id = $1", job.id)
            .fetch_optional(&self.db)
            .await;
        match row.map(|r| r.map(|r| r.view())) {
            Ok(Some(Ok(view))) => self.notify(job.user, Notice::State(Box::new(view))),
            Ok(None) => {}
            Ok(Some(Err(err))) => tracing::error!(alert = %job.id, error = %err, "bad alert row"),
            Err(err) => tracing::error!(alert = %job.id, error = %err, "cannot load alert"),
        }
    }

    async fn expire(&self, job: &Job) {
        let done = sqlx::query!(
            "UPDATE alerts SET state = 'expired', updated_at = now()
             WHERE id = $1 AND revision = $2 AND state = 'active'",
            job.id,
            job.revision
        )
        .execute(&self.db)
        .await;
        match done {
            Ok(r) if r.rows_affected() > 0 => self.notify_state(job).await,
            Ok(_) => {}
            Err(err) => tracing::error!(alert = %job.id, error = %err, "cannot expire alert"),
        }
    }

    pub(super) async fn pause_with_error(&self, job: &Job, error: String) {
        tracing::info!(alert = %job.id, %error, "alert paused");
        let done = sqlx::query!(
            "UPDATE alerts SET state = 'paused', error = $3, updated_at = now()
             WHERE id = $1 AND revision = $2 AND state = 'active'",
            job.id,
            job.revision,
            error
        )
        .execute(&self.db)
        .await;
        match done {
            Ok(r) if r.rows_affected() > 0 => self.notify_state(job).await,
            Ok(_) => {}
            Err(err) => tracing::error!(alert = %job.id, error = %err, "cannot pause alert"),
        }
    }
}

/// Sends one notification and stores the report on the trigger.
async fn deliver(
    db: sqlx::PgPool,
    push: crate::push::Notifier,
    user: uuid::Uuid,
    channels: Vec<crate::push::Channel>,
    trigger: i64,
    notification: Notification,
) {
    let report = match push.send(user, &notification, &channels).await {
        Ok(report) => report,
        Err(err) => {
            tracing::error!(trigger, error = %err, "alert delivery failed");
            return;
        }
    };
    let json = match serde_json::to_value(&report) {
        Ok(json) => json,
        Err(err) => {
            tracing::error!(trigger, error = %err, "cannot serialise delivery report");
            return;
        }
    };
    if let Err(err) = sqlx::query!(
        "UPDATE alert_triggers SET delivery = $2 WHERE id = $1",
        trigger,
        json
    )
    .execute(&db)
    .await
    {
        tracing::error!(trigger, error = %err, "cannot store delivery report");
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use candela_model::Timeframe;

    use super::*;

    fn bar(time: i64, close: f64) -> Bar {
        Bar {
            time,
            open: close,
            high: close,
            low: close,
            close,
            volume: 1.0,
        }
    }

    #[test]
    fn coalesces_ticks_of_a_bar() {
        let batch = vec![
            (bar(0, 1.0), false),
            (bar(0, 2.0), false),
            (bar(0, 3.0), true),
            (bar(1, 4.0), false),
            (bar(1, 5.0), false),
            (bar(2, 6.0), false),
        ];
        assert_eq!(
            coalesce(batch),
            vec![
                (bar(0, 3.0), true),
                (bar(1, 5.0), false),
                (bar(2, 6.0), false)
            ]
        );
        // A closed update is never merged into the next bar.
        let batch = vec![(bar(0, 1.0), true), (bar(0, 2.0), false)];
        assert_eq!(coalesce(batch.clone()), batch);
    }

    #[test]
    fn timeframe_text_matches_the_web_context() {
        assert_eq!(Timeframe::Days(1).to_string(), "1D");
        assert_eq!(Timeframe::Minutes(60).to_string(), "60");
    }

    #[test]
    fn gaps_are_lags_and_upstream_reconnects() {
        use broadcast::error::RecvError;
        let mut w = GapWatch::default();
        let status = |s| Ok(HubEvent::Status(s));
        assert!(
            !w.lost(&status(StreamStatus::Live)),
            "the first live is no gap"
        );
        assert!(w.lost(&Err(RecvError::Lagged(3))));
        assert!(!w.lost(&status(StreamStatus::Reconnecting)));
        assert!(!w.lost(&status(StreamStatus::Reconnecting)));
        assert!(w.lost(&status(StreamStatus::Live)), "back after an outage");
        assert!(!w.lost(&status(StreamStatus::Live)));
        let bar = HubEvent::Bar {
            timeframe: Timeframe::Minutes(1),
            bar: bar(0, 1.0),
            closed: true,
        };
        assert!(!w.lost(&Ok(bar)));
    }
}
