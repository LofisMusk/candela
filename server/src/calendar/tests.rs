//! The calendar against saved samples (`testdata/`, December 2026) and local
//! fake services; never the internet, except [`live_sources`] on request.

use std::{fmt::Write as _, path::PathBuf, time::Duration};

use serde_json::json;
use url::Url;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header, method, path, query_param},
};

use super::*;

const FED: &[u8] = include_bytes!("testdata/fed.json");
const BEA: &[u8] = include_bytes!("testdata/bea.json");
const EUROSTAT: &[u8] = include_bytes!("testdata/eurostat.ics");
const FINNHUB: &[u8] = include_bytes!("testdata/finnhub.json");
const KEY: &str = "test-key-0123456789";

fn day(text: &str) -> NaiveDate {
    clock::parse_date(text).unwrap()
}

/// `2027-01-15T14:15 g17`, or without a time for all-day events.
fn lines(events: &[CalendarEvent]) -> Vec<String> {
    events
        .iter()
        .map(|e| {
            let mut line = match e.time {
                Some(ms) => chrono::DateTime::from_timestamp_millis(ms)
                    .unwrap()
                    .format("%Y-%m-%dT%H:%M")
                    .to_string(),
                None => e.date.clone(),
            };
            write!(line, " {}", e.id.split(':').nth(1).unwrap()).unwrap();
            line
        })
        .collect()
}

fn by_id<'a>(events: &'a [CalendarEvent], id: &str) -> &'a CalendarEvent {
    events.iter().find(|e| e.id == id).unwrap()
}

// ---- Formats ----

#[test]
fn fed_calendar() {
    let events = parse::fed(FED).unwrap();
    let (speeches, rest): (Vec<_>, Vec<_>) = events
        .into_iter()
        .partition(|e| e.kind == EventKind::Speech);
    // No holidays, daily rates or entries without a month.
    assert_eq!(
        lines(&rest),
        [
            "2026-12-09T19:00 fomc-meeting",
            "2026-12-09T19:30 fomc-press",
            "2026-12-30T19:00 fomc-minutes",
            "2027-01-07T21:30 h41",
            "2027-01-08T20:00 g19",
            "2027-01-14T21:30 h41",
            "2027-01-15T14:15 g17",
            "2027-01-21T21:30 h41",
            "2027-01-26T18:00 h6",
            "2027-01-28T21:30 h41",
        ]
    );
    let detail = |id| by_id(&rest, id).detail.as_deref();
    assert_eq!(
        detail("fed:fomc-meeting:2026-12-09"),
        Some("Two-day meeting, December 8 - 9")
    );
    assert_eq!(
        detail("fed:fomc-minutes:2026-12-30"),
        Some("Meeting of December 8-9")
    );
    assert_eq!(detail("fed:fomc-press:2026-12-09"), None);

    assert_eq!(speeches.len(), 3);
    assert!(speeches.iter().all(|e| e.importance == Importance::Low));
    assert_eq!(
        speeches[0].title,
        "Testimony - Vice Chair for Supervision Michelle W. Bowman"
    );
    assert_eq!(
        speeches[0].detail.as_deref(),
        Some("Hearing on Oversight of Prudential Regulators")
    );
}

#[test]
fn text_from_the_fed_is_plain() {
    let body = json!({ "events": [
        { "title": "FOMC  Meeting ", "month": "2027-01", "days": "27", "time": "", "type": "FOMC",
          "description": "&lt;p onclick=&quot;x()&quot;&gt;Two-day meeting &amp;amp; more&lt;/p&gt;" },
        { "title": "Speech &#8211; Governor O&#39;Neil &bogus; &", "month": "2027-01", "days": "5",
          "time": "9:00 a.m.", "type": "Speeches", "description": "<script>a</script>" },
        { "title": "Beige Book", "month": "2027-02", "days": "30, x, 3", "time": "2:00 p.m.", "type": "Beige" },
    ]});
    let events = parse::fed(body.to_string().as_bytes()).unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(events[0].title, "Speech \u{2013} Governor O'Neil &bogus; &");
    assert_eq!(events[0].detail.as_deref(), Some("a"));
    assert_eq!(events[1].detail.as_deref(), Some("Two-day meeting & more"));
    // Without a time it is an all-day event.
    assert_eq!(events[1].time, None);
    // 30 February does not exist, the 3rd does.
    assert_eq!(events[2].date, "2027-02-03");
}

