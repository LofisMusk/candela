//! Other symbols and timeframes for Pine alerts (`request.security`,
//! `request.security_lower_tf`).
//!
//! The runtime does no I/O: before the warm-up the runner asks it which series
//! the script requests ([`candela_pine::Runtime::requests`]), resolves each as
//! the alert's owner sees it, joins its hub channel (shared with charts and
//! other alerts), loads its history through the gateway and pushes it in. Live
//! bar updates of the requested series are forwarded into one channel; the
//! runner pushes the ones received so far into the runtime before it evaluates
//! the chart updates of the same batch, so the script never sees a requested
//! update that arrived after the chart update it runs on.
//!
//! Series that cannot be resolved (unknown symbol, no provider for it) become
//! [`candela_pine::Runtime::set_request_error`]: the script stops with that
//! message unless the call passes `ignore_invalid_symbol = true`.

use std::str::FromStr;

use candela_model::{Bar, Symbol, Timeframe};
use candela_pine::{DataRequest, Runtime};
use tokio::{
    sync::{broadcast, mpsc},
    task::JoinHandle,
};

use super::{Inner, Job, eval::Evaluator, runner::syminfo};
use crate::{
    error::ApiError,
    market::{
        hub::{HubEvent, StreamStatus},
        now_ms,
    },
};

/// Most series a Pine alert may request (each one is a live subscription and
/// a history load).
pub const MAX_REQUEST_SERIES: usize = 8;
/// History bars loaded before the alert's warm-up window, so requested `ta.*`
/// values are warmed up too.
pub const WARMUP_BARS: usize = 500;
/// Most bars loaded per requested series.
pub const MAX_BARS: usize = 5000;

/// A live update of requested series `index`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Update {
    pub index: usize,
    pub bar: Bar,
    pub closed: bool,
}

/// What the forwarding tasks report.
#[derive(Debug)]
pub enum Event {
    Bar(Update),
    /// Updates were lost (lag, or the upstream reconnected): warm up again.
    Gap,
    /// The hub closed the channel (keys changed): resolve again.
    Closed,
}

/// Why setting up the requested series failed.
#[derive(Debug)]
pub enum SetupError {
    /// The alert cannot run like this: pause it with this message.
    Pause(String),
    /// Something that may work later.
    Retry(String),
}

/// The requested series of one alert session. Dropping it stops the
/// forwarding tasks, which unsubscribes their hub channels.
#[derive(Debug, Default)]
pub struct Feeds {
    /// `(symbol, timeframe)` of each series, as the runtime names them.
    series: Vec<(String, String)>,
    tasks: Vec<JoinHandle<()>>,
    rx: Option<mpsc::UnboundedReceiver<Event>>,
}

impl Drop for Feeds {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
    }
}

impl Feeds {
    /// The next event; pends forever without feeds.
    pub async fn recv(&mut self) -> Option<Event> {
        match &mut self.rx {
            Some(rx) => rx.recv().await,
            None => std::future::pending().await,
        }
    }

    /// An event that is already waiting.
    pub fn try_recv(&mut self) -> Option<Event> {
        self.rx.as_mut()?.try_recv().ok()
    }

    /// The series names for [`apply`].
    pub fn names(&self) -> Vec<(String, String)> {
        self.series.clone()
    }
}

/// Adds the requests of `more` that `into` does not have yet (same symbol
/// and timeframe).
pub fn merge(into: &mut Vec<DataRequest>, more: &[DataRequest]) {
    for r in more {
        if !into
            .iter()
            .any(|k| k.symbol == r.symbol && k.timeframe == r.timeframe)
        {
            into.push(r.clone());
        }
    }
}

/// Requested updates waiting for the next chart update. Forming updates of
/// one bar replace each other (bar updates are whole bars), so the buffer
/// stays small however quiet the chart's symbol is.
#[derive(Debug, Default)]
pub struct Pending(Vec<Update>);

impl Pending {
    /// Adds an update, replacing an earlier forming update of the same bar.
    pub fn push(&mut self, u: Update) {
        if let Some(prev) = self
            .0
            .iter_mut()
            .rev()
            .find(|p| p.index == u.index)
            .filter(|p| !p.closed && p.bar.time == u.bar.time)
        {
            *prev = u;
            return;
        }
        self.0.push(u);
    }

    /// The updates in arrival order, emptying the buffer.
    pub fn take(&mut self) -> Vec<Update> {
        std::mem::take(&mut self.0)
    }

