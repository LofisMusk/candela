//! Company earnings from Finnhub, with each user's own key.
//!
//! Finnhub's terms allow personal use only, so nothing here is shared: every
//! user has their own cache, in memory only, and it goes away with their key
//! ([`Finnhub::forget`]). Only the free earnings calendar is used. The free plan
//! allows 60 requests a minute; a user's cache stays below that by itself.

use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use chrono::{Datelike, Days, NaiveDate};
use reqwest::{
    StatusCode,
    header::{HeaderName, HeaderValue},
};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use tokio::time::Instant;
use url::Url;
use uuid::Uuid;

use super::{Earning, EarningsState, Session, clock, http};

const TOKEN: HeaderName = HeaderName::from_static("x-finnhub-token");
/// A week of earnings is used this long before it is fetched again.
const TTL: Duration = Duration::from_secs(3600);
/// Weeks kept per user, more than the longest range of one request.
const MAX_WEEKS: usize = 16;
/// Users idle this long lose their cache.
const IDLE: Duration = Duration::from_secs(12 * 3600);
/// Requests per user and [`WINDOW`]; the rest of Finnhub's 60 is left to key
/// checks and to whatever else the user runs with the same key.
const MAX_REQUESTS: usize = 45;
const WINDOW: Duration = Duration::from_secs(60);
/// Answers this long are never trusted to be whole, see [`may_be_cut`].
const LONG_ANSWER: usize = 500;

/// Whether an answer with this many rows may have been cut. Finnhub documents
/// no limit on rows and does not say when it applies one, so this is a guess on
/// the safe side: a long answer, or a round number of rows, as a limit would
/// leave. A wrong guess costs a few requests.
pub(super) fn may_be_cut(rows: usize) -> bool {
    rows >= LONG_ANSWER || (rows > 0 && rows.is_multiple_of(50))
}

/// Why there is no (fresh) answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// Finnhub refuses the key, or the key may not ask for this.
    Rejected,
    /// Finnhub's limit, or ours below it.
    RateLimited(Duration),
    Unavailable,
}

impl Failure {
    pub fn state(self) -> EarningsState {
        match self {
            Self::Rejected => EarningsState::KeyRejected,
            Self::RateLimited(_) => EarningsState::RateLimited,
            Self::Unavailable => EarningsState::Unavailable,
        }
    }

    /// How long not to ask again.
    fn pause(self) -> Duration {
        match self {
            Self::RateLimited(time) => time,
            Self::Rejected | Self::Unavailable => WINDOW,
        }
    }
}

/// What the cache has for a range.
#[derive(Debug)]
pub struct Earnings {
    pub items: Vec<Earning>,
    /// When the oldest part was fetched, UTC ms.
    pub updated_at: Option<i64>,
    pub failure: Option<Failure>,
}

struct Week {
    at: Instant,
    fetched_at: i64,
    items: Vec<Earning>,
}

#[derive(Default)]
struct Data {
    /// By Monday.
    weeks: BTreeMap<NaiveDate, Week>,
    requests: VecDeque<Instant>,
    paused: Option<(Instant, Failure)>,
}

/// One user's cache.
pub struct Slot {
    flight: tokio::sync::Mutex<()>,
    data: Mutex<Data>,
    used: Mutex<Instant>,
}