#[test]
fn bea_calendar() {
    let events = parse::bea(BEA).unwrap();
    assert_eq!(
        lines(&events),
        [
            "2026-12-08T13:30 trade",
            "2026-12-23T13:30 gdp",
            "2026-12-23T13:30 pce",
            "2027-01-07T13:30 trade",
            "2027-01-28T13:30 gdp",
            "2027-01-28T13:30 pce",
            "2027-03-09T13:30 trade",
            "2027-03-31T12:30 gdp",
            "2027-03-31T12:30 pce",
            "2027-07-07T12:30 trade",
            "2027-07-29T12:30 gdp",
            "2027-07-29T12:30 pce",
        ]
    );
    // The same date twice is one event.
    let twice = json!({ "Gross Domestic Product": { "release_dates":
        ["2027-01-28T13:30:00+00:00", "2027-01-28T13:30:00+00:00", "soon", 5] } });
    assert_eq!(parse::bea(twice.to_string().as_bytes()).unwrap().len(), 1);
}

#[test]
fn eurostat_calendar() {
    let events = parse::eurostat(EUROSTAT).unwrap();
    // Not "GDP main aggregates and employment - update", articles or tables.
    assert_eq!(
        lines(&events),
        [
            "2027-01-07 unemployment",
            "2027-01-07 producer-prices",
            "2027-01-08 retail-trade",
            "2027-01-19 hicp",
            "2027-01-29 gdp-preliminary",
        ]
    );
    assert!(events.iter().all(|e| e.region == Region::Eu));
    // Continued lines are joined.
    let folded = String::from_utf8(EUROSTAT.to_vec())
        .unwrap()
        .replace("SUMMARY:Unemployment", "SUMMARY:Unemp\r\n loyment");
    assert_eq!(parse::eurostat(folded.as_bytes()).unwrap(), events);
}

#[test]
fn a_changed_format_is_an_error_not_an_empty_calendar() {
    type Parser = public::Parser;
    let cases: [(Parser, &[u8]); 9] = [
        (parse::fed, b"<html>maintenance</html>"),
        (parse::fed, b"{\"events\":[]}"),
        (parse::fed, b"{\"items\":[]}"),
        (parse::bea, b"{}"),
        (parse::bea, b"[]"),
        (parse::bea, b"{\"Gross Domestic Product\":{\"dates\":[]}}"),
        (parse::eurostat, b"BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n"),
        (parse::eurostat, b"<html></html>"),
        (parse::eurostat, b"\xff\xfe"),
    ];
    for (parser, body) in cases {
        assert!(parser(body).is_err(), "{}", String::from_utf8_lossy(body));
    }
}

#[test]
fn built_in_lists() {
    let lists = Lists::load().unwrap();
    let list = &lists.bls.events;
    let cpi = by_id(list, "bls:cpi:2027-01-13");
    assert_eq!(cpi.detail.as_deref(), Some("December 2026"));
    assert_eq!(cpi.importance, Importance::High);
    assert_eq!(cpi.time, Some(1_799_847_000_000)); // 13:30 UTC, winter
    let summer = by_id(list, "bls:employment:2027-07-02");
    assert_eq!(summer.time, Some(1_814_531_400_000)); // 12:30 UTC
    for slug in ["cpi", "ppi", "employment", "jolts", "import-prices"] {
        let id = format!("bls:{slug}:2027-");
        let count = list.iter().filter(|e| e.id.starts_with(&id)).count();
        assert_eq!(count, 12, "{slug}");
    }
    assert!(lists.fomc.events.iter().all(|e| e.time.is_none()));
    assert_eq!(lists.ecb.events[0].id, "ecb:policy-meeting:2027-02-04");
    assert!(lists.bls.until >= day("2027-12-16"));

    let bad = |name: &str, date: &str| {
        let text = json!({ "read_on": "2026-12-22",
            "releases": [{ "name": name, "time": "08:30", "dates": { date: "x" } }] });
        parse::list(SourceId::Bls, &text.to_string())
    };
    assert!(bad("Consumer Price Index", "2027-01-13").is_ok());
    assert!(bad("Consumer Prices", "2027-01-13").is_err());
    assert!(bad("Consumer Price Index", "2027-01-16").is_err()); // a Saturday
    assert!(bad("Consumer Price Index", "2027-13-01").is_err());
}

