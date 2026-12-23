//! The event calendar: `GET /api/v1/calendar` (docs/api-calendar.md).
//!
//! * [`public`]: the Fed's, BEA's and Eurostat's calendars, fetched once a day
//!   and shared by all users; [`parse`] reads their formats, [`releases`] says
//!   which entries are shown and how much they matter.
//! * Lists in `data/`: BLS, whose site refuses scripts, and meeting dates of the
//!   Fed and the ECB. Somebody has to renew them once a year
//!   (docs/data-providers.md); the server warns before they end.
//! * [`finnhub`]: company earnings with the user's own key, never shared.
//!
//! One broken source never empties the others: the answer says what is missing.
//! None of these sources has forecasts or results of economic releases, so
//! there are no fields for them.

mod clock;
mod finnhub;
mod http;
mod parse;
mod public;
mod releases;

use std::{
    collections::HashSet,
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderName, header},
    routing::get,
};
use chrono::{Datelike, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use self::{
    finnhub::Finnhub,
    parse::List,
    public::{Feed, Snapshot},
};
use crate::{
    AppState,
    auth::AuthUser,
    config::CalendarSettings,
    error::{ApiError, ApiResult, FieldError, Problem},
    extract::ApiQuery,
    market::{credentials, providers::FINNHUB},
};

pub use self::finnhub::Failure;

/// Longest range of one request.
const MAX_DAYS: i64 = 62;
/// A built-in list that ends within this many days is reported. More than the
/// longest gap between two meetings or monthly releases.
const ENDS_SOON_DAYS: i64 = 60;

/// Whose calendar an event comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceId {
    Bls,
    Bea,
    Fed,
    Eurostat,
    Ecb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// Statistics.
    Release,
    /// Central bank decisions, press conferences, minutes and reports.
    Policy,
    /// Speeches and testimony; only when asked for.
    Speech,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Region {
    Us,
    /// European Union and euro area.
    Eu,
}

/// How much the release usually moves markets: a fixed list, see
/// docs/api-calendar.md.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Importance {
    Low,
    Medium,
    High,
}

/// A scheduled economic event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CalendarEvent {
    /// Stable for the same release on the same day.
    #[schema(example = "bea:gdp:2027-01-28")]
    pub id: String,
    pub kind: EventKind,
    #[schema(example = "GDP")]
    pub title: String,
    /// Period or meeting it is about, or a speech's subject.
    #[schema(example = "December 2026")]
    pub detail: Option<String>,
    pub region: Region,
    pub importance: Importance,
    /// UTC milliseconds; `null` when the source gives only a date.
    pub time: Option<i64>,
    /// `YYYY-MM-DD` at the source (New York for US sources). For events with a
    /// `time`, group by that in the user's timezone instead.
    #[schema(example = "2027-01-28")]
    pub date: String,
    pub source: SourceId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceState {
    Ok,
    /// The last refresh failed: events are from `updated_at`.
    Stale,
    /// Never loaded: its events are missing.
    Unavailable,
    /// Being fetched for the first time; ask again in a few seconds.
    Loading,
    /// Switched off on this server.
    Off,
}

/// A source of economic events. Show `name` with its events.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SourceStatus {
    pub id: SourceId,
    pub name: String,
    /// The source's own calendar, for people.
    pub url: String,
    pub state: SourceState,
    /// When its dates were read, UTC milliseconds.
    pub updated_at: Option<i64>,
    /// Since when refreshing it fails, UTC milliseconds.
    pub failing_since: Option<i64>,
    /// Last date of a list that is part of the server and renewed with updates;
    /// later dates are missing. `null` for sources the server fetches.
    pub covers_until: Option<String>,
    /// `covers_until` is near: the server needs an update.
    pub ends_soon: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum EarningsState {
    Ok,
    /// No Finnhub key: `PUT /api/v1/providers/FINNHUB/credentials`.
    NoKey,
    /// Finnhub refuses the stored key.
    KeyRejected,
    /// Too many requests; `items` may be incomplete.
    RateLimited,
    /// Finnhub does not answer; `items` may be old or incomplete.
    Unavailable,
}

/// When in the trading day a company reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Session {
    BeforeOpen,
    DuringMarket,
    AfterClose,
}

