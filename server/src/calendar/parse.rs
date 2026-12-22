//! The formats of the public sources, as pure functions over their bytes.
//!
//! They return only listed releases ([`super::releases`]) and speeches, skip
//! entries they cannot read, and fail when nothing is left: an empty calendar
//! means the format changed, and must not replace a good one.

use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, Datelike, NaiveDate, NaiveTime, Utc};
use serde::Deserialize;
use serde_json::Value;

use super::{
    CalendarEvent, EventKind, Importance, SourceId,
    clock::{eastern_date, eastern_to_utc, parse_clock, parse_date},
    releases::{self, Release},
};

/// Longest title or detail kept from a source.
const MAX_TEXT: usize = 200;

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("not the expected JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("not UTF-8 text")]
    Encoding,
    #[error("no known release in it; the format may have changed")]
    Empty,
    #[error("bad entry `{0}`")]
    Entry(String),
}

type Parsed = Result<Vec<CalendarEvent>, ParseError>;

/// When something happens: a Fed or BLS wall time, or only a date.
enum When {
    Eastern(NaiveDate, Option<NaiveTime>),
    Instant(DateTime<Utc>),
}

impl When {
    fn date(&self) -> NaiveDate {
        match self {
            Self::Eastern(date, _) => *date,
            Self::Instant(at) => eastern_date(*at),
        }
    }

    fn time(&self) -> Option<i64> {
        match self {
            Self::Eastern(date, time) => eastern_to_utc(*date, (*time)?),
            Self::Instant(at) => Some(at.timestamp_millis()),
        }
    }
}

fn event(release: &Release, when: &When, detail: Option<String>) -> CalendarEvent {
    let date = when.date();
    CalendarEvent {
        id: format!("{}:{}:{date}", release.source.as_str(), release.slug),
        kind: release.kind,
        title: release.title.to_owned(),
        detail,
        region: release.source.region(),
        importance: release.importance,
        time: when.time(),
        date: date.to_string(),
        source: release.source,
    }
}

/// Drops repeated ids (sources list some releases twice) and sorts.
fn finish(mut events: Vec<CalendarEvent>) -> Parsed {
    if events.is_empty() {
        return Err(ParseError::Empty);
    }
    let mut seen = HashSet::new();
    events.retain(|e| seen.insert(e.id.clone()));
    super::sort(&mut events);
    Ok(events)
}

/// JSON with an optional byte order mark.
fn json<'a, T: Deserialize<'a>>(body: &'a [u8]) -> Result<T, ParseError> {
    let body = body.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(body);
    Ok(serde_json::from_slice(body)?)
}

// ---- Federal Reserve ----

#[derive(Deserialize)]
struct FedFile {
    events: Vec<FedEntry>,
}

/// Every field can be missing: the last entry of the file is an empty object.
#[derive(Deserialize, Default)]
#[serde(default)]
struct FedEntry {
    title: String,
    description: String,
    time: String,
    /// `2027-01`; empty in entries that lost their date.
    month: String,
    /// `8` or `8, 15, 22, 29`.
    days: String,
    #[serde(rename = "type")]
    kind: String,
}

/// `https://www.federalreserve.gov/json/calendar.json`.
pub fn fed(body: &[u8]) -> Parsed {
    let file: FedFile = json(body)?;
    let mut out = Vec::new();
    for entry in &file.events {
        let time = parse_clock(&entry.time);
        for day in entry.days.split(',') {
            let Some(date) = parse_date(&format!("{}-{:0>2}", entry.month.trim(), day.trim()))
            else {
                continue;
            };
            let when = When::Eastern(date, time);
            if matches!(entry.kind.as_str(), "Speeches" | "Testimony") {
                out.extend(speech(entry, &when));
            } else if let Some(release) = releases::find(SourceId::Fed, &plain(&entry.title)) {
                // "Meeting of December 8-9", "Two-day meeting, …".
                // Other descriptions are links and boilerplate.
                let detail = plain(&entry.description);
                let detail = detail.strip_suffix(" Press Conference").unwrap_or(&detail);
                let detail = detail
                    .contains("eeting")
                    .then(|| some_text(detail))
                    .flatten();
                out.push(event(release, &when, detail));
            }
        }
    }
    // Speeches alone are not a calendar of releases.
    if out.iter().all(|e| e.kind == EventKind::Speech) {
        return Err(ParseError::Empty);
    }
    finish(out)
}

fn speech(entry: &FedEntry, when: &When) -> Option<CalendarEvent> {
    let title = some_text(&plain(&entry.title))?;
    let date = when.date();
    let slug: String = title
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let at = when.time().map_or(0, |t| t / 60_000);
    Some(CalendarEvent {
        // One person can speak twice a day.
        id: format!("fed:speech:{date}:{at}:{slug}"),
        kind: EventKind::Speech,
        title,
        detail: some_text(&plain(&entry.description)),
        region: SourceId::Fed.region(),
        importance: Importance::Low,
        time: when.time(),
        date: date.to_string(),
        source: SourceId::Fed,
    })
}