#[test]
fn listed_meetings_fill_only_months_the_fed_has_not_published() {
    let lists = Lists::load().unwrap();
    let fed = json!({ "events": [
        // Moved by a day against the list.
        { "title": "FOMC Meeting", "month": "2027-01", "days": "28", "time": "2:00 p.m.", "type": "FOMC" },
        { "title": "FOMC Meeting", "month": "2028-06", "days": "14", "time": "2:00 p.m.", "type": "FOMC" },
    ]});
    let fed = parse::fed(fed.to_string().as_bytes()).unwrap();
    let (missing, until) = missing_meetings(&fed, &lists.fomc);
    let missing: Vec<_> = missing.map(|e| e.date.as_str()).collect();
    assert_eq!(missing[0], "2027-03-17");
    assert_eq!(missing.len(), lists.fomc.events.len() - 1);
    assert_eq!(until, day("2028-06-14"));

    let (all, until) = missing_meetings(&[], &lists.fomc);
    assert_eq!(all.count(), lists.fomc.events.len());
    assert_eq!(until, lists.fomc.until);
}

#[test]
fn queries_are_checked() {
    let check = |from: &str, to: &str, kinds: Option<&str>| {
        validate(&CalendarQuery {
            from: from.into(),
            to: to.into(),
            kinds: kinds.map(Into::into),
        })
        .map(|(_, _, kinds)| kinds)
        .map_err(|e| e.iter().map(|f| f.field).collect::<Vec<_>>())
    };
    let both = Kinds {
        releases: true,
        speeches: false,
        earnings: true,
    };
    assert_eq!(check("2027-01-25", "2027-01-31", None), Ok(both));
    assert_eq!(check("2027-01-01", "2027-03-03", None), Ok(both)); // 62 days
    assert_eq!(check("2027-01-01", "2027-03-04", None), Err(vec!["to"]));
    assert_eq!(check("2027-01-02", "2027-01-01", None), Err(vec!["to"]));
    assert_eq!(check("x", "1999-01-01", None), Err(vec!["from", "to"]));
    let all = check("2027-01-01", "2027-01-01", Some("macro, speeches,earnings"));
    assert_eq!(
        all,
        Ok(Kinds {
            speeches: true,
            ..both
        })
    );
    let bad = check("2027-01-01", "2027-01-01", Some("macro,,dividends"));
    assert_eq!(bad, Err(vec!["kinds"]));
}

#[test]
fn lists_report_their_end_in_time() {
    let until = day("2027-12-16");
    assert!(!ends_soon(until, day("2027-10-17")));
    assert!(ends_soon(until, day("2027-10-18")));
    assert!(ends_soon(until, day("2028-01-01")));
}

// ---- Service ----