pub struct Finnhub {
    http: reqwest::Client,
    url: Url,
    users: Mutex<HashMap<Uuid, Arc<Slot>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Finnhub {
    pub fn new(http: reqwest::Client, url: Url) -> Self {
        Self {
            http,
            url,
            users: Mutex::default(),
        }
    }

    /// The user's cache. Take it **before** reading the key: if the key is
    /// replaced or removed meanwhile, [`Self::forget`] has already dropped this
    /// cache, and what is fetched with the old key ends with this request.
    pub fn slot(&self, user: Uuid) -> Arc<Slot> {
        let now = Instant::now();
        let mut users = lock(&self.users);
        users.retain(|_, s| now.duration_since(*lock(&s.used)) < IDLE);
        let slot = users.entry(user).or_insert_with(|| {
            Arc::new(Slot {
                flight: tokio::sync::Mutex::default(),
                data: Mutex::default(),
                used: Mutex::new(now),
            })
        });
        *lock(&slot.used) = now;
        slot.clone()
    }

    /// Drops everything fetched with the user's key.
    pub fn forget(&self, user: Uuid) {
        lock(&self.users).remove(&user);
    }

    /// Asks for one day to see whether Finnhub accepts the key.
    pub async fn check(&self, key: &str) -> Result<(), Failure> {
        let today = chrono::Utc::now().date_naive();
        self.fetch(key, today, today).await.map(|_| ())
    }

    /// Earnings from `from` to `to`, both included, fetching missing weeks.
    /// Weeks that cannot be refreshed are served as they are.
    pub async fn earnings(
        &self,
        slot: &Slot,
        key: &str,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Earnings {
        let weeks: Vec<NaiveDate> =
            std::iter::successors(Some(monday(from)), |d| d.checked_add_days(Days::new(7)))
                .take_while(|d| *d <= to)
                .collect();
        let _guard = slot.flight.lock().await;
        let mut failure = None;
        for week in &weeks {
            let fresh = lock(&slot.data)
                .weeks
                .get(week)
                .is_some_and(|w| w.at.elapsed() < TTL);
            if fresh {
                continue;
            }
            if let Err(err) = self.refresh(slot, key, *week).await {
                failure = Some(err);
                break;
            }
        }
        let data = lock(&slot.data);
        let known = || weeks.iter().filter_map(|w| data.weeks.get(w));
        let range = from.to_string()..=to.to_string();
        Earnings {
            items: known()
                .flat_map(|w| &w.items)
                .filter(|e| range.contains(&e.date))
                .cloned()
                .collect(),
            updated_at: known().map(|w| w.fetched_at).min(),
            failure,
        }
    }

    async fn refresh(&self, slot: &Slot, key: &str, week: NaiveDate) -> Result<(), Failure> {
        let result = self.week(slot, key, week).await;
        let mut data = lock(&slot.data);
        match result {
            Ok(mut items) => {
                let mut seen = HashSet::new();
                items.retain(|e| seen.insert((e.symbol.clone(), e.date.clone())));
                let entry = Week {
                    at: Instant::now(),
                    fetched_at: clock::now_ms(),
                    items,
                };
                data.weeks.insert(week, entry);
                while data.weeks.len() > MAX_WEEKS {
                    let oldest = data.weeks.iter().min_by_key(|(_, w)| w.at).map(|(k, _)| *k);
                    let Some(oldest) = oldest else { break };
                    data.weeks.remove(&oldest);
                }
                Ok(())
            }
            Err(failure) => {
                if data.paused.is_none_or(|(until, _)| until <= Instant::now()) {
                    data.paused = Some((Instant::now() + failure.pause(), failure));
                }
                Err(failure)
            }
        }
    }

    async fn week(
        &self,
        slot: &Slot,
        key: &str,
        monday: NaiveDate,
    ) -> Result<Vec<Earning>, Failure> {
        let day = |n| monday.checked_add_days(Days::new(n)).unwrap_or(monday);
        slot.admit()?;
        let whole = self.fetch(key, monday, day(6)).await?;
        let mut items = whole.items;
        if !may_be_cut(whole.rows) {
            return Ok(items);
        }
        // Day by day; repeated rows are dropped by the caller.
        for n in 0..7 {
            slot.admit()?;
            let one = self.fetch(key, day(n), day(n)).await?;
            if one.rows >= LONG_ANSWER {
                tracing::info!(day = %day(n), rows = one.rows, "earnings of a day may be cut");
            }
            items.extend(one.items);
        }
        Ok(items)
    }

    async fn fetch(&self, key: &str, from: NaiveDate, to: NaiveDate) -> Result<Answer, Failure> {
        let mut url = self
            .url
            .join("calendar/earnings")
            .map_err(|_| Failure::Unavailable)?;
        url.query_pairs_mut()
            .append_pair("from", &from.to_string())
            .append_pair("to", &to.to_string());
        // In a header, so the key is in no URL and no log.
        let mut token = HeaderValue::from_str(key).map_err(|_| Failure::Rejected)?;
        token.set_sensitive(true);
        let reply = http::get(&self.http, url, Some((TOKEN, token)))
            .await
            .map_err(|err| {
                tracing::warn!(%err, "Finnhub does not answer");
                Failure::Unavailable
            })?;
        match reply.status {
            StatusCode::OK => parse(&reply.body).ok_or_else(|| {
                tracing::warn!("Finnhub's earnings calendar has an unknown format");
                Failure::Unavailable
            }),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(Failure::Rejected),
            StatusCode::TOO_MANY_REQUESTS => {
                let wait = reply.retry_after.unwrap_or(WINDOW);
                Err(Failure::RateLimited(
                    wait.clamp(Duration::from_secs(1), Duration::from_secs(3600)),
                ))
            }
            status => {
                tracing::warn!(%status, "Finnhub refused a request");
                Err(Failure::Unavailable)
            }
        }
    }
}

impl Slot {
    /// Counts a request, or says why it must not be sent now.
    fn admit(&self) -> Result<(), Failure> {
        let now = Instant::now();
        let mut data = lock(&self.data);
        if let Some((until, failure)) = data.paused {
            if now < until {
                return Err(match failure {
                    Failure::RateLimited(_) => Failure::RateLimited(until - now),
                    other => other,
                });
            }
            data.paused = None;
        }
        while data
            .requests
            .front()
            .is_some_and(|t| now.duration_since(*t) >= WINDOW)
        {
            data.requests.pop_front();
        }
        if data.requests.len() >= MAX_REQUESTS {
            let oldest = data.requests.front().map_or(now, |t| *t);
            return Err(Failure::RateLimited(
                (oldest + WINDOW).saturating_duration_since(now),
            ));
        }
        data.requests.push_back(now);
        Ok(())
    }
}

fn monday(date: NaiveDate) -> NaiveDate {
    let back = u64::from(date.weekday().num_days_from_monday());
    date.checked_sub_days(Days::new(back)).unwrap_or(date)
}

/// One row, with the documented fields. Any number can be `null`.
#[derive(Deserialize)]
struct Row {
    symbol: String,
    date: String,
    #[serde(default, deserialize_with = "or_none")]
    hour: Option<String>,
    #[serde(default, deserialize_with = "or_none")]
    year: Option<i32>,
    #[serde(default, deserialize_with = "or_none")]
    quarter: Option<i32>,
    #[serde(default, rename = "epsEstimate", deserialize_with = "or_none")]
    eps_estimate: Option<f64>,
    #[serde(default, rename = "epsActual", deserialize_with = "or_none")]
    eps_actual: Option<f64>,
    #[serde(default, rename = "revenueEstimate", deserialize_with = "or_none")]
    revenue_estimate: Option<f64>,
    #[serde(default, rename = "revenueActual", deserialize_with = "or_none")]
    revenue_actual: Option<f64>,
}

/// A field of another type than documented is no reason to lose the row.
fn or_none<'de, D: Deserializer<'de>, T: serde::de::DeserializeOwned>(
    de: D,
) -> Result<Option<T>, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(de)?).ok())
}

