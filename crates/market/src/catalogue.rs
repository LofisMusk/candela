//! A provider's symbol list, kept in memory and loaded in the background.
//!
//! - Loading runs in a task of its own, one at a time: a caller that gives up
//!   does not cancel it, and the next one finds the result.
//! - Who asks while there is a copy gets it at once, however old, and an old
//!   one is replaced in the background.
//! - A failed load keeps the copy and is tried again after a pause, not by
//!   every caller.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use candela_model::Instrument;
use tokio::sync::watch;
use tokio::time::Instant;

use crate::{Error, Result};

/// How long a caller waits for the first copy. The load itself may take longer.
const WAIT: Duration = Duration::from_secs(9);
/// Pause after a failed load; doubles up to [`MAX_RETRY`].
const FIRST_RETRY: Duration = Duration::from_secs(5);
const MAX_RETRY: Duration = Duration::from_secs(60);

pub(crate) type List = Arc<Vec<Instrument>>;

#[derive(Debug)]
pub(crate) struct Catalogue {
    /// Age at which a copy is replaced.
    ttl: Duration,
    state: Arc<Mutex<State>>,
}

#[derive(Debug, Default)]
struct State {
    copy: Option<(Instant, List)>,
    /// Closes when the load that is running ends.
    loading: Option<watch::Receiver<()>>,
    failure: Option<Failure>,
}

#[derive(Debug)]
struct Failure {
    error: Error,
    pause: Duration,
    retry_at: Instant,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Catalogue {
    /// An empty catalogue. Nothing is loaded before somebody asks.
    pub(crate) fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            state: Arc::default(),
        }
    }

    /// The list, from memory if there is a copy. `load` fetches it and is only
    /// called when a load has to start; needs a Tokio runtime.
    pub(crate) async fn get<F>(&self, load: impl FnOnce() -> F) -> Result<List>
    where
        F: Future<Output = Result<Vec<Instrument>>> + Send + 'static,
    {
        let mut done = {
            let mut state = lock(&self.state);
            self.refresh_locked(&mut state, load);
            if let Some((_, list)) = &state.copy {
                return Ok(list.clone());
            }
            match (&state.loading, &state.failure) {
                (Some(done), _) => done.clone(),
                (None, Some(failure)) => return Err(failure.error.clone()),
                (None, None) => return Err(stopped()),
            }
        };
        // Nothing is ever sent: the channel closes when the load is over.
        if tokio::time::timeout(WAIT, done.changed()).await.is_err() {
            return Err(Error::Transport("the symbol list is still loading".into()));
        }
        let state = lock(&self.state);
        match (&state.copy, &state.failure) {
            (Some((_, list)), _) => Ok(list.clone()),
            (None, Some(failure)) => Err(failure.error.clone()),
            (None, None) => Err(stopped()),
        }
    }

    /// Starts loading if there is no fresh copy, without waiting for it.
    pub(crate) fn refresh<F>(&self, load: impl FnOnce() -> F)
    where
        F: Future<Output = Result<Vec<Instrument>>> + Send + 'static,
    {
        self.refresh_locked(&mut lock(&self.state), load);
    }

    fn refresh_locked<F>(&self, state: &mut State, load: impl FnOnce() -> F)
    where
        F: Future<Output = Result<Vec<Instrument>>> + Send + 'static,
    {
        let now = Instant::now();
        let fresh = matches!(&state.copy, Some((at, _)) if now - *at < self.ttl);
        let waiting = matches!(&state.failure, Some(f) if now < f.retry_at);
        if fresh || waiting || state.loading.is_some() {
            return;
        }
        let (tx, rx) = watch::channel(());
        state.loading = Some(rx);
        let running = Running {
            state: self.state.clone(),
            result: Err(stopped()),
            _done: tx,
        };
        let load = load();
        tokio::spawn(async move { running.finish(load.await) });
    }
}

fn stopped() -> Error {
    Error::Transport("loading the symbol list stopped".into())
}

/// A load on its way. Stores its result when it ends, however it ends.
struct Running {
    state: Arc<Mutex<State>>,
    result: Result<Vec<Instrument>>,
    /// Closed after `drop` has stored the result.
    _done: watch::Sender<()>,
}