struct Fixture {
    server: MockServer,
    dir: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Fixture {
    async fn new() -> Self {
        Self {
            server: MockServer::start().await,
            dir: std::env::temp_dir().join(format!("candela-calendar-{}", Uuid::new_v4())),
        }
    }

    fn settings(&self) -> CalendarSettings {
        let url = |p: &str| Url::parse(&self.server.uri()).unwrap().join(p).unwrap();
        CalendarSettings {
            public_sources: true,
            fed_url: url("fed"),
            bea_url: url("bea"),
            eurostat_url: url("eurostat"),
            finnhub_url: url("api/v1/"),
        }
    }

    /// The service on this fixture's directory; again = after a restart.
    fn calendar(&self) -> Calendar {
        Calendar::open(&self.dir, &self.settings()).unwrap()
    }

    async fn source(&self, name: &str, response: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path(format!("/{name}")))
            .respond_with(response)
            .mount(&self.server)
            .await;
    }

    async fn sources(&self) {
        for (name, body) in [("fed", FED), ("bea", BEA), ("eurostat", EUROSTAT)] {
            let ok = ResponseTemplate::new(200).set_body_bytes(body);
            self.source(name, ok).await;
        }
    }

    async fn earnings(&self, response: ResponseTemplate) {
        Mock::given(method("GET"))
            .and(path("/api/v1/calendar/earnings"))
            .and(header("x-finnhub-token", KEY))
            .respond_with(response)
            .mount(&self.server)
            .await;
    }

    async fn requests(&self) -> usize {
        self.server.received_requests().await.unwrap().len()
    }
}

fn status(sources: &[SourceStatus], id: SourceId) -> &SourceStatus {
    sources.iter().find(|s| s.id == id).unwrap()
}

const JANUARY: (&str, &str) = ("2027-01-04", "2027-01-31");

async fn january(calendar: &Calendar) -> (Vec<CalendarEvent>, Vec<SourceStatus>) {
    calendar.events(day(JANUARY.0), day(JANUARY.1), false).await
}

#[tokio::test]
async fn sources_are_merged_stored_and_fetched_once() {
    let f = Fixture::new().await;
    f.sources().await;
    let calendar = f.calendar();
    let answers = futures_util::future::join_all((0..8).map(|_| january(&calendar))).await;
    let (events, sources) = &answers[0];
    assert!(answers.iter().all(|(e, _)| e == events));
    assert_eq!(f.requests().await, 3);
    assert!(sources.iter().all(|s| s.state == SourceState::Ok));
    let ids: Vec<_> = sources.iter().map(|s| s.id).collect();
    assert_eq!(ids, SourceId::ALL);

    // Sorted by date; on one date all-day events first, then by time.
    let on = |date: &str| {
        let day: Vec<_> = events.iter().filter(|e| e.date == date).collect();
        day.iter().map(|e| e.id.as_str()).collect::<Vec<_>>()
    };
    assert!(events.is_sorted_by_key(|e| &e.date));
    assert_eq!(
        on("2027-01-08"),
        [
            "eurostat:retail-trade:2027-01-08",
            "bls:employment:2027-01-08",
            "fed:g19:2027-01-08",
        ]
    );
    // From the built-in list: the Fed's sample has no meeting in 2027.
    assert_eq!(on("2027-01-27"), ["fed:fomc-meeting:2027-01-27"]);

    // What was asked of the sources tells them nothing about this server.
    for request in f.server.received_requests().await.unwrap() {
        let agent = request.headers["user-agent"].to_str().unwrap();
        assert_eq!(agent, concat!("candela-server/", env!("CARGO_PKG_VERSION")));
        assert!(!request.headers.contains_key("from"));
        assert!(!request.headers.contains_key("referer"));
    }

    // A restart reads the stored copies.
    let (again, _) = january(&f.calendar()).await;
    assert_eq!(&again, events);
    assert_eq!(f.requests().await, 3);
}