/// Text of an HTML fragment that may itself be escaped (`&lt;p&gt;…`): tags
/// become spaces, entities characters. The result is shown as text, never as
/// HTML.
fn plain(html: &str) -> String {
    let unescaped = entities(html);
    let mut text = String::with_capacity(unescaped.len());
    let mut in_tag = false;
    for c in unescaped.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                text.push(' ');
            }
            _ if !in_tag => text.push(c),
            _ => {}
        }
    }
    let text = entities(&text);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let decoded = rest.find(';').filter(|end| *end <= 10).and_then(|end| {
            let c = match &rest[1..end] {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                "ndash" => '\u{2013}',
                "mdash" => '\u{2014}',
                "rsquo" => '\u{2019}',
                "lsquo" => '\u{2018}',
                "rdquo" => '\u{201D}',
                "ldquo" => '\u{201C}',
                name => {
                    let code = name.strip_prefix('#')?;
                    let code = match code.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => code.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            Some((c, end))
        });
        match decoded {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn some_text(text: &str) -> Option<String> {
    let text: String = text
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_TEXT)
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

// ---- BEA ----

/// `https://apps.bea.gov/API/signup/release_dates.json`: release name to dates
/// (UTC), next to other members such as `file_last_updated`.
pub fn bea(body: &[u8]) -> Parsed {
    let file: serde_json::Map<String, Value> = json(body)?;
    let mut out = Vec::new();
    for (name, value) in &file {
        let Some(release) = releases::find(SourceId::Bea, name) else {
            continue;
        };
        let dates = value.get("release_dates").and_then(Value::as_array);
        for date in dates.into_iter().flatten().filter_map(Value::as_str) {
            if let Ok(at) = DateTime::parse_from_rfc3339(date) {
                out.push(event(release, &When::Instant(at.to_utc()), None));
            }
        }
    }
    finish(out)
}

// ---- Eurostat ----

/// `https://ec.europa.eu/eurostat/o/calendars/eventsIcal`: iCalendar, dates
/// only. Eurostat marks its press releases for the euro area in `X-CATEGORY`;
/// everything else (articles, detailed tables) is left out.
pub fn eurostat(body: &[u8]) -> Parsed {
    let text = std::str::from_utf8(body).map_err(|_| ParseError::Encoding)?;
    // Long lines continue on the next one after a space or tab.
    let text = text
        .replace("\r\n", "\n")
        .replace("\n ", "")
        .replace("\n\t", "");
    let mut out = Vec::new();
    let (mut date, mut name, mut indicator) = (None, String::new(), false);
    for line in text.lines() {
        let (key, value) = line.split_once(':').unwrap_or((line, ""));
        // `DTSTART;VALUE=DATE`
        match key.split(';').next().unwrap_or(key) {
            "BEGIN" if value == "VEVENT" => {
                (date, name, indicator) = (None, String::new(), false);
            }
            "DTSTART" => {
                let day = value.get(..8).unwrap_or(value);
                date = NaiveDate::parse_from_str(day, "%Y%m%d").ok();
            }
            "SUMMARY" => name = value.replace("\\,", ",").replace("\\;", ";"),
            "X-CATEGORY" => {
                indicator = value
                    .replace("\\,", ",")
                    .split(',')
                    .any(|c| c.trim() == "Euro indicators release");
            }
            "END" if value == "VEVENT" && indicator => {
                if let (Some(date), Some(release)) =
                    (date, releases::find(SourceId::Eurostat, &name))
                {
                    out.push(event(release, &When::Eastern(date, None), None));
                }
            }
            _ => {}
        }
    }
    finish(out)
}

// ---- Lists kept in the repository ----

/// `data/*.json`: dates copied by hand from a page scripts may not read (BLS)
/// or that has no machine-readable form.
#[derive(Deserialize)]
struct ListFile {
    /// Day the page was read.
    read_on: String,
    releases: Vec<ListRelease>,
}

#[derive(Deserialize)]
struct ListRelease {
    name: String,
    /// Eastern Time, `08:30`; absent when the page gives none.
    time: Option<String>,
    /// Date to the period covered.
    dates: BTreeMap<String, String>,
}

#[derive(Debug)]
pub struct List {
    pub read_on: NaiveDate,
    /// The last date in it.
    pub until: NaiveDate,
    pub events: Vec<CalendarEvent>,
}

/// Reads a list from the repository. Strict, unlike the parsers above: every
/// mistake is ours, and a test loads each file.
pub fn list(source: SourceId, text: &str) -> Result<List, ParseError> {
    let file: ListFile = json(text.as_bytes())?;
    let bad = |what: &str| ParseError::Entry(what.to_owned());
    let mut out = Vec::new();
    for entry in &file.releases {
        let release = releases::find(source, &entry.name).ok_or_else(|| bad(&entry.name))?;
        let time = match &entry.time {
            Some(t) => Some(NaiveTime::parse_from_str(t, "%H:%M").map_err(|_| bad(t))?),
            None => None,
        };
        for (date, detail) in &entry.dates {
            let day = parse_date(date)
                .filter(|d| d.weekday().num_days_from_monday() < 5)
                .ok_or_else(|| bad(date))?;
            out.push(event(release, &When::Eastern(day, time), some_text(detail)));
        }
    }
    let events = finish(out)?;
    let until = events
        .iter()
        .filter_map(|e| parse_date(&e.date))
        .max()
        .ok_or(ParseError::Empty)?;
    Ok(List {
        read_on: parse_date(&file.read_on).ok_or_else(|| bad(&file.read_on))?,
        until,
        events,
    })
}
