//! Symbol lookups at the providers, behind `GET /symbols`.
//!
//! A search asks every source at once and does not wait for the slowest one
//! ([`gather`]). Each lookup is a task of its own, so an answer that comes too
//! late for one search is there for the next. What is kept is the **complete
//! answer of one source**, never a merged list, so a partial list cannot be
//! mistaken for a whole one. Lookups with a user's own keys are filed under
//! that user, and under the provider instance (one per key) that runs them.

use std::{
    collections::HashMap,
    future::Future,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::Duration,
};

use candela_market::Provider;
use candela_model::Instrument;
use futures_util::{StreamExt, stream::FuturesUnordered};
use tokio::{sync::watch, task::AbortHandle, time::Instant};
use uuid::Uuid;

/// How long the others may still take once somebody has results. Yahoo, the
/// only source that needs a round trip per query, usually takes 0.2 to 0.5 s:
/// twice that still brings its results in, and is as long as somebody who
/// types will wait.
pub const GRACE: Duration = Duration::from_secs(1);
/// How long a search waits while nobody has results.
pub const PATIENCE: Duration = Duration::from_secs(8);
/// How long a lookup may go on in the background, from its start.
const LOOKUP_LIMIT: Duration = Duration::from_secs(15);
/// Lookups nobody waits for any more, per source; beyond it the oldest (while
/// typing: the shortest text) is stopped.
const MAX_UNATTENDED: usize = 4;
/// How long an answer is kept, and how many are.
const KEEP: Duration = Duration::from_secs(5 * 60);
const MAX_KEPT: usize = 500;

/// Everything one source found, or why it failed.
pub type Answer = Result<Arc<Vec<Instrument>>, Arc<str>>;

/// Who is asked, and for whom.
#[derive(Clone)]
pub struct Source {
    /// Provider id.
    pub id: &'static str,
    /// The user whose keys are used; `None` for sources everybody shares.
    pub user: Option<Uuid>,
    /// The provider instance; `None` for a source the server has only one of.
    pub instance: Option<Arc<dyn Provider>>,
    /// Whether to keep the answers: for sources that need a round trip per
    /// query. Those that search a symbol list in memory are as fast without,
    /// and may answer from a part of it while the rest is loading.
    pub keep: bool,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    source: &'static str,
    user: Option<Uuid>,
    /// In lower case: no source tells `aapl` from `AAPL`.
    query: String,
}

/// A provider instance to compare with, without keeping it alive.
#[derive(Clone)]
struct Instance(Option<Weak<dyn Provider>>);

impl Instance {
    fn is(&self, other: Option<&Arc<dyn Provider>>) -> bool {
        match (&self.0, other) {
            // A `Weak` keeps the address taken, so it cannot be reused.
            (Some(a), Some(b)) => std::ptr::addr_eq(a.as_ptr(), Arc::as_ptr(b)),
            (None, None) => true,
            _ => false,
        }
    }
}

struct Kept {
    instance: Instance,
    at: Instant,
    hits: Arc<Vec<Instrument>>,
}

struct Running {
    /// Later lookups have larger ids.
    id: u64,
    instance: Instance,
    /// Searches waiting for the answer.
    waiting: usize,
    answer: watch::Receiver<Option<Answer>>,
    task: AbortHandle,
}

#[derive(Default)]
struct State {
    kept: HashMap<Key, Kept>,
    running: HashMap<Key, Running>,
    last_id: u64,
}

/// Lookups under way and recent answers. Cheap to clone.
#[derive(Clone, Default)]
pub struct Searches(Arc<Mutex<State>>);

/// One source's part of a search.
pub enum Lookup {
    Kept(Arc<Vec<Instrument>>),
    Running(Waiting),
}

/// A search that waits for a lookup. Dropping it (answered without this
/// source, or the client went away) leaves the lookup running unattended.
pub struct Waiting {
    searches: Searches,
    key: Key,
    id: u64,
    answer: watch::Receiver<Option<Answer>>,
}