#[tokio::test]
async fn a_failing_source_is_named_and_does_not_hide_the_others() {
    let f = Fixture::new().await;
    f.source("fed", ResponseTemplate::new(503)).await;
    f.source("bea", ResponseTemplate::new(200).set_body_bytes(BEA))
        .await;
    // Not followed, wherever it points.
    let moved = ResponseTemplate::new(302).insert_header("location", "/bea");
    f.source("eurostat", moved).await;
    let calendar = f.calendar();
    let before = clock::now_ms();
    let (events, sources) = january(&calendar).await;
    let ids: HashSet<_> = events.iter().map(|e| e.source).collect();
    assert_eq!(
        ids,
        HashSet::from([SourceId::Bls, SourceId::Bea, SourceId::Fed])
    );
    for id in [SourceId::Fed, SourceId::Eurostat] {
        let source = status(&sources, id);
        assert_eq!(source.state, SourceState::Unavailable);
        assert!(source.failing_since.unwrap() >= before);
        assert_eq!(source.updated_at, None);
    }
    assert_eq!(status(&sources, SourceId::Bea).state, SourceState::Ok);
    // Left alone for a while after a failure.
    january(&calendar).await;
    assert_eq!(f.requests().await, 3);
}

#[tokio::test]
async fn an_old_copy_survives_a_failed_refresh() {
    let f = Fixture::new().await;
    f.sources().await;
    january(&f.calendar()).await;
    // The stored copy of BEA gets two days older, and BEA breaks.
    let file = f.dir.join("calendar/bea");
    let stored = std::fs::read(&file).unwrap();
    let end = stored.iter().position(|b| *b == b'\n').unwrap();
    let old = clock::now_ms() - 48 * 3_600_000;
    let mut aged = format!("{{\"fetched_at\":{old}}}").into_bytes();
    aged.extend_from_slice(&stored[end..]);
    std::fs::write(&file, &aged).unwrap();
    f.server.reset().await;
    f.source("bea", ResponseTemplate::new(200).set_body_string("{}"))
        .await;

    let calendar = f.calendar();
    let (events, _) = january(&calendar).await; // starts the refresh
    let bea = loop {
        let (_, sources) = january(&calendar).await;
        let bea = status(&sources, SourceId::Bea).clone();
        if bea.state != SourceState::Ok {
            break bea;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    assert_eq!(bea.state, SourceState::Stale);
    assert_eq!(bea.updated_at, Some(old));
    assert!(bea.failing_since.is_some());
    assert!(events.iter().any(|e| e.id == "bea:gdp:2027-01-28"));
    // The bad answer did not replace the file, and damage only costs a fetch.
    assert_eq!(std::fs::read(&file).unwrap(), aged);
    std::fs::write(&file, b"half a fi").unwrap();
    let (_, sources) = january(&f.calendar()).await;
    assert_eq!(
        status(&sources, SourceId::Bea).state,
        SourceState::Unavailable
    );
}

#[tokio::test]
async fn switched_off_sources_are_not_asked() {
    let f = Fixture::new().await;
    let settings = CalendarSettings {
        public_sources: false,
        ..f.settings()
    };
    let calendar = Calendar::open(&f.dir, &settings).unwrap();
    let (events, sources) = january(&calendar).await;
    assert_eq!(f.requests().await, 0);
    assert!(!f.dir.exists());
    assert_eq!(status(&sources, SourceId::Fed).state, SourceState::Off);
    assert_eq!(status(&sources, SourceId::Bls).state, SourceState::Ok);
    // The lists that come with the server stay.
    assert!(events.iter().any(|e| e.id == "bls:cpi:2027-01-13"));
    assert!(events.iter().any(|e| e.id == "fed:fomc-meeting:2027-01-27"));
}

// ---- Earnings ----

async fn week(calendar: &Calendar, slot: &finnhub::Slot, from: &str) -> finnhub::Earnings {
    let from = day(from);
    let to = from + chrono::Days::new(6);
    calendar.finnhub.earnings(slot, KEY, from, to).await
}

#[tokio::test]
async fn earnings_are_read_and_kept_per_user() {
    let f = Fixture::new().await;
    f.earnings(ResponseTemplate::new(200).set_body_bytes(FINNHUB))
        .await;
    let calendar = f.calendar();
    let (alice, bob) = (Uuid::new_v4(), Uuid::new_v4());
    let slot = calendar.finnhub.slot(alice);
    let found = week(&calendar, &slot, "2027-01-25").await;
    assert_eq!(found.failure, None);
    assert!(found.updated_at.is_some());
    // The repeated row and those without a date or symbol are gone.
    let symbols: Vec<_> = found.items.iter().map(|e| e.symbol.as_str()).collect();
    assert_eq!(symbols, ["AAPL", "GM", "BRK.B", "ODD"]);
    assert_eq!(
        found.items[0],
        Earning {
            symbol: "AAPL".into(),
            date: "2027-01-28".into(),
            session: Some(Session::AfterClose),
            year: Some(2027),
            quarter: Some(1),
            eps_estimate: Some(2.71),
            eps_actual: None,
            revenue_estimate: Some(138_500_000_000.0),
            revenue_actual: None,
        }
    );
    assert_eq!(found.items[1].eps_actual, Some(3.1));
    assert_eq!(found.items[2].session, None);
    let odd = &found.items[3];
    assert_eq!(
        (odd.quarter, odd.year, odd.eps_estimate),
        (None, None, None)
    );

    let requests = f.server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].url.query(),
        Some("from=2027-01-25&to=2027-01-31")
    );

    // A part of the week comes from the cache, another user's request does not.
    let part = calendar
        .finnhub
        .earnings(&slot, KEY, day("2027-01-26"), day("2027-01-26"))
        .await;
    assert_eq!(part.items.len(), 1);
    assert_eq!(f.requests().await, 1);
    week(&calendar, &calendar.finnhub.slot(bob), "2027-01-25").await;
    assert_eq!(f.requests().await, 2);

    // Removing the key drops what it fetched.
    calendar.finnhub.forget(alice);
    week(&calendar, &calendar.finnhub.slot(alice), "2027-01-25").await;
    assert_eq!(f.requests().await, 3);
}