struct Answer {
    items: Vec<Earning>,
    /// Rows sent, unusable ones too: what a limit would count.
    rows: usize,
}

/// `None` when this is not an earnings calendar. `null` is an empty one.
fn parse(body: &[u8]) -> Option<Answer> {
    let body: Value = serde_json::from_slice(body).ok()?;
    let rows = match body.get("earningsCalendar")? {
        Value::Null => &Vec::new(),
        Value::Array(rows) => rows,
        _ => return None,
    };
    let items: Vec<Earning> = rows.iter().filter_map(earning).collect();
    (rows.is_empty() || !items.is_empty()).then_some(Answer {
        items,
        rows: rows.len(),
    })
}

fn earning(row: &Value) -> Option<Earning> {
    let row = Row::deserialize(row).ok()?;
    let symbol = row.symbol.trim();
    if symbol.is_empty() || symbol.len() > 24 || !symbol.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    Some(Earning {
        symbol: symbol.to_owned(),
        date: clock::parse_date(&row.date)?.to_string(),
        session: match row.hour.as_deref() {
            Some("bmo") => Some(Session::BeforeOpen),
            Some("amc") => Some(Session::AfterClose),
            Some("dmh") => Some(Session::DuringMarket),
            _ => None,
        },
        year: row.year,
        quarter: row.quarter.filter(|q| (1..=4).contains(q)),
        eps_estimate: row.eps_estimate,
        eps_actual: row.eps_actual,
        revenue_estimate: row.revenue_estimate,
        revenue_actual: row.revenue_actual,
    })
}