impl Running {
    fn finish(mut self, result: Result<Vec<Instrument>>) {
        self.result = result;
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let result = std::mem::replace(&mut self.result, Ok(Vec::new()));
        let mut state = lock(&self.state);
        state.loading = None;
        let now = Instant::now();
        match result {
            Ok(list) => {
                state.copy = Some((now, Arc::new(list)));
                state.failure = None;
            }
            Err(error) => {
                tracing::warn!(%error, "loading a symbol list failed");
                let pause = state
                    .failure
                    .as_ref()
                    .map_or(FIRST_RETRY, |f| (f.pause * 2).min(MAX_RETRY));
                state.failure = Some(Failure {
                    error,
                    pause,
                    retry_at: now + pause,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    const TTL: Duration = Duration::from_secs(3600);

    /// A source of lists that takes `delay` and counts how often it is asked.
    /// Each list has as many entries as there were calls so far.
    struct Source {
        calls: Arc<AtomicU32>,
        delay: Duration,
    }

    impl Source {
        fn new(secs: u64) -> Self {
            Self {
                calls: Arc::default(),
                delay: Duration::from_secs(secs),
            }
        }

        fn calls(&self) -> u32 {
            self.calls.load(Ordering::SeqCst)
        }

        fn load(
            &self,
            ok: bool,
        ) -> impl FnOnce() -> futures_util::future::BoxFuture<'static, Result<Vec<Instrument>>>
        {
            let (calls, delay) = (self.calls.clone(), self.delay);
            move || {
                Box::pin(async move {
                    let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
                    tokio::time::sleep(delay).await;
                    if !ok {
                        return Err(Error::Transport(format!("failure {n}")));
                    }
                    Ok((0..n).map(|i| instrument(&format!("T{i}"))).collect())
                })
            }
        }
    }

    fn instrument(ticker: &str) -> Instrument {
        crate::databento::Ticker::parse("ES.c.0")
            .map(|t| Instrument {
                name: ticker.into(),
                ..t.instrument()
            })
            .unwrap()
    }

    async fn sleep(secs: u64) {
        tokio::time::sleep(Duration::from_secs(secs)).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_caller_that_gives_up_does_not_cancel_the_load() {
        let (catalogue, source) = (Catalogue::new(TTL), Source::new(5));
        let gave_up =
            tokio::time::timeout(Duration::from_secs(1), catalogue.get(source.load(true)));
        assert!(gave_up.await.is_err());
        sleep(5).await;
        let start = Instant::now();
        assert_eq!(catalogue.get(source.load(true)).await.unwrap().len(), 1);
        assert_eq!(start.elapsed(), Duration::ZERO);
        assert_eq!(source.calls(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn callers_share_one_load() {
        let (catalogue, source) = (Catalogue::new(TTL), Source::new(5));
        let start = Instant::now();
        let all =
            futures_util::future::join_all((0..10).map(|_| catalogue.get(source.load(true)))).await;
        assert!(all.iter().all(|r| r.as_ref().unwrap().len() == 1));
        assert_eq!(start.elapsed().as_secs(), 5);
        assert_eq!(source.calls(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn nobody_waits_longer_than_the_limit() {
        let (catalogue, source) = (Catalogue::new(TTL), Source::new(30));
        let start = Instant::now();
        let err = catalogue.get(source.load(true)).await.unwrap_err();
        assert!(err.to_string().contains("still loading"), "{err}");
        assert_eq!(start.elapsed(), WAIT);
        sleep(21).await;
        assert!(catalogue.get(source.load(true)).await.is_ok());
        assert_eq!(source.calls(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn an_old_copy_is_served_while_the_next_one_loads() {
        let (catalogue, source) = (Catalogue::new(TTL), Source::new(5));
        catalogue.get(source.load(true)).await.unwrap();
        tokio::time::sleep(TTL).await;
        let start = Instant::now();
        for _ in 0..3 {
            assert_eq!(catalogue.get(source.load(true)).await.unwrap().len(), 1);
        }
        assert_eq!(start.elapsed(), Duration::ZERO);
        sleep(6).await;
        assert_eq!(catalogue.get(source.load(true)).await.unwrap().len(), 2);
        assert_eq!(source.calls(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_refresh_keeps_the_copy_and_waits() {
        let (catalogue, source) = (Catalogue::new(TTL), Source::new(0));
        catalogue.get(source.load(true)).await.unwrap();
        tokio::time::sleep(TTL).await;
        for _ in 0..4 {
            assert_eq!(catalogue.get(source.load(false)).await.unwrap().len(), 1);
            sleep(1).await;
        }
        assert_eq!(source.calls(), 2, "one load, then a pause");
        sleep(2).await;
        catalogue.get(source.load(true)).await.unwrap();
        sleep(1).await;
        assert_eq!(catalogue.get(source.load(true)).await.unwrap().len(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn without_a_copy_the_failure_is_repeated_at_once() {
        let (catalogue, source) = (Catalogue::new(TTL), Source::new(2));
        let first = catalogue.get(source.load(false)).await.unwrap_err();
        let start = Instant::now();
        let second = catalogue.get(source.load(false)).await.unwrap_err();
        assert_eq!(first.to_string(), second.to_string());
        assert_eq!(start.elapsed(), Duration::ZERO);
        assert_eq!(source.calls(), 1);
        // Pauses of 5, 10, 20, 40, 60 and 60 s.
        for (n, pause) in [5, 10, 20, 40, 60, 60].into_iter().enumerate() {
            let calls = u32::try_from(n).unwrap() + 1;
            sleep(pause - 1).await;
            assert!(catalogue.get(source.load(false)).await.is_err());
            assert_eq!(source.calls(), calls, "still waiting before {pause} s");
            sleep(1).await;
            assert!(catalogue.get(source.load(false)).await.is_err());
            assert_eq!(source.calls(), calls + 1);
        }
        sleep(60).await;
        assert!(catalogue.get(source.load(true)).await.is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn a_load_that_panics_is_a_failure() {
        let catalogue = Catalogue::new(TTL);
        let err = catalogue
            .get(|| async { panic!("expected in this test") })
            .await
            .unwrap_err();
        assert!(err.to_string().contains("stopped"), "{err}");
        assert!(lock(&catalogue.state).loading.is_none());
    }
}