#[tokio::test]
async fn refused_requests_pause_and_keep_what_is_known() {
    let f = Fixture::new().await;
    f.earnings(ResponseTemplate::new(200).set_body_bytes(FINNHUB))
        .await;
    let calendar = f.calendar();
    let slot = calendar.finnhub.slot(Uuid::new_v4());
    week(&calendar, &slot, "2027-01-25").await;
    f.server.reset().await;
    f.earnings(ResponseTemplate::new(429).insert_header("retry-after", "20"))
        .await;
    let other = week(&calendar, &slot, "2027-02-01").await;
    assert_eq!(
        other.failure,
        Some(Failure::RateLimited(Duration::from_secs(20)))
    );
    assert!(other.items.is_empty());
    let other = week(&calendar, &slot, "2027-02-08").await;
    assert!(matches!(other.failure, Some(Failure::RateLimited(t)) if t.as_secs() <= 20));
    assert_eq!(f.requests().await, 1, "asked again during the pause");
    let known = week(&calendar, &slot, "2027-01-25").await;
    assert_eq!((known.failure, known.items.len()), (None, 4));

    for (code, failure) in [
        (401, Failure::Rejected),
        (403, Failure::Rejected),
        (302, Failure::Unavailable),
        (500, Failure::Unavailable),
    ] {
        f.server.reset().await;
        f.earnings(ResponseTemplate::new(code)).await;
        assert_eq!(calendar.finnhub.check(KEY).await, Err(failure), "{code}");
    }
    for body in ["{}", "[]", "nope", r#"{"earningsCalendar":[{"x":1}]}"#] {
        f.server.reset().await;
        f.earnings(ResponseTemplate::new(200).set_body_string(body))
            .await;
        assert_eq!(calendar.finnhub.check(KEY).await, Err(Failure::Unavailable));
    }
    for body in [r#"{"earningsCalendar":[]}"#, r#"{"earningsCalendar":null}"#] {
        f.server.reset().await;
        f.earnings(ResponseTemplate::new(200).set_body_string(body))
            .await;
        assert_eq!(calendar.finnhub.check(KEY).await, Ok(()));
    }
}