/// A company's earnings report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Earning {
    /// US ticker without an exchange.
    #[schema(example = "AAPL")]
    pub symbol: String,
    /// `YYYY-MM-DD` in New York.
    #[schema(example = "2027-01-28")]
    pub date: String,
    /// `null` when not announced.
    pub session: Option<Session>,
    /// Fiscal year and quarter reported.
    pub year: Option<i32>,
    pub quarter: Option<i32>,
    /// US dollars per share.
    pub eps_estimate: Option<f64>,
    pub eps_actual: Option<f64>,
    /// US dollars.
    pub revenue_estimate: Option<f64>,
    pub revenue_actual: Option<f64>,
}

/// Company earnings, fetched with the caller's own Finnhub key.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct EarningsCalendar {
    pub state: EarningsState,
    /// The source to name next to the data.
    pub source_name: String,
    pub source_url: String,
    /// When the oldest part was fetched, UTC milliseconds.
    pub updated_at: Option<i64>,
    pub items: Vec<Earning>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct CalendarResponse {
    pub from: String,
    pub to: String,
    /// By date, then time, all-day events first.
    pub events: Vec<CalendarEvent>,
    /// State of every source of `events`; empty when only earnings were asked for.
    pub sources: Vec<SourceStatus>,
    /// `null` when `kinds` has no `earnings`.
    pub earnings: Option<EarningsCalendar>,
}

/// By date, then all-day events, time, importance.
fn sort(events: &mut [CalendarEvent]) {
    events.sort_by(|a, b| {
        (&a.date, a.time, b.importance, &a.id).cmp(&(&b.date, b.time, a.importance, &b.id))
    });
}

/// The calendar service.
pub struct Calendar {
    /// `None`: the operator switched public sources off.
    feeds: Option<Feeds>,
    lists: Lists,
    pub finnhub: Finnhub,
    /// Day of the last warning about ending lists.
    warned: Mutex<Option<NaiveDate>>,
}

struct Feeds {
    fed: Feed,
    bea: Feed,
    eurostat: Feed,
}

struct Lists {
    bls: List,
    fomc: List,
    ecb: List,
}

impl Lists {
    fn load() -> Result<Self, parse::ParseError> {
        Ok(Self {
            bls: parse::list(SourceId::Bls, include_str!("data/bls.json"))?,
            fomc: parse::list(SourceId::Fed, include_str!("data/fomc.json"))?,
            ecb: parse::list(SourceId::Ecb, include_str!("data/ecb.json"))?,
        })
    }
}

impl Calendar {
    /// Reads the built-in lists and what an earlier run stored in
    /// `<data_dir>/calendar`. Fetches nothing.
    pub fn open(data_dir: &Path, settings: &CalendarSettings) -> anyhow::Result<Self> {
        let http = http::client(settings)?;
        let feeds = settings.public_sources.then(|| {
            let dir = data_dir.join("calendar");
            if let Err(err) = std::fs::create_dir_all(&dir) {
                tracing::warn!(%err, "cannot create the calendar directory; nothing will be stored");
            }
            let feed = |source, url: &url::Url, parser| {
                Feed::open(source, url.clone(), parser, http.clone(), &dir)
            };
            Feeds {
                fed: feed(SourceId::Fed, &settings.fed_url, parse::fed),
                bea: feed(SourceId::Bea, &settings.bea_url, parse::bea),
                eurostat: feed(SourceId::Eurostat, &settings.eurostat_url, parse::eurostat),
            }
        });
        let calendar = Self {
            feeds,
            lists: Lists::load()?,
            finnhub: Finnhub::new(http.clone(), settings.finnhub_url.clone()),
            warned: Mutex::default(),
        };
        calendar.warn_about_lists(Utc::now().date_naive());
        Ok(calendar)
    }

