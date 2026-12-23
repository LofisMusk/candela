//! The public calendars: fetched about once a day, shared by all users.
//!
//! A source is fetched when somebody opens the calendar and the stored copy is
//! older than [`TTL_MS`]; nothing runs in the background. The last good answer
//! is kept as it came in `$CANDELA_DATA_DIR/calendar/<source>` (one JSON line,
//! then the body), so a restart fetches nothing and a new version of the parser
//! reads the same bytes. It can all be fetched again: no backup needed.

use std::{
    fs, io,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use tokio::time::Instant;
use url::Url;

use super::{
    CalendarEvent, SourceId, SourceState, clock,
    http::{self, FetchError},
    parse::ParseError,
};

/// A stored answer is used this long before it is fetched again.
const TTL_MS: i64 = 24 * 3_600_000;
/// Pause after a failure.
const RETRY: Duration = Duration::from_secs(30 * 60);
/// How long a request waits for a source it has nothing from. The fetch goes
/// on without it.
const WAIT: Duration = Duration::from_secs(10);

pub type Parser = fn(&[u8]) -> Result<Vec<CalendarEvent>, ParseError>;

#[derive(Debug, thiserror::Error)]
enum FeedError {
    #[error(transparent)]
    Fetch(#[from] FetchError),
    #[error("it answered {0}")]
    Status(StatusCode),
    #[error(transparent)]
    Parse(#[from] ParseError),
}

/// First line of a stored file.
#[derive(Serialize, Deserialize)]
struct Header {
    fetched_at: i64,
}

#[derive(Debug, Clone)]
struct Copy {
    fetched_at: i64,
    events: Arc<Vec<CalendarEvent>>,
}

#[derive(Debug, Default)]
struct State {
    copy: Option<Copy>,
    /// First failure since the last success, UTC ms.
    failing_since: Option<i64>,
    retry_at: Option<Instant>,
}

struct Inner {
    source: SourceId,
    url: Url,
    parse: Parser,
    http: reqwest::Client,
    file: PathBuf,
    state: Mutex<State>,
    /// One fetch at a time.
    flight: tokio::sync::Mutex<()>,
}

/// One public calendar; cheap to clone.
#[derive(Clone)]
pub struct Feed(Arc<Inner>);

/// What a feed has right now.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub events: Arc<Vec<CalendarEvent>>,
    pub state: SourceState,
    pub updated_at: Option<i64>,
    pub failing_since: Option<i64>,
}

impl Snapshot {
    /// A source the operator switched off.
    pub fn off() -> Self {
        Self {
            events: Arc::default(),
            state: SourceState::Off,
            updated_at: None,
            failing_since: None,
        }
    }
}

impl Feed {
    /// Reads back what an earlier run stored in `dir`.
    pub fn open(
        source: SourceId,
        url: Url,
        parse: Parser,
        http: reqwest::Client,
        dir: &Path,
    ) -> Self {
        let file = dir.join(source.as_str());
        let copy = read(&file, parse).unwrap_or_else(|err| {
            if err.kind() != io::ErrorKind::NotFound {
                tracing::warn!(source = source.as_str(), %err, "ignoring a stored calendar");
            }
            None
        });
        Self(Arc::new(Inner {
            source,
            url,
            parse,
            http,
            file,
            state: Mutex::new(State {
                copy,
                ..State::default()
            }),
            flight: tokio::sync::Mutex::default(),
        }))
    }

    /// The events, fetching them when due. An old copy is served at once and
    /// refreshed behind the answer.
    pub async fn get(&self) -> Snapshot {
        if self.0.due() {
            // Its own task: a client that goes away does not waste the answer.
            let inner = self.0.clone();
            let task = tokio::spawn(async move { inner.refresh().await });
            if self.0.lock().copy.is_none() {
                let _ = tokio::time::timeout(WAIT, task).await;
            }
        }
        self.0.snapshot()
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn due(&self) -> bool {
        let state = self.lock();
        if state.retry_at.is_some_and(|at| Instant::now() < at) {
            return false;
        }
        // A clock set back must not keep a copy for ever.
        state
            .copy
            .as_ref()
            .is_none_or(|c| !(0..TTL_MS).contains(&(clock::now_ms() - c.fetched_at)))
    }

    fn snapshot(&self) -> Snapshot {
        let state = self.lock();
        let (events, updated_at) = match &state.copy {
            Some(copy) => (copy.events.clone(), Some(copy.fetched_at)),
            None => (Arc::default(), None),
        };
        Snapshot {
            events,
            state: match (&state.copy, state.failing_since) {
                (Some(_), None) => SourceState::Ok,
                (Some(_), Some(_)) => SourceState::Stale,
                (None, Some(_)) => SourceState::Unavailable,
                (None, None) => SourceState::Loading,
            },
            updated_at,
            failing_since: state.failing_since,
        }
    }

    async fn refresh(&self) {
        let _guard = self.flight.lock().await;
        // Whoever held the lock may have fetched it.
        if !self.due() {
            return;
        }
        let fetched_at = clock::now_ms();
        match self.fetch(fetched_at).await {
            Ok(events) => {
                let mut state = self.lock();
                *state = State {
                    copy: Some(Copy {
                        fetched_at,
                        events: Arc::new(events),
                    }),
                    ..State::default()
                };
            }
            Err(err) => {
                tracing::warn!(source = self.source.as_str(), %err, "cannot refresh a calendar source");
                let mut state = self.lock();
                state.failing_since.get_or_insert(fetched_at);
                state.retry_at = Some(Instant::now() + RETRY);
            }
        }
    }

    async fn fetch(&self, fetched_at: i64) -> Result<Vec<CalendarEvent>, FeedError> {
        let reply = http::get(&self.http, self.url.clone(), None).await?;
        // Redirects are not followed, so they end up here too.
        if reply.status != StatusCode::OK {
            return Err(FeedError::Status(reply.status));
        }
        let events = (self.parse)(&reply.body)?;
        if let Err(err) = write(&self.file, fetched_at, &reply.body) {
            tracing::warn!(source = self.source.as_str(), %err, "cannot store a calendar");
        }
        Ok(events)
    }
}

fn read(file: &Path, parse: Parser) -> io::Result<Option<Copy>> {
    let stored = fs::read(file)?;
    let Some(end) = stored.iter().position(|b| *b == b'\n') else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    let header: Header = serde_json::from_slice(&stored[..end])?;
    let events = parse(&stored[end + 1..]).map_err(io::Error::other)?;
    Ok(Some(Copy {
        fetched_at: header.fetched_at,
        events: Arc::new(events),
    }))
}

/// Writes to a temporary name and renames, so a crash leaves no half file.
fn write(file: &Path, fetched_at: i64, body: &[u8]) -> io::Result<()> {
    let tmp = file.with_extension("tmp");
    let mut out = fs::File::create(&tmp)?;
    serde_json::to_writer(&mut out, &Header { fetched_at })?;
    out.write_all(b"\n")?;
    out.write_all(body)?;
    fs::rename(&tmp, file)
}