impl Searches {
    // Never held across an `.await`.
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The kept answer, the lookup already under way, or a new one that runs
    /// `ask`.
    pub fn lookup<F>(&self, source: &Source, query: &str, ask: F) -> Lookup
    where
        F: Future<Output = Result<Vec<Instrument>, String>> + Send + 'static,
    {
        let key = Key {
            source: source.id,
            user: source.user,
            query: query.trim().to_lowercase(),
        };
        let instance = source.instance.as_ref();
        let mut state = self.state();
        if let Some(kept) = state.kept.get(&key)
            && kept.at.elapsed() < KEEP
            && kept.instance.is(instance)
        {
            return Lookup::Kept(kept.hits.clone());
        }
        if let Some(running) = state.running.get_mut(&key)
            && running.instance.is(instance)
        {
            running.waiting += 1;
            return Lookup::Running(Waiting {
                searches: self.clone(),
                id: running.id,
                answer: running.answer.clone(),
                key,
            });
        }
        state.last_id += 1;
        let id = state.last_id;
        let (tx, answer) = watch::channel(None);
        let entry = Entry {
            searches: self.clone(),
            key: key.clone(),
            id,
        };
        let (source, keep) = (key.source, source.keep);
        let task = tokio::spawn(async move {
            let found = match tokio::time::timeout(LOOKUP_LIMIT, ask).await {
                Ok(Ok(hits)) => Ok(Arc::new(hits)),
                Ok(Err(err)) => Err(Arc::from(err)),
                Err(_) => Err(Arc::from("timed out")),
            };
            match &found {
                Ok(hits) if keep => entry.keep(hits),
                Ok(_) => {}
                Err(error) => tracing::warn!(source, %error, "symbol search failed"),
            }
            drop(entry);
            let _ = tx.send(Some(found));
        });
        state.running.insert(
            key.clone(),
            Running {
                id,
                instance: Instance(instance.map(Arc::downgrade)),
                waiting: 1,
                answer: answer.clone(),
                task: task.abort_handle(),
            },
        );
        Lookup::Running(Waiting {
            searches: self.clone(),
            key,
            id,
            answer,
        })
    }
}

/// A lookup's entry in `running`; gone with the task, however that ends.
struct Entry {
    searches: Searches,
    key: Key,
    id: u64,
}

impl Entry {
    /// Keeps the answer, unless the keys changed and another lookup took over.
    fn keep(&self, hits: &Arc<Vec<Instrument>>) {
        let mut state = self.searches.state();
        let Some(running) = state.running.get(&self.key).filter(|r| r.id == self.id) else {
            return;
        };
        let instance = running.instance.clone();
        if state.kept.len() >= MAX_KEPT && !state.kept.contains_key(&self.key) {
            state.kept.retain(|_, k| k.at.elapsed() < KEEP);
        }
        if state.kept.len() >= MAX_KEPT
            && !state.kept.contains_key(&self.key)
            && let Some(oldest) = state
                .kept
                .iter()
                .min_by_key(|(_, k)| k.at)
                .map(|(key, _)| key.clone())
        {
            state.kept.remove(&oldest);
        }
        state.kept.insert(
            self.key.clone(),
            Kept {
                instance,
                at: Instant::now(),
                hits: hits.clone(),
            },
        );
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        let mut state = self.searches.state();
        if state
            .running
            .get(&self.key)
            .is_some_and(|r| r.id == self.id)
        {
            state.running.remove(&self.key);
        }
    }
}

impl Waiting {
    async fn answer(mut self) -> Answer {
        let answer = match self.answer.wait_for(Option::is_some).await {
            Ok(answer) => answer.clone(),
            Err(_) => None,
        };
        answer.unwrap_or_else(|| Err(Arc::from("stopped")))
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let mut state = self.searches.state();
        let Some(running) = state.running.get_mut(&self.key).filter(|r| r.id == self.id) else {
            return;
        };
        running.waiting -= 1;
        if running.waiting > 0 {
            return;
        }
        let mut unattended: Vec<(u64, &Key)> = state
            .running
            .iter()
            .filter(|(k, r)| {
                r.waiting == 0 && k.source == self.key.source && k.user == self.key.user
            })
            .map(|(k, r)| (r.id, k))
            .collect();
        if unattended.len() <= MAX_UNATTENDED {
            return;
        }
        unattended.sort_unstable_by_key(|(id, _)| *id);
        let oldest = unattended[0].1.clone();
        if let Some(stopped) = state.running.remove(&oldest) {
            stopped.task.abort();
        }
    }
}