    /// Economic events from `from` to `to` (dates at the source, both included)
    /// and the state of every source.
    async fn events(
        &self,
        from: NaiveDate,
        to: NaiveDate,
        speeches: bool,
    ) -> (Vec<CalendarEvent>, Vec<SourceStatus>) {
        let today = Utc::now().date_naive();
        self.warn_about_lists(today);
        let (fed, bea, eurostat) = match &self.feeds {
            Some(f) => tokio::join!(f.fed.get(), f.bea.get(), f.eurostat.get()),
            None => (Snapshot::off(), Snapshot::off(), Snapshot::off()),
        };
        let (meetings, fed_until) = missing_meetings(&fed.events, &self.lists.fomc);
        let sources = vec![
            list_status(SourceId::Bls, &self.lists.bls, today),
            feed_status(SourceId::Bea, &bea),
            SourceStatus {
                covers_until: Some(fed_until.to_string()),
                ends_soon: ends_soon(fed_until, today),
                ..feed_status(SourceId::Fed, &fed)
            },
            feed_status(SourceId::Eurostat, &eurostat),
            list_status(SourceId::Ecb, &self.lists.ecb, today),
        ];
        let range = from.to_string()..=to.to_string();
        let mut events: Vec<CalendarEvent> = [
            &self.lists.bls.events,
            &self.lists.ecb.events,
            &*fed.events,
            &*bea.events,
            &*eurostat.events,
        ]
        .into_iter()
        .flatten()
        .chain(meetings)
        .filter(|e| range.contains(&e.date) && (speeches || e.kind != EventKind::Speech))
        .cloned()
        .collect();
        sort(&mut events);
        (events, sources)
    }

    /// Once a day, tells the operator which list ends soon.
    fn warn_about_lists(&self, today: NaiveDate) {
        let mut warned = self.warned.lock().unwrap_or_else(PoisonError::into_inner);
        if *warned == Some(today) {
            return;
        }
        *warned = Some(today);
        let lists = [
            ("BLS releases", &self.lists.bls),
            ("FOMC meetings", &self.lists.fomc),
            ("ECB meetings", &self.lists.ecb),
        ];
        for (name, list) in lists {
            if ends_soon(list.until, today) {
                tracing::warn!(
                    list = name,
                    until = %list.until,
                    "a built-in calendar list ends soon: update the server, or renew the list (docs/data-providers.md)"
                );
            }
        }
    }
}

/// Meetings of the built-in list for months in which the Fed's file has none
/// (it lists them only some months ahead), and the last meeting known.
fn missing_meetings<'a>(
    fed: &[CalendarEvent],
    list: &'a List,
) -> (impl Iterator<Item = &'a CalendarEvent> + use<'a>, NaiveDate) {
    let known: Vec<&str> = fed
        .iter()
        .filter(|e| e.id.starts_with("fed:fomc-meeting:"))
        .map(|e| e.date.as_str())
        .collect();
    let until = known
        .iter()
        .filter_map(|d| clock::parse_date(d))
        .fold(list.until, NaiveDate::max);
    let months: HashSet<String> = known
        .iter()
        .filter_map(|d| d.get(..7).map(str::to_owned))
        .collect();
    let missing = list
        .events
        .iter()
        .filter(move |e| e.date.get(..7).is_none_or(|m| !months.contains(m)));
    (missing, until)
}

fn ends_soon(until: NaiveDate, today: NaiveDate) -> bool {
    (until - today).num_days() < ENDS_SOON_DAYS
}

fn feed_status(id: SourceId, snapshot: &Snapshot) -> SourceStatus {
    SourceStatus {
        id,
        name: id.name().to_owned(),
        url: id.page().to_owned(),
        state: snapshot.state,
        updated_at: snapshot.updated_at,
        failing_since: snapshot.failing_since,
        covers_until: None,
        ends_soon: false,
    }
}

fn list_status(id: SourceId, list: &List, today: NaiveDate) -> SourceStatus {
    SourceStatus {
        id,
        name: id.name().to_owned(),
        url: id.page().to_owned(),
        state: SourceState::Ok,
        updated_at: list
            .read_on
            .and_hms_opt(0, 0, 0)
            .map(|t| t.and_utc().timestamp_millis()),
        failing_since: None,
        covers_until: Some(list.until.to_string()),
        ends_soon: ends_soon(list.until, today),
    }
}