    /// How many updates wait.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

/// Pushes live updates of requested series into the alert's runtime (before
/// the chart updates of the same batch run).
pub fn apply(eval: &mut Evaluator, names: &[(String, String)], updates: &[Update]) {
    let Some(rt) = eval.pine_runtime() else {
        return;
    };
    for u in updates {
        if let Some((sym, tf)) = names.get(u.index) {
            rt.update_request_bar(sym, tf, &u.bar, u.closed);
        }
    }
}

/// How many of the latest bars to load for `r` when the alert's own warm-up
/// starts at `start` (UTC ms): that span plus [`WARMUP_BARS`] for higher
/// timeframes, only the span for intrabars, at most `calc_bars_count`.
pub fn bars_to_load(r: &DataRequest, tf: Timeframe, start: Option<i64>, now: i64) -> usize {
    let len = tf.nominal_ms().max(1);
    let span = start.map_or(0, |s| (now - s).max(0));
    let mut n = usize::try_from((span + len - 1) / len).unwrap_or(MAX_BARS);
    n = n.saturating_add(if r.lower { 1 } else { WARMUP_BARS });
    if let Some(c) = r.calc_bars_count {
        n = n.min(c.saturating_add(1));
    }
    n.clamp(1, MAX_BARS)
}

/// Whether the last loaded bar is still forming at `now`.
pub fn last_is_forming(bars: &[Bar], tf: Timeframe, now: i64) -> bool {
    bars.last().is_some_and(|b| b.time + tf.nominal_ms() > now)
}

/// Finds the series the alert's script requests, loads them into its
/// runtime and starts their live feeds. `known` are series found earlier
/// (requests the first-bar discovery cannot see, e.g. inside an `if`); they
/// are loaded too. `start` is the first bar of the alert's own warm-up
/// history. Price alerts request nothing.
pub async fn setup(
    inner: &Inner,
    job: &Job,
    eval: &mut Evaluator,
    known: &[DataRequest],
    start: Option<i64>,
) -> Result<Feeds, SetupError> {
    let Some(rt) = eval.pine_runtime() else {
        return Ok(Feeds::default());
    };
    let mut requests = rt.requests();
    merge(&mut requests, known);
    if requests.is_empty() {
        return Ok(Feeds::default());
    }
    if requests.len() > MAX_REQUEST_SERIES {
        return Err(SetupError::Pause(format!(
            "the script requests {} other symbols or timeframes; alerts allow at most {MAX_REQUEST_SERIES}",
            requests.len()
        )));
    }
    let (tx, rx) = mpsc::unbounded_channel();
    let mut feeds = Feeds {
        series: Vec::new(),
        tasks: Vec::new(),
        rx: Some(rx),
    };
    for r in requests {
        let index = feeds.series.len();
        feeds.series.push((r.symbol.clone(), r.timeframe.clone()));
        if let Some(task) = load(inner, job, rt, &r, index, start, tx.clone()).await? {
            feeds.tasks.push(task);
        }
    }
    Ok(feeds)
}

/// Loads one series; `Ok(None)` when it was marked unavailable instead.
async fn load(
    inner: &Inner,
    job: &Job,
    rt: &mut Runtime,
    r: &DataRequest,
    index: usize,
    start: Option<i64>,
    tx: mpsc::UnboundedSender<Event>,
) -> Result<Option<JoinHandle<()>>, SetupError> {
    let unavailable = |rt: &mut Runtime, why: &str| {
        rt.set_request_error(
            &r.symbol,
            &r.timeframe,
            &format!("cannot load {} ({}): {why}", r.symbol, r.timeframe),
        );
        Ok(None)
    };
    let Ok(symbol) = Symbol::from_str(&r.symbol) else {
        return unavailable(rt, "not a PROVIDER:TICKER symbol");
    };
    let Ok(tf) = Timeframe::from_str(&r.timeframe) else {
        return unavailable(rt, "unsupported timeframe");
    };
    let (resolved, instrument) = match inner.instrument(job.user, &symbol).await {
        Ok(found) => found,
        Err(e @ (ApiError::UnknownSymbol | ApiError::NotFound | ApiError::Unsupported(_))) => {
            return unavailable(rt, &e.to_string());
        }
        Err(e) => return Err(SetupError::Retry(format!("{}: {e}", r.symbol))),
    };
    rt.set_request_symbol_info(&r.symbol, syminfo(&symbol, &instrument));
    // Join the channel first so no update between history and live is lost.
    let (mut sub, rx) = inner.market.hub.subscribe(
        resolved.owner,
        resolved.provider.clone(),
        instrument.clone(),
    );
    if let Some(seeder) = sub.add_timeframe(tf) {
        let seed = inner
            .market
            .seed(&inner.db, &resolved, &instrument, tf)
            .await;
        seeder.seed(seed);
    }
    let now = now_ms();
    let limit = bars_to_load(r, tf, start, now);
    let bars = match inner
        .market
        .last_bars(&inner.db, &resolved, tf, now + 1, limit, now)
        .await
    {
        Ok(bars) => bars,
        Err(ApiError::Unsupported(why)) => return unavailable(rt, &why),
        Err(e) => return Err(SetupError::Retry(format!("{}: {e}", r.symbol))),
    };
    rt.set_request_bars(
        &r.symbol,
        &r.timeframe,
        &bars,
        last_is_forming(&bars, tf, now),
    );
    let task = tokio::spawn(forward(sub, rx, tf, index, tx));
    Ok(Some(task))
}

/// Forwards one hub channel's bar updates (holding the subscription).
async fn forward(
    sub: crate::market::hub::Subscription,
    mut rx: broadcast::Receiver<HubEvent>,
    tf: Timeframe,
    index: usize,
    tx: mpsc::UnboundedSender<Event>,
) {
    let _sub = sub;
    let mut upstream_down = false;
    loop {
        let event = match rx.recv().await {
            Ok(HubEvent::Bar {
                timeframe,
                bar,
                closed,
            }) if timeframe == tf => Event::Bar(Update { index, bar, closed }),
            Ok(HubEvent::Status(StreamStatus::Reconnecting)) => {
                upstream_down = true;
                continue;
            }
            Ok(HubEvent::Status(StreamStatus::Live)) if upstream_down => Event::Gap,
            Ok(HubEvent::Status(StreamStatus::Closed))
            | Err(broadcast::error::RecvError::Closed) => {
                let _ = tx.send(Event::Closed);
                return;
            }
            Err(broadcast::error::RecvError::Lagged(_)) => Event::Gap,
            Ok(_) => continue,
        };
        if tx.send(event).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: i64 = 3_600_000;

    fn req(lower: bool, calc: Option<usize>) -> DataRequest {
        DataRequest {
            symbol: "X:A".into(),
            timeframe: "1D".into(),
            lower,
            calc_bars_count: calc,
        }
    }

    #[test]
    fn history_covers_the_warm_up_span() {
        let now = 1000 * H;
        let start = Some(now - 240 * H); // 10 days
        assert_eq!(
            bars_to_load(&req(false, None), Timeframe::Days(1), start, now),
            10 + WARMUP_BARS
        );
        assert_eq!(
            bars_to_load(&req(true, None), Timeframe::Minutes(60), start, now),
            241
        );
        assert_eq!(
            bars_to_load(&req(true, None), Timeframe::Minutes(1), start, now),
            MAX_BARS
        );
        assert_eq!(
            bars_to_load(&req(false, Some(20)), Timeframe::Days(1), start, now),
            21
        );
        assert_eq!(
            bars_to_load(&req(false, None), Timeframe::Days(1), None, now),
            WARMUP_BARS
        );
    }

    fn bar(t: i64, close: f64) -> Bar {
        Bar {
            time: t,
            open: 1.0,
            high: close,
            low: 1.0,
            close,
            volume: 1.0,
        }
    }

    #[test]
    fn pending_updates_keep_closes_and_the_latest_tick() {
        let mut p = Pending::default();
        let u = |index, t, close, closed| Update {
            index,
            bar: bar(t, close),
            closed,
        };
        p.push(u(0, 0, 1.0, false));
        p.push(u(1, 0, 5.0, false));
        p.push(u(0, 0, 2.0, false));
        p.push(u(0, 0, 3.0, true));
        p.push(u(0, H, 4.0, false));
        p.push(u(0, H, 4.5, false));
        assert_eq!(p.len(), 3);
        assert_eq!(
            p.take(),
            [u(0, 0, 3.0, true), u(1, 0, 5.0, false), u(0, H, 4.5, false)]
        );
        assert_eq!(p.len(), 0);
    }

    #[test]
    fn merge_skips_known_series() {
        let mut a = vec![req(false, None)];
        let mut other = req(true, None);
        other.timeframe = "1".into();
        merge(&mut a, &[req(false, Some(3)), other.clone()]);
        assert_eq!(a, vec![req(false, None), other]);
    }

    #[test]
    fn forming_bars() {
        let bar = |t| Bar {
            time: t,
            open: 1.0,
            high: 1.0,
            low: 1.0,
            close: 1.0,
            volume: 1.0,
        };
        assert!(last_is_forming(
            &[bar(0), bar(24 * H)],
            Timeframe::Days(1),
            30 * H
        ));
        assert!(!last_is_forming(&[bar(0)], Timeframe::Days(1), 30 * H));
        assert!(!last_is_forming(&[], Timeframe::Days(1), 30 * H));
    }
}
