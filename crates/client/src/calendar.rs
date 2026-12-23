//! The event calendar (`docs/api-calendar.md`).

use candela_model::TimestampMs;
use serde::Deserialize;

use crate::http::Request;
use crate::{Client, Result};

/// What to ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarRequest {
    /// First day, `YYYY-MM-DD`. The server filters by the date at the source:
    /// ask for a day more on both sides to fill the user's own days.
    pub from: String,
    /// Last day, included; at most 62 days.
    pub to: String,
    /// Statistics and central banks.
    pub releases: bool,
    /// Speeches of the Federal Reserve.
    pub speeches: bool,
    /// Company earnings, with the user's own Finnhub key.
    pub earnings: bool,
}

/// The calendar of some days.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Calendar {
    /// First day.
    pub from: String,
    /// Last day.
    pub to: String,
    /// By date and time, events without a time first.
    pub events: Vec<CalendarEvent>,
    /// Where they come from. Name the sources next to the events.
    pub sources: Vec<CalendarSource>,
    /// `None` when they were not asked for.
    pub earnings: Option<EarningsCalendar>,
}

/// A scheduled event.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CalendarEvent {
    /// Stays the same for one release on one day.
    pub id: String,
    /// What it is.
    pub kind: CalendarEventKind,
    /// Title.
    pub title: String,
    /// Period, meeting or subject.
    pub detail: Option<String>,
    /// `us` or `eu`.
    pub region: String,
    /// How much it usually moves markets.
    pub importance: Importance,
    /// UTC ms; `None` when the source gives only a date.
    pub time: Option<TimestampMs>,
    /// Date at the source. With a `time`, group by that in the user's time zone.
    pub date: String,
    /// Id of its [`CalendarSource`].
    pub source: String,
}

/// Kind of an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CalendarEventKind {
    /// Statistics.
    Release,
    /// Decisions, minutes and reports of central banks.
    Policy,
    /// Speeches and testimony.
    Speech,
    /// Something this version does not know.
    #[serde(other)]
    Other,
}

/// Importance of an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Importance {
    /// Low.
    Low,
    /// Medium.
    Medium,
    /// High.
    High,
}

/// Where events come from.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CalendarSource {
    /// Id, e.g. `bls`.
    pub id: String,
    /// Name to show.
    pub name: String,
    /// Its own calendar, to link to.
    pub url: String,
    /// How it is doing.
    pub state: CalendarSourceState,
    /// When its dates were read, UTC ms.
    pub updated_at: Option<TimestampMs>,
    /// Since when refreshing it fails, UTC ms.
    pub failing_since: Option<TimestampMs>,
    /// Last date of a list built into the server; later events are missing.
    pub covers_until: Option<String>,
    /// That date is near: the server needs an update.
    pub ends_soon: bool,
}

/// State of a source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CalendarSourceState {
    /// Up to date.
    Ok,
    /// The last refresh failed; the events are from `updated_at`.
    Stale,
    /// Never loaded: its events are missing.
    Unavailable,
    /// Being loaded for the first time: ask again in a few seconds.
    Loading,
    /// Switched off on this server.
    Off,
    /// Something this version does not know.
    #[serde(other)]
    Other,
}

/// Company earnings.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct EarningsCalendar {
    /// Whether they are complete.
    pub state: EarningsState,
    /// The source to name next to them.
    pub source_name: String,
    /// Its address.
    pub source_url: String,
    /// When the oldest part was loaded, UTC ms.
    pub updated_at: Option<TimestampMs>,
    /// The reports.
    pub items: Vec<Earning>,
}

/// State of the earnings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EarningsState {
    /// Complete, as far as the server can tell.
    Ok,
    /// The user has no Finnhub key: Settings → Data providers.
    NoKey,
    /// Finnhub refuses the key.
    KeyRejected,
    /// Too many requests; try again in a minute.
    RateLimited,
    /// Finnhub does not answer.
    Unavailable,
    /// Something this version does not know.
    #[serde(other)]
    Other,
}

/// When on its day a company reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EarningsSession {
    /// Before the market opens.
    BeforeOpen,
    /// While it is open.
    DuringMarket,
    /// After it closes.
    AfterClose,
    /// Something this version does not know.
    #[serde(other)]
    Other,
}

/// One company's report.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Earning {
    /// US ticker without an exchange.
    pub symbol: String,
    /// Day in New York, `YYYY-MM-DD`.
    pub date: String,
    /// `None` when not known.
    pub session: Option<EarningsSession>,
    /// Fiscal year.
    pub year: Option<i32>,
    /// Fiscal quarter.
    pub quarter: Option<i32>,
    /// Expected earnings per share, US dollars.
    pub eps_estimate: Option<f64>,
    /// Reported ones.
    pub eps_actual: Option<f64>,
    /// Expected revenue, US dollars.
    pub revenue_estimate: Option<f64>,
    /// Reported one.
    pub revenue_actual: Option<f64>,
}

impl Client {
    /// Loads the event calendar. A source that fails is no error: see
    /// [`Calendar::sources`].
    pub async fn calendar(&self, request: CalendarRequest) -> Result<Calendar> {
        let kinds: Vec<&str> = [
            (request.releases, "macro"),
            (request.speeches, "speeches"),
            (request.earnings, "earnings"),
        ]
        .into_iter()
        .filter_map(|(wanted, name)| wanted.then_some(name))
        .collect();
        let req = Request::get(&["calendar"])
            .query("from", request.from)
            .query("to", request.to)
            .query("kinds", kinds.join(","));
        self.fetch(req).await
    }
}