/// Waits for `lookups` and returns their answers in the same order, `None` for
/// those that were too slow: all of them if they answer in time, otherwise
/// what is there [`GRACE`] after the first results, or after [`PATIENCE`] if
/// there are none. `have_results`: the search found something without them.
pub async fn gather(lookups: Vec<Lookup>, have_results: bool) -> Vec<Option<Answer>> {
    let mut answers = vec![None; lookups.len()];
    let mut waiting = FuturesUnordered::new();
    let mut found = have_results;
    for (i, lookup) in lookups.into_iter().enumerate() {
        match lookup {
            Lookup::Kept(hits) => {
                found |= !hits.is_empty();
                answers[i] = Some(Ok(hits));
            }
            Lookup::Running(w) => waiting.push(async move { (i, w.answer().await) }),
        }
    }
    let start = Instant::now();
    let mut until = start + if found { GRACE } else { PATIENCE };
    while let Ok(Some((i, answer))) = tokio::time::timeout_at(until, waiting.next()).await {
        if answer.as_ref().is_ok_and(|hits| !hits.is_empty()) {
            until = until.min(Instant::now() + GRACE);
        }
        answers[i] = Some(answer);
    }
    answers
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use candela_model::{InstrumentKind, Session, Symbol, Timezone};

    use super::*;

    const SLOW: Source = Source {
        id: "SLOW",
        user: None,
        instance: None,
        keep: true,
    };
    const FAST: Source = Source {
        id: "FAST",
        user: None,
        instance: None,
        keep: true,
    };

    fn hit(ticker: &str) -> Instrument {
        Instrument {
            symbol: Symbol::new("TEST", ticker).unwrap(),
            name: ticker.into(),
            kind: InstrumentKind::Stock,
            exchange: "TEST".into(),
            currency: "USD".into(),
            base_currency: None,
            tick_size: 0.01,
            timezone: Timezone::UTC,
            session: Session::always(),
        }
    }

    /// Answers with `tickers` after `ms`.
    async fn after(ms: u64, tickers: &[&'static str]) -> Result<Vec<Instrument>, String> {
        let hits = tickers.iter().map(|t| hit(t)).collect();
        tokio::time::sleep(Duration::from_millis(ms)).await;
        Ok(hits)
    }

    fn tickers(answer: &Option<Answer>) -> Option<Vec<String>> {
        let hits = answer.as_ref()?.as_ref().ok()?;
        Some(hits.iter().map(|i| i.symbol.ticker().to_owned()).collect())
    }

    async fn search(
        s: &Searches,
        fast: u64,
        fast_hits: &'static [&'static str],
        slow: u64,
        have_results: bool,
    ) -> (Vec<Option<Vec<String>>>, u128) {
        let start = Instant::now();
        let answers = gather(
            vec![
                s.lookup(&SLOW, "q", after(slow, &["SLOW"])),
                s.lookup(&FAST, "q", after(fast, fast_hits)),
            ],
            have_results,
        )
        .await;
        (
            answers.iter().map(tickers).collect(),
            start.elapsed().as_millis(),
        )
    }

    fn some(t: &str) -> Option<Vec<String>> {
        Some(vec![t.to_owned()])
    }

    #[tokio::test(start_paused = true)]
    async fn results_wait_only_a_short_time_for_a_slow_source() {
        let s = Searches::default();
        let (answers, ms) = search(&s, 200, &["FAST"], 5_000, false).await;
        assert_eq!(answers, [None, some("FAST")]);
        assert!((1_200..1_210).contains(&ms), "{ms}");

        // The late answer is there for the next search, and complete now.
        tokio::time::sleep(Duration::from_secs(5)).await;
        let (answers, ms) = search(&s, 200, &["FAST"], 5_000, false).await;
        assert_eq!(answers, [some("SLOW"), some("FAST")]);
        assert_eq!(ms, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn an_answer_within_the_grace_time_comes_in_and_ends_the_wait() {
        let s = Searches::default();
        let (answers, ms) = search(&s, 0, &["FAST"], 700, false).await;
        assert_eq!(answers, [some("SLOW"), some("FAST")]);
        assert!((700..710).contains(&ms), "{ms}");
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_found_waits_for_the_slow_source_up_to_a_limit() {
        let s = Searches::default();
        let (answers, ms) = search(&s, 0, &[], 6_000, false).await;
        assert_eq!(answers, [some("SLOW"), Some(vec![])]);
        assert!((6_000..6_010).contains(&ms), "{ms}");

        let s = Searches::default();
        let (answers, ms) = search(&s, 0, &[], 60_000, false).await;
        assert_eq!(answers, [None, Some(vec![])]);
        assert!((8_000..8_010).contains(&ms), "{ms}");
    }

    #[tokio::test(start_paused = true)]
    async fn results_of_our_own_count_as_results() {
        let s = Searches::default();
        let (answers, ms) = search(&s, 0, &[], 6_000, true).await;
        assert_eq!(answers, [None, Some(vec![])]);
        assert!((1_000..1_010).contains(&ms), "{ms}");
    }

    #[tokio::test(start_paused = true)]
    async fn answers_are_kept_for_a_while_failures_are_not() {
        let s = Searches::default();
        let asked = Arc::new(AtomicUsize::new(0));
        let ask = |ok: bool| {
            let asked = asked.clone();
            async move {
                asked.fetch_add(1, Ordering::SeqCst);
                if ok {
                    Ok(vec![hit("A")])
                } else {
                    Err("down".to_owned())
                }
            }
        };
        let failed = gather(vec![s.lookup(&FAST, "aapl", ask(false))], false).await;
        assert_eq!(
            failed[0].as_ref().unwrap().as_ref().unwrap_err().as_ref(),
            "down"
        );
        gather(vec![s.lookup(&FAST, "aapl", ask(true))], false).await;
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        // Kept, whatever the case and the spaces around.
        let again = gather(vec![s.lookup(&FAST, " AAPL ", ask(true))], false).await;
        assert_eq!(tickers(&again[0]), some("A"));
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        tokio::time::sleep(KEEP).await;
        gather(vec![s.lookup(&FAST, "aapl", ask(true))], false).await;
        assert_eq!(asked.load(Ordering::SeqCst), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn sources_that_search_in_memory_are_asked_every_time() {
        let s = Searches::default();
        let list = Source {
            keep: false,
            ..FAST
        };
        let part = gather(vec![s.lookup(&list, "a", after(0, &["A"]))], false).await;
        assert_eq!(tickers(&part[0]), some("A"));
        let whole = gather(vec![s.lookup(&list, "a", after(0, &["A", "AB"]))], false).await;
        assert_eq!(tickers(&whole[0]).unwrap(), ["A", "AB"]);
    }

    #[tokio::test(start_paused = true)]
    async fn the_same_question_is_asked_once() {
        let s = Searches::default();
        let asked = Arc::new(AtomicUsize::new(0));
        let ask = || {
            let asked = asked.clone();
            async move {
                asked.fetch_add(1, Ordering::SeqCst);
                after(500, &["A"]).await
            }
        };
        let (a, b) = tokio::join!(
            gather(vec![s.lookup(&FAST, "a", ask())], false),
            gather(vec![s.lookup(&FAST, "a", ask())], false),
        );
        assert_eq!((tickers(&a[0]), tickers(&b[0])), (some("A"), some("A")));
        assert_eq!(asked.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn fast_typing_leaves_few_lookups_behind() {
        let s = Searches::default();
        for q in [
            "a", "ap", "app", "appl", "apple", "apple ", "apple i", "apple in",
        ] {
            // The client gave up on this text before an answer came.
            drop(s.lookup(&SLOW, q, after(2_000, &["A"])));
        }
        // Other sources and users have their own allowance.
        drop(s.lookup(&FAST, "a", after(2_000, &["A"])));
        let running = |s: &Searches| {
            let mut left: Vec<String> = (s.state().running.keys())
                .filter(|k| k.source == "SLOW")
                .map(|k| k.query.clone())
                .collect();
            left.sort();
            left
        };
        assert_eq!(running(&s), ["appl", "apple", "apple i", "apple in"]);
        assert_eq!(s.state().running.len(), 5);
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert!(running(&s).is_empty());
        assert!(matches!(
            s.lookup(&SLOW, "apple", after(0, &[])),
            Lookup::Kept(_)
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn a_lookup_somebody_waits_for_is_not_stopped() {
        let s = Searches::default();
        let first = s.lookup(&SLOW, "first", after(2_000, &["FIRST"]));
        for q in ["a", "b", "c", "d", "e", "f"] {
            drop(s.lookup(&SLOW, q, after(2_000, &["A"])));
        }
        let answers = gather(vec![first], false).await;
        assert_eq!(tickers(&answers[0]), some("FIRST"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_hanging_lookup_ends_and_the_next_search_asks_again() {
        let s = Searches::default();
        let hang = || std::future::pending::<Result<Vec<Instrument>, String>>();
        let answers = gather(vec![s.lookup(&SLOW, "q", hang())], false).await;
        assert!(answers[0].is_none());
        assert_eq!(s.state().running.len(), 1);
        tokio::time::sleep(LOOKUP_LIMIT).await;
        assert!(s.state().running.is_empty());
        assert!(s.state().kept.is_empty());

        // A lookup that panics does not block its text either.
        let broken = s.lookup(&SLOW, "q", async { panic!("broken provider") });
        assert!(
            gather(vec![broken], false).await[0]
                .as_ref()
                .unwrap()
                .is_err()
        );
        let answers = gather(vec![s.lookup(&SLOW, "q", after(0, &["A"]))], false).await;
        assert_eq!(tickers(&answers[0]), some("A"));
    }

    #[tokio::test(start_paused = true)]
    async fn kept_answers_are_bounded() {
        let s = Searches::default();
        for i in 0..MAX_KEPT + 10 {
            let q = format!("q{i}");
            gather(vec![s.lookup(&FAST, &q, after(1, &["A"]))], false).await;
        }
        assert_eq!(s.state().kept.len(), MAX_KEPT);
        let kept = |q: &str| matches!(s.lookup(&FAST, q, after(1, &[])), Lookup::Kept(_));
        assert!(!kept("q0"));
        assert!(kept(&format!("q{}", MAX_KEPT + 9)));
    }
}