pub fn router() -> Router<AppState> {
    Router::new().route("/calendar", get(get_calendar))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CalendarQuery {
    /// First day, `YYYY-MM-DD`.
    #[param(example = "2027-01-25")]
    pub from: String,
    /// Last day, included; at most 62 days in all.
    #[param(example = "2027-01-31")]
    pub to: String,
    /// Comma-separated: `macro` (releases and central banks), `speeches`,
    /// `earnings`. Default `macro,earnings`.
    #[serde(default)]
    pub kinds: Option<String>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Kinds {
    releases: bool,
    speeches: bool,
    earnings: bool,
}

/// A valid query, or every field that is wrong.
fn validate(q: &CalendarQuery) -> Result<(NaiveDate, NaiveDate, Kinds), Vec<FieldError>> {
    let mut errors = Vec::new();
    let mut date = |field, text: &str| {
        let date = clock::parse_date(text).filter(|d| (2000..2100).contains(&d.year()));
        if date.is_none() {
            errors.push(FieldError {
                field,
                message: "expected a date, YYYY-MM-DD".into(),
            });
        }
        date
    };
    let (from, to) = (date("from", &q.from), date("to", &q.to));
    let mut kinds = Kinds::default();
    for kind in q.kinds.as_deref().unwrap_or("macro,earnings").split(',') {
        match kind.trim() {
            "macro" => kinds.releases = true,
            "speeches" => kinds.speeches = true,
            "earnings" => kinds.earnings = true,
            _ => {
                errors.push(FieldError {
                    field: "kinds",
                    message: "expected macro, speeches or earnings, separated by commas".into(),
                });
                break;
            }
        }
    }
    let (Some(from), Some(to)) = (from, to) else {
        return Err(errors);
    };
    if !(0..MAX_DAYS).contains(&(to - from).num_days()) {
        errors.push(FieldError {
            field: "to",
            message: format!(
                "must be from the first day to {} days after it",
                MAX_DAYS - 1
            ),
        });
    }
    if errors.is_empty() {
        Ok((from, to, kinds))
    } else {
        Err(errors)
    }
}

/// Economic events and company earnings in a range of days.
///
/// Economic events are the same for everyone. Earnings are fetched with the
/// caller's own Finnhub key and never shared; without a key `earnings.state` is
/// `no_key`. A source that fails does not fail the request: see `sources` and
/// `earnings.state`.
#[utoipa::path(get, path = "/api/v1/calendar", tag = "calendar", operation_id = "get_calendar",
    security(("bearer" = [])),
    params(CalendarQuery),
    responses(
        (status = 200, description = "Events in the range, and which sources they come from", body = CalendarResponse),
        (status = 400, description = "`bad_request`", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "`unauthorized`", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`validation_failed`", body = Problem, content_type = "application/problem+json"),
    ))]
pub async fn get_calendar(
    State(state): State<AppState>,
    user: AuthUser,
    ApiQuery(q): ApiQuery<CalendarQuery>,
) -> ApiResult<([(HeaderName, &'static str); 1], Json<CalendarResponse>)> {
    let (from, to, kinds) = validate(&q).map_err(ApiError::Validation)?;
    let economic = async {
        if kinds.releases || kinds.speeches {
            let (mut events, sources) = state.calendar.events(from, to, kinds.speeches).await;
            if !kinds.releases {
                events.retain(|e| e.kind == EventKind::Speech);
            }
            (events, sources)
        } else {
            (Vec::new(), Vec::new())
        }
    };
    let earnings = async {
        if kinds.earnings {
            earnings(&state, user.user_id, from, to).await.map(Some)
        } else {
            Ok(None)
        }
    };
    let ((events, sources), earnings) = tokio::join!(economic, earnings);
    let body = CalendarResponse {
        from: from.to_string(),
        to: to.to_string(),
        events,
        sources,
        earnings: earnings?,
    };
    // Earnings are the user's own: no shared cache may keep them.
    Ok(([(header::CACHE_CONTROL, "private, no-store")], Json(body)))
}

async fn earnings(
    state: &AppState,
    user: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> ApiResult<EarningsCalendar> {
    let finnhub = &state.calendar.finnhub;
    let answer = |state, updated_at, items| EarningsCalendar {
        state,
        source_name: "Finnhub".to_owned(),
        source_url: "https://finnhub.io".to_owned(),
        updated_at,
        items,
    };
    // Before the key; see `Finnhub::slot`.
    let slot: Arc<_> = finnhub.slot(user);
    let key = credentials::load(&state.db, state.market.secrets(), user, FINNHUB).await?;
    let Some((key, _)) = key else {
        finnhub.forget(user);
        return Ok(answer(EarningsState::NoKey, None, Vec::new()));
    };
    let found = finnhub.earnings(&slot, &key.secret, from, to).await;
    let state = found.failure.map_or(EarningsState::Ok, Failure::state);
    Ok(answer(state, found.updated_at, found.items))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