#[tokio::test]
async fn one_user_stays_below_finnhubs_limit() {
    let f = Fixture::new().await;
    f.earnings(ResponseTemplate::new(200).set_body_string(r#"{"earningsCalendar":[]}"#))
        .await;
    let calendar = f.calendar();
    let slot = calendar.finnhub.slot(Uuid::new_v4());
    let mut failure = None;
    let mut from = day("2027-01-04");
    for _ in 0..70 {
        let found = calendar.finnhub.earnings(&slot, KEY, from, from).await;
        failure = failure.or(found.failure);
        from = from + chrono::Days::new(7);
    }
    assert!(matches!(failure, Some(Failure::RateLimited(_))));
    assert_eq!(f.requests().await, 45);
}

#[tokio::test]
async fn an_answer_that_may_be_cut_is_asked_for_day_by_day() {
    for (rows, cut) in [(0, false), (3, false), (499, false), (50, true)] {
        assert_eq!(finnhub::may_be_cut(rows), cut, "{rows}");
    }
    for rows in [100, 250, 500, 501, 1500, 4321] {
        assert!(finnhub::may_be_cut(rows), "{rows}");
    }

    let f = Fixture::new().await;
    let rows = |date: &str, n: usize| {
        let rows: Vec<_> = (0..n)
            .map(|i| json!({ "symbol": format!("S{i}"), "date": date }))
            .collect();
        ResponseTemplate::new(200).set_body_json(json!({ "earningsCalendar": rows }))
    };
    for n in 25..=31 {
        let date = format!("2027-01-{n}");
        Mock::given(query_param("from", &date))
            .and(query_param("to", &date))
            .respond_with(rows(&date, 300))
            .mount(&f.server)
            .await;
    }
    // Two of 200 rows are unusable: what was sent counts, not what is left.
    let mut whole: Vec<_> = (0..198)
        .map(|i| json!({ "symbol": format!("S{i}"), "date": "2027-01-31" }))
        .collect();
    whole.extend([json!({}), json!({ "symbol": "X" })]);
    f.earnings(ResponseTemplate::new(200).set_body_json(json!({ "earningsCalendar": whole })))
        .await;
    let calendar = f.calendar();
    let slot = calendar.finnhub.slot(Uuid::new_v4());
    let found = week(&calendar, &slot, "2027-01-25").await;
    assert_eq!(found.items.len(), 7 * 300);
    assert_eq!(f.requests().await, 8);
}

/// Reads the real public sources and prints a month, to compare with their
/// pages after a format change or a yearly renewal of the lists:
///
/// `CALENDAR_FROM=2027-01-01 cargo test -p candela-server --lib live_sources -- --ignored --nocapture`
#[tokio::test]
#[ignore = "network"]
async fn live_sources() {
    let f = Fixture::new().await;
    let settings = CalendarSettings::new(true).unwrap();
    let calendar = Calendar::open(&f.dir, &settings).unwrap();
    let from = std::env::var("CALENDAR_FROM").map_or_else(|_| Utc::now().date_naive(), |d| day(&d));
    let (events, sources) = calendar
        .events(from, from + chrono::Days::new(31), false)
        .await;
    for source in &sources {
        println!("{source:?}");
    }
    for (line, event) in lines(&events).iter().zip(&events) {
        println!("{line} | {:?} | {}", event.source, event.title);
    }
    assert!(sources.iter().all(|s| s.state == SourceState::Ok));
}

/// `candela-market` switches compression on for the whole build.
#[tokio::test]
async fn sources_are_asked_for_plain_answers() {
    let server = MockServer::start().await;
    let settings = CalendarSettings {
        fed_url: Url::parse(&server.uri()).unwrap(),
        ..CalendarSettings::new(true).unwrap()
    };
    let client = http::client(&settings).unwrap();
    http::get(&client, settings.fed_url.clone(), None)
        .await
        .unwrap();
    let requests = server.received_requests().await.unwrap();
    assert!(!requests[0].headers.contains_key("accept-encoding"));
}
