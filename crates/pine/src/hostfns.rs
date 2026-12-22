//! Built-ins that depend on time, timezones, timeframes, sessions or the host
//! (`year()`, `timestamp()`, `time()`, `timeframe.*`, `session.*`,
//! `barstate.*`, `last_bar_index`, `chart.*`, `syminfo.*` extras, `log.*`,
//! `runtime.error()`, `str.format_time()`, `str.match()`).
//!
//! Pure functions (`fn(&[Value]) -> Result<Value, String>`) take an explicit
//! timezone argument whose registry default is `syminfo.timezone`, so they
//! fold at compile time when every argument is constant. Functions and
//! variables that need the current bar, the previous bar or the host are
//! [`ExtSpec`]s evaluated by [`eval`] with a [`SpecCtx`].
//!
//! Timezones follow the Pine reference: an IANA name (`"America/New_York"`)
//! or a UTC offset (`"UTC"`, `"GMT+3"`, `"UTC-05:30"`).

use std::sync::Arc;

use candela_model::{Bar, Session};
use chrono::{
    DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Offset, TimeZone, Timelike,
};

use crate::output::{ChartContext, HostContext, LogEvent, LogLevel};
use crate::types::Value;
use crate::{Span, stdlib};

type R = Result<Value, String>;

const MINUTE_MS: i64 = 60_000;
const DAY_MS: i64 = 86_400_000;
/// Seconds in a month for `timeframe.in_seconds` (30.4167 days, as in the Pine reference).
const MONTH_SECS: i64 = 2_628_003;

// ---------- small value helpers ----------

fn arg(a: &[Value], i: usize) -> &Value {
    a.get(i).unwrap_or(&Value::Na)
}

fn int(v: &Value) -> Option<i64> {
    match v {
        Value::Int(i) => Some(*i),
        Value::Float(f) if f.is_finite() => Some(*f as i64),
        _ => None,
    }
}

fn text(v: &Value) -> Option<&str> {
    match v {
        Value::Str(s) => Some(s),
        _ => None,
    }
}

// ---------- timezones ----------

/// A parsed Pine timezone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Tz {
    /// A fixed offset from UTC in seconds.
    Fixed(i32),
    /// An IANA zone.
    Named(chrono_tz::Tz),
}

impl Tz {
    /// Parses `"UTC"`, `"GMT+3"`, `"UTC-05:30"`, `"GMT+0530"` or an IANA name.
    pub(crate) fn parse(s: &str) -> Option<Tz> {
        let s = s.trim();
        if s.is_empty() {
            return Some(Tz::Fixed(0));
        }
        for prefix in ["UTC", "GMT"] {
            if let Some(rest) = s.strip_prefix(prefix) {
                if rest.is_empty() {
                    return Some(Tz::Fixed(0));
                }
                return parse_offset(rest).map(Tz::Fixed);
            }
        }
        s.parse::<chrono_tz::Tz>().ok().map(Tz::Named)
    }

    /// The timezone of `s`, or UTC when `s` is not a valid timezone.
    pub(crate) fn or_utc(s: &str) -> Tz {
        Tz::parse(s).unwrap_or(Tz::Fixed(0))
    }

    /// Offset from UTC in milliseconds at the instant `t`.
    pub(crate) fn offset_ms(self, t: i64) -> i64 {
        match self {
            Tz::Fixed(secs) => i64::from(secs) * 1000,
            Tz::Named(tz) => {
                let utc = DateTime::from_timestamp_millis(t).unwrap_or_default();
                i64::from(
                    tz.offset_from_utc_datetime(&utc.naive_utc())
                        .fix()
                        .local_minus_utc(),
                ) * 1000
            }
        }
    }

    /// Local wall time of the UTC instant `t`.
    pub(crate) fn local(self, t: i64) -> NaiveDateTime {
        DateTime::from_timestamp_millis(t.saturating_add(self.offset_ms(t)))
            .unwrap_or_default()
            .naive_utc()
    }

    /// The UTC instant of a local wall time. Ambiguous times take the earlier
    /// instant; times in a DST gap move forward to the first valid time.
    pub(crate) fn to_utc(self, local: NaiveDateTime) -> i64 {
        match self {
            Tz::Fixed(secs) => local.and_utc().timestamp_millis() - i64::from(secs) * 1000,
            Tz::Named(tz) => {
                let mut probe = local;
                for _ in 0..=8 {
                    if let Some(dt) = tz.from_local_datetime(&probe).earliest() {
                        return dt.timestamp_millis();
                    }
                    probe += Duration::minutes(15);
                }
                local.and_utc().timestamp_millis()
            }
        }
    }
}

/// `+3`, `-5`, `+05:30`, `+0530` → seconds.
fn parse_offset(s: &str) -> Option<i32> {
    let (sign, rest) = match s.as_bytes().first()? {
        b'+' => (1, &s[1..]),
        b'-' => (-1, &s[1..]),
        _ => return None,
    };
    let digits: String = rest.chars().filter(char::is_ascii_digit).collect();
    if digits.is_empty()
        || digits.len() > 4
        || rest.chars().any(|c| !c.is_ascii_digit() && c != ':')
    {
        return None;
    }
    let (h, m) = if rest.contains(':') {
        let (h, m) = rest.split_once(':')?;
        (h.parse::<i32>().ok()?, m.parse::<i32>().ok()?)
    } else if digits.len() > 2 {
        let split = digits.len() - 2;
        (
            digits[..split].parse::<i32>().ok()?,
            digits[split..].parse::<i32>().ok()?,
        )
    } else {
        (digits.parse::<i32>().ok()?, 0)
    };
    if h > 14 || m > 59 {
        return None;
    }
    Some(sign * (h * 3600 + m * 60))
}

// ---------- calendar parts ----------

/// A calendar field of a time (`year`, `month`, …).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Year,
    Month,
    WeekOfYear,
    DayOfMonth,
    DayOfWeek,
    Hour,
    Minute,
    Second,
}

/// The field `p` of the UTC instant `t` in timezone `tz`.
pub(crate) fn part(p: Part, t: i64, tz: Tz) -> i64 {
    let d = tz.local(t);
    i64::from(match p {
        Part::Year => d.year(),
        Part::Month => d.month() as i32,
        Part::WeekOfYear => d.iso_week().week() as i32,
        Part::DayOfMonth => d.day() as i32,
        Part::DayOfWeek => d.weekday().num_days_from_sunday() as i32 + 1,
        Part::Hour => d.hour() as i32,
        Part::Minute => d.minute() as i32,
        Part::Second => d.second() as i32,
    })
}

fn part_fn(a: &[Value], p: Part) -> R {
    let Some(t) = int(arg(a, 0)) else {
        return Ok(Value::Na);
    };
    let tz = Tz::or_utc(text(arg(a, 1)).unwrap_or(""));
    Ok(Value::Int(part(p, t, tz)))
}

/// `year(time, timezone)`.
pub(crate) fn year(a: &[Value]) -> R {
    part_fn(a, Part::Year)
}
/// `month(time, timezone)`.
pub(crate) fn month(a: &[Value]) -> R {
    part_fn(a, Part::Month)
}
/// `weekofyear(time, timezone)`.
pub(crate) fn weekofyear(a: &[Value]) -> R {
    part_fn(a, Part::WeekOfYear)
}
/// `dayofmonth(time, timezone)`.
pub(crate) fn dayofmonth(a: &[Value]) -> R {
    part_fn(a, Part::DayOfMonth)
}
/// `dayofweek(time, timezone)`: Sunday = 1 … Saturday = 7.
pub(crate) fn dayofweek(a: &[Value]) -> R {
    part_fn(a, Part::DayOfWeek)
}
/// `hour(time, timezone)`.
pub(crate) fn hour(a: &[Value]) -> R {
    part_fn(a, Part::Hour)
}
/// `minute(time, timezone)`.
pub(crate) fn minute(a: &[Value]) -> R {
    part_fn(a, Part::Minute)
}
/// `second(time, timezone)`.
pub(crate) fn second(a: &[Value]) -> R {
    part_fn(a, Part::Second)
}

// ---------- timestamp ----------

/// Builds a local date-time from fields that may overflow (month 13 is
/// January of the next year, day 0 the last day of the previous month).
fn local_from_fields(y: i64, mo: i64, d: i64, h: i64, mi: i64, s: i64) -> Option<NaiveDateTime> {
    let months = y.checked_mul(12)?.checked_add(mo - 1)?;
    let year = i32::try_from(months.div_euclid(12)).ok()?;
    let month = u32::try_from(months.rem_euclid(12) + 1).ok()?;
    let first = NaiveDate::from_ymd_opt(year, month, 1)?.and_time(NaiveTime::MIN);
    let secs = (d - 1)
        .checked_mul(86_400)?
        .checked_add(h.checked_mul(3600)?)?
        .checked_add(mi.checked_mul(60)?)?
        .checked_add(s)?;
    first.checked_add_signed(Duration::try_seconds(secs)?)
}

fn timestamp_fields(a: &[Value], tz: Tz) -> R {
    let mut f = [0i64; 6];
    for (i, slot) in f.iter_mut().enumerate() {
        match a.get(i) {
            Some(v) => match int(v) {
                Some(x) => *slot = x,
                None => return Ok(Value::Na),
            },
            None if i < 3 => return Ok(Value::Na),
            None => {}
        }
    }
    Ok(local_from_fields(f[0], f[1], f[2], f[3], f[4], f[5])
        .map_or(Value::Na, |l| Value::Int(tz.to_utc(l))))
}

/// `timestamp(year, month, day, hour, minute, second)` in the exchange
/// timezone (passed as a hidden last argument).
pub(crate) fn timestamp_exchange(a: &[Value]) -> R {
    let tz = Tz::or_utc(text(arg(a, 6)).unwrap_or(""));
    timestamp_fields(&a[..a.len().min(6)], tz)
}

/// `timestamp(timezone, year, month, day, hour, minute, second)`.
pub(crate) fn timestamp_tz(a: &[Value]) -> R {
    let Some(tz) = text(arg(a, 0)).and_then(Tz::parse) else {
        return Err(format!(
            "invalid timezone '{}'",
            text(arg(a, 0)).unwrap_or("na")
        ));
    };
    timestamp_fields(a.get(1..).unwrap_or(&[]), tz)
}

/// `timestamp(dateString)`: ISO 8601 (`2020-02-20`, `2020-02-20T15:30:00+02:00`)
/// or RFC 2822-like (`20 Feb 2020 15:30 +0200`, `Feb 01 2020 22:10:05`).
/// Without an offset the time is UTC.
pub(crate) fn timestamp_str(a: &[Value]) -> R {
    let Some(s) = text(arg(a, 0)) else {
        return Ok(Value::Na);
    };
    parse_date_string(s)
        .map(Value::Int)
        .ok_or_else(|| format!("cannot parse the date string \"{s}\""))
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

fn parse_date_string(s: &str) -> Option<i64> {
    let s = s.trim();
    // ISO 8601.
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.timestamp_millis());
    }
    if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Some(d.and_time(NaiveTime::MIN).and_utc().timestamp_millis());
    }
    for f in [
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(d) = NaiveDateTime::parse_from_str(s, f) {
            return Some(d.and_utc().timestamp_millis());
        }
    }
    // The same with an offset or zone after a space.
    if let Some((date_time, zone)) = s.rsplit_once(' ')
        && s.starts_with(|c: char| c.is_ascii_digit())
        && date_time.contains('-')
    {
        let z = zone.to_ascii_lowercase();
        let off = match z.as_str() {
            "z" | "gmt" | "utc" => Some(0),
            _ => parse_offset(z.trim_start_matches("gmt").trim_start_matches("utc")),
        };
        if let Some(off) = off {
            return parse_date_string(date_time).map(|t| t - i64::from(off) * 1000);
        }
    }
    // Word form: day, month name, year, optional time and offset, any order of
    // day/month name ("20 Feb 2020" or "Feb 20 2020"), optional weekday.
    let words: Vec<&str> = s
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
        .collect();
    let (mut day, mut mon, mut year) = (None, None, None);
    let (mut h, mut mi, mut sec, mut off) = (0u32, 0u32, 0u32, 0i32);
    for w in words {
        let lw = w.to_ascii_lowercase();
        if let Some(m) = MONTHS.iter().position(|m| lw.starts_with(m)) {
            mon = Some(m as u32 + 1);
        } else if w.contains(':') {
            let mut it = w.split(':').map(|p| p.parse::<u32>().ok());
            h = it.next()??;
            mi = it.next().flatten().unwrap_or(0);
            sec = it.next().flatten().unwrap_or(0);
        } else if w.starts_with('+') || w.starts_with('-') {
            off = parse_offset(w)?;
        } else if lw == "gmt" || lw == "utc" || lw == "z" {
        } else if lw.starts_with("gmt") || lw.starts_with("utc") {
            off = parse_offset(&w[3..])?;
        } else if let Ok(n) = w.parse::<i32>() {
            if w.len() == 4 {
                year = Some(n);
            } else if day.is_none() {
                day = Some(n as u32);
            } else {
                year = Some(n);
            }
        } else if w.chars().all(char::is_alphabetic) {
            // weekday name
        } else {
            return None;
        }
    }
    let date = NaiveDate::from_ymd_opt(year?, mon?, day?)?;
    let local = date.and_hms_opt(h, mi, sec)?;
    Some(local.and_utc().timestamp_millis() - i64::from(off) * 1000)
}

// ---------- timeframes ----------

/// A parsed timeframe string (`"1S"`, `"15"`, `"60"`, `"D"`, `"3D"`, `"W"`, `"M"`, `"1T"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tf {
    pub mult: i64,
    pub unit: char,
}

impl Tf {
    /// Parses a timeframe; `""` is `None` (the caller substitutes the chart's).
    pub(crate) fn parse(s: &str) -> Option<Tf> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        let digits: String = s.chars().take_while(char::is_ascii_digit).collect();
        let rest = &s[digits.len()..];
        let mult = if digits.is_empty() {
            1
        } else {
            digits.parse::<i64>().ok()?
        };
        if mult <= 0 {
            return None;
        }
        let unit = match rest {
            "" => 'm',
            "S" | "s" => 'S',
            "D" | "d" => 'D',
            "W" | "w" => 'W',
            "M" => 'M',
            "T" => 'T',
            "H" | "h" => {
                return Some(Tf {
                    mult: mult * 60,
                    unit: 'm',
                });
            }
            _ => return None,
        };
        Some(Tf { mult, unit })
    }

    /// Length in seconds (months: 2 628 003 s; ticks: 0).
    pub(crate) fn seconds(self) -> i64 {
        self.mult
            * match self.unit {
                'S' => 1,
                'm' => 60,
                'D' => 86_400,
                'W' => 604_800,
                'M' => MONTH_SECS,
                _ => 0,
            }
    }

    /// Pine v6 notation: minutes without a unit, other units with their
    /// multiplier (`"1D"`, `"1W"`, `"3M"`).
    pub(crate) fn period(self) -> String {
        match self.unit {
            'm' => self.mult.to_string(),
            u => format!("{}{u}", self.mult),
        }
    }

    /// Start of the bar of this timeframe that contains `t` (aligned in `tz`).
    /// Days start at local midnight, weeks on Monday, months on the 1st.
    pub(crate) fn bar_start(self, t: i64, tz: Tz) -> i64 {
        match self.unit {
            'S' | 'm' | 'T' => {
                let len = (self.seconds() * 1000).max(1);
                if len < DAY_MS && DAY_MS % len == 0 {
                    // Intraday bars align on local midnight.
                    let off = tz.offset_ms(t);
                    (t + off).div_euclid(len) * len - off
                } else {
                    t.div_euclid(len) * len
                }
            }
            'D' => {
                let d = tz.local(t).date();
                let days = i64::from(d.num_days_from_ce());
                let start = days - days.rem_euclid(self.mult);
                let date = NaiveDate::from_num_days_from_ce_opt(start as i32).unwrap_or(d);
                tz.to_utc(date.and_time(NaiveTime::MIN))
            }
            'W' => {
                let d = tz.local(t).date();
                let monday = d - Duration::days(i64::from(d.weekday().num_days_from_monday()));
                let weeks = i64::from(monday.num_days_from_ce()) / 7;
                let start = monday - Duration::days(7 * weeks.rem_euclid(self.mult));
                tz.to_utc(start.and_time(NaiveTime::MIN))
            }
            _ => {
                let d = tz.local(t).date();
                let months = i64::from(d.year()) * 12 + i64::from(d.month0());
                let start = months - months.rem_euclid(self.mult);
                let date = NaiveDate::from_ymd_opt(
                    start.div_euclid(12) as i32,
                    start.rem_euclid(12) as u32 + 1,
                    1,
                )
                .unwrap_or(d);
                tz.to_utc(date.and_time(NaiveTime::MIN))
            }
        }
    }

    /// Start of the next bar after the one starting at `start`.
    pub(crate) fn next_start(self, start: i64, tz: Tz) -> i64 {
        match self.unit {
            'D' => add_local_days(start, self.mult, tz),
            'W' => add_local_days(start, 7 * self.mult, tz),
            'M' => {
                let d = tz.local(start);
                local_from_fields(
                    i64::from(d.year()),
                    i64::from(d.month()) + self.mult,
                    1,
                    0,
                    0,
                    0,
                )
                .map_or(start + self.seconds() * 1000, |l| tz.to_utc(l))
            }
            _ => start + (self.seconds() * 1000).max(1),
        }
    }
}

fn add_local_days(t: i64, days: i64, tz: Tz) -> i64 {
    let l = tz.local(t) + Duration::days(days);
    tz.to_utc(l)
}

/// The chart timeframe of the host (`"D"` when it cannot be parsed).
pub(crate) fn chart_tf(host: &HostContext) -> Tf {
    Tf::parse(&host.timeframe).unwrap_or(Tf { mult: 1, unit: 'D' })
}

/// `timeframe.period` in v6 notation (`"1D"`, not `"D"`).
pub(crate) fn period(host: &HostContext) -> String {
    match Tf::parse(&host.timeframe) {
        Some(tf) => tf.period(),
        None => host.timeframe.clone(),
    }
}

/// `timeframe.in_seconds(timeframe)`.
pub(crate) fn tf_in_seconds(a: &[Value]) -> R {
    let Some(s) = text(arg(a, 0)) else {
        return Ok(Value::Na);
    };
    match Tf::parse(s) {
        Some(tf) => Ok(Value::Int(tf.seconds())),
        None => Err(format!("invalid timeframe \"{s}\"")),
    }
}

/// `timeframe.from_seconds(seconds)`: the smallest timeframe at least as
/// long, in the largest unit that fits (`60` → `"1"`, `86400` → `"1D"`).
pub(crate) fn tf_from_seconds(a: &[Value]) -> R {
    let Some(s) = int(arg(a, 0)) else {
        return Ok(Value::Na);
    };
    let s = s.max(1);
    let ceil = |n: i64, d: i64| (n + d - 1) / d;
    let tf = if s < 60 {
        format!("{s}S")
    } else if s < 86_400 {
        ceil(s, 60).to_string()
    } else if s < 604_800 {
        format!("{}D", ceil(s, 86_400))
    } else if s < MONTH_SECS {
        format!("{}W", ceil(s, 604_800))
    } else {
        format!("{}M", ceil(s, MONTH_SECS).min(12))
    };
    Ok(Value::str(&tf))
}

// ---------- formatting ----------

const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAY_NAMES: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// Formats `t` with a Java-style date pattern (`yyyy-MM-dd HH:mm:ss`, `MMM`,
/// `EEE`, `a`, `Z`, `'quoted'` text), as `str.format_time` and `str.format`
/// `{0,date,...}` do.
pub(crate) fn format_time(t: i64, pattern: &str, tz: Tz) -> String {
    let d = tz.local(t);
    let ms = t.rem_euclid(1000);
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            // Quoted text; '' is a single quote.
            let mut j = i + 1;
            if chars.get(j) == Some(&'\'') {
                out.push('\'');
                i += 2;
                continue;
            }
            while j < chars.len() && chars[j] != '\'' {
                out.push(chars[j]);
                j += 1;
            }
            i = j + 1;
            continue;
        }
        if !c.is_ascii_alphabetic() {
            out.push(c);
            i += 1;
            continue;
        }
        let mut n = 1;
        while chars.get(i + n) == Some(&c) {
            n += 1;
        }
        let pad = |v: i64, w: usize| format!("{v:0w$}");
        let field = match c {
            'y' => {
                if n == 2 {
                    pad(i64::from(d.year()).rem_euclid(100), 2)
                } else {
                    pad(i64::from(d.year()), n)
                }
            }
            'M' => match n {
                1 | 2 => pad(i64::from(d.month()), n),
                3 => MONTH_NAMES[d.month0() as usize][..3].to_owned(),
                _ => MONTH_NAMES[d.month0() as usize].to_owned(),
            },
            'd' => pad(i64::from(d.day()), n),
            'D' => pad(i64::from(d.ordinal()), n),
            'w' => pad(i64::from(d.iso_week().week()), n),
            'E' => {
                let name = DAY_NAMES[d.weekday().num_days_from_sunday() as usize];
                if n >= 4 {
                    name.to_owned()
                } else {
                    name[..3].to_owned()
                }
            }
            'u' => pad(i64::from(d.weekday().number_from_monday()), n),
            'H' => pad(i64::from(d.hour()), n),
            'k' => pad(i64::from(if d.hour() == 0 { 24 } else { d.hour() }), n),
            'h' => pad(i64::from((d.hour() + 11) % 12 + 1), n),
            'K' => pad(i64::from(d.hour() % 12), n),
            'm' => pad(i64::from(d.minute()), n),
            's' => pad(i64::from(d.second()), n),
            'S' => pad(ms, 3)[..n.min(3)].to_owned(),
            'a' => (if d.hour() < 12 { "AM" } else { "PM" }).to_owned(),
            'Z' | 'X' | 'x' => {
                let off = tz.offset_ms(t) / MINUTE_MS;
                let sign = if off < 0 { '-' } else { '+' };
                let (h, m) = (off.abs() / 60, off.abs() % 60);
                if c == 'X' && off == 0 {
                    "Z".to_owned()
                } else if n >= 3 || c == 'X' && n == 3 {
                    format!("{sign}{h:02}:{m:02}")
                } else {
                    format!("{sign}{h:02}{m:02}")
                }
            }
            'z' => {
                let off = tz.offset_ms(t) / MINUTE_MS;
                let sign = if off < 0 { '-' } else { '+' };
                format!("GMT{sign}{}:{:02}", off.abs() / 60, off.abs() % 60)
            }
            other => std::iter::repeat_n(other, n).collect(),
        };
        out.push_str(&field);
        i += n;
    }
    out
}

/// `str.format_time(time, format, timezone)`.
pub(crate) fn str_format_time(a: &[Value]) -> R {
    let Some(t) = int(arg(a, 0)) else {
        return Ok(Value::Na);
    };
    let pattern = text(arg(a, 1)).unwrap_or("yyyy-MM-dd'T'HH:mm:ssZ");
    let tz = Tz::or_utc(text(arg(a, 2)).unwrap_or(""));
    Ok(Value::str(&format_time(t, pattern, tz)))
}

/// `str.match(source, regex)`: the first match, or `""`.
pub(crate) fn str_match(a: &[Value]) -> R {
    let (Some(src), Some(re)) = (text(arg(a, 0)), text(arg(a, 1))) else {
        return Ok(Value::Na);
    };
    let re = regex::Regex::new(re).map_err(|e| format!("invalid regular expression: {e}"))?;
    Ok(Value::str(re.find(src).map_or("", |m| m.as_str())))
}

/// `str.format`: `{0}`, `{0,number,#.##}`, `{0,number,integer|percent|currency}`,
/// `{0,date,yyyy-MM-dd}`, `{0,time,HH:mm}` (dates in UTC) and `'{'` quoting.
pub(crate) fn str_format(a: &[Value]) -> R {
    let Some(fmt) = text(arg(a, 0)) else {
        return Ok(Value::Na);
    };
    let chars: Vec<char> = fmt.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\'' => {
                // MessageFormat quoting: '' is a quote, '...' is literal text.
                if chars.get(i + 1) == Some(&'\'') {
                    out.push('\'');
                    i += 2;
                    continue;
                }
                let end = chars[i + 1..].iter().position(|&c| c == '\'');
                match end {
                    Some(e) => {
                        out.extend(&chars[i + 1..i + 1 + e]);
                        i += e + 2;
                    }
                    None => {
                        out.push('\'');
                        i += 1;
                    }
                }
            }
            '{' => {
                let Some(close) = chars[i..].iter().position(|&c| c == '}') else {
                    out.extend(&chars[i..]);
                    break;
                };
                let spec: String = chars[i + 1..i + close].iter().collect();
                let mut parts = spec.splitn(3, ',');
                let idx = parts.next().and_then(|x| x.trim().parse::<usize>().ok());
                let kind = parts.next().map(str::trim);
                let style = parts.next().map(str::trim);
                match idx.and_then(|x| a.get(x + 1)) {
                    Some(v) => out.push_str(&format_arg(v, kind, style)),
                    None => out.extend(&chars[i..=i + close]),
                }
                i += close + 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    Ok(Value::str(&out))
}

fn format_arg(v: &Value, kind: Option<&str>, style: Option<&str>) -> String {
    let num = || v.f64();
    match kind {
        Some("number") if matches!(v, Value::Int(_) | Value::Float(_) | Value::Na) => {
            let x = num();
            if x.is_nan() {
                return "NaN".to_owned();
            }
            match style {
                Some("integer") => group(&format!("{}", x.round() as i64)),
                Some("percent") => format!("{}%", group(&stdlib::fmt_pattern(x * 100.0, "#"))),
                Some("currency") => {
                    let s = stdlib::fmt_pattern(x.abs(), "0.00");
                    format!("{}${}", if x < 0.0 { "-" } else { "" }, group(&s))
                }
                Some(p) => stdlib::fmt_pattern(x, p),
                None => group(&stdlib::fmt_pattern(x, "#.###")),
            }
        }
        Some("date") | Some("time") => match int(v) {
            Some(t) => {
                let pat = match (kind, style) {
                    (_, Some("short")) if kind == Some("date") => "M/d/yy",
                    (_, Some("medium") | None) if kind == Some("date") => "MMM d, yyyy",
                    (_, Some("long")) if kind == Some("date") => "MMMM d, yyyy",
                    (_, Some("full")) if kind == Some("date") => "EEEE, MMMM d, yyyy",
                    (_, Some("short")) => "h:mm a",
                    (_, Some("medium") | None) => "h:mm:ss a",
                    (_, Some("long" | "full")) => "h:mm:ss a z",
                    (_, Some(p)) => p,
                };
                format_time(t, pat, Tz::Fixed(0))
            }
            None => "NaN".to_owned(),
        },
        _ => stdlib::to_string(v),
    }
}

/// Inserts thousands separators into the integer part of a formatted number.
fn group(s: &str) -> String {
    let (sign, rest) = match s.strip_prefix('-') {
        Some(r) => ("-", r),
        None => ("", s),
    };
    let (int_part, frac) = match rest.find('.') {
        Some(p) => (&rest[..p], &rest[p..]),
        None => (rest, ""),
    };
    if !int_part.bytes().all(|b| b.is_ascii_digit()) {
        return s.to_owned();
    }
    let mut out = String::new();
    for (i, c) in int_part.chars().enumerate() {
        if i > 0 && (int_part.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    format!("{sign}{out}{frac}")
}

// ---------- host-dependent built-ins ----------

/// Built-ins evaluated against the current bar and the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExtSpec {
    LastBarIndex,
    LastBarTime,
    TimeClose,
    TimeTradingDay,
    TimeNow,
    IsLast,
    IsHistory,
    IsRealtime,
    IsNew,
    IsLastConfirmedHistory,
    /// A calendar field of the bar's open time in the exchange timezone.
    BarPart(Part),
    /// `timeframe.main_period`.
    MainPeriod,
    SessionIsMarket,
    SessionIsFirstBar,
    SessionIsLastBar,
    SymRoot,
    SymMinMove,
    SymPriceScale,
    SymMainTickerId,
    SymMinContract,
    SymVolumeType,
    ChartBg,
    ChartFg,
    ChartLeftTime,
    ChartRightTime,
    /// `time(timeframe, session, timezone, bars_back)` / `time_close(...)`.
    TimeFn {
        close: bool,
    },
    /// `timeframe.change(timeframe)`.
    TfChange,
    /// `runtime.error(message)`.
    RuntimeError,
    /// `log.info/warning/error(formatString, args...)`.
    Log(LogLevel),
}

/// What [`eval`] can see.
pub(crate) struct SpecCtx<'a> {
    pub host: &'a HostContext,
    pub chart: &'a ChartContext,
    pub bar: &'a Bar,
    /// The previous confirmed bar.
    pub prev: Option<&'a Bar>,
    pub bar_index: i64,
    pub confirmed: bool,
    /// First update of this bar (always `true` on history).
    pub is_new: bool,
    /// A realtime update: an unconfirmed one, or any update of a bar at or
    /// after the start of realtime ([`crate::Runtime::mark_realtime`]).
    pub realtime: bool,
    /// The implicit closing update of the bar that was the last one when it
    /// closed (a newer bar arrived before its final update).
    pub closing_last: bool,
    pub logs: &'a mut Vec<LogEvent>,
    pub span: Span,
}

impl SpecCtx<'_> {
    fn tz(&self) -> Tz {
        Tz::or_utc(&self.host.syminfo.timezone)
    }

    /// `last_bar_index`: the host's value, never below the current bar. On
    /// the implicit closing update of a bar, that bar (it was the last one
    /// when it closed).
    fn last_index(&self) -> i64 {
        if self.closing_last {
            return self.bar_index;
        }
        self.chart.last_bar_index.unwrap_or(-1).max(self.bar_index)
    }

    pub(crate) fn is_realtime(&self) -> bool {
        self.realtime || (self.chart.last_bar_realtime && self.bar_index >= self.last_index())
    }

    fn session(&self) -> Option<Session> {
        self.host.syminfo.session.parse::<Session>().ok()
    }

    fn in_session(&self, t: i64) -> bool {
        match (self.session(), self.host.syminfo.timezone.parse()) {
            (Some(s), Ok(tz)) => s.contains(tz, t),
            _ => true,
        }
    }

    fn time_close(&self) -> i64 {
        let tf = chart_tf(self.host);
        let tz = self.tz();
        match tf.unit {
            'D' | 'W' | 'M' => tf.next_start(tf.bar_start(self.bar.time, tz), tz),
            _ => tf.next_start(self.bar.time, tz),
        }
    }

    fn trading_day(&self, t: i64) -> NaiveDate {
        self.tz().local(t).date()
    }
}

/// Evaluates an [`ExtSpec`]. `Err` is a runtime error with that message.
pub(crate) fn eval(kind: ExtSpec, a: &[Value], cx: &mut SpecCtx) -> R {
    use ExtSpec as E;
    let host = cx.host;
    let si = &host.syminfo;
    let b = Value::Bool;
    Ok(match kind {
        E::LastBarIndex => Value::Int(cx.last_index()),
        E::LastBarTime => Value::Int(if cx.closing_last {
            cx.bar.time
        } else {
            cx.chart
                .last_bar_time
                .unwrap_or(cx.bar.time)
                .max(cx.bar.time)
        }),
        E::TimeClose => Value::Int(cx.time_close()),
        E::TimeTradingDay => {
            let d = cx.trading_day(cx.bar.time);
            Value::Int(d.and_time(NaiveTime::MIN).and_utc().timestamp_millis())
        }
        E::TimeNow => Value::Int(cx.chart.now.unwrap_or(cx.bar.time)),
        E::IsLast => b(cx.bar_index >= cx.last_index()),
        E::IsHistory => b(!cx.is_realtime()),
        E::IsRealtime => b(cx.is_realtime()),
        E::IsNew => b(cx.is_new),
        E::IsLastConfirmedHistory => {
            let last = cx.last_index();
            let target = if cx.chart.last_bar_realtime {
                last - 1
            } else {
                last
            };
            b(cx.confirmed && !cx.is_realtime() && cx.bar_index == target)
        }
        E::BarPart(p) => Value::Int(part(p, cx.bar.time, cx.tz())),
        E::MainPeriod => Value::str(&period(host)),
        E::SessionIsMarket => b(cx.in_session(cx.bar.time)),
        E::SessionIsFirstBar => {
            let day = cx.trading_day(cx.bar.time);
            b(cx.in_session(cx.bar.time)
                && cx
                    .prev
                    .is_none_or(|p| cx.trading_day(p.time) != day || !cx.in_session(p.time)))
        }
        E::SessionIsLastBar => {
            let close = cx.time_close();
            b(cx.in_session(cx.bar.time)
                && (!cx.in_session(close) || cx.trading_day(close) != cx.trading_day(cx.bar.time)))
        }
        E::SymRoot => Value::str(&si.ticker),
        E::SymMinMove => Value::Int(1),
        E::SymPriceScale => {
            if si.mintick > 0.0 {
                Value::Int((1.0 / si.mintick).round() as i64)
            } else {
                Value::Na
            }
        }
        E::SymMainTickerId => {
            if si.prefix.is_empty() {
                Value::str(&si.ticker)
            } else {
                Value::str(&format!("{}:{}", si.prefix, si.ticker))
            }
        }
        E::SymMinContract => Value::Float(match si.kind.as_str() {
            "stock" | "fund" | "dr" | "index" | "futures" => 1.0,
            _ => 1e-8,
        }),
        E::SymVolumeType => Value::str(match si.kind.as_str() {
            "forex" | "cfd" => "tick",
            _ => "base",
        }),
        E::ChartBg => Value::Color(cx.chart.bg_color.unwrap_or(0x1316_1BFF)),
        E::ChartFg => Value::Color(cx.chart.fg_color.unwrap_or(0xD1D4_DCFF)),
        E::ChartLeftTime => Value::Int(cx.chart.visible_from.unwrap_or(0)),
        E::ChartRightTime => Value::Int(
            cx.chart
                .visible_to
                .unwrap_or_else(|| cx.chart.last_bar_time.unwrap_or(cx.bar.time)),
        ),
        E::TimeFn { close } => time_fn(a, cx, close)?,
        E::TfChange => {
            let tz = cx.tz();
            let tf = match text(arg(a, 0)) {
                Some(s) if !s.trim().is_empty() => {
                    Tf::parse(s).ok_or_else(|| format!("invalid timeframe \"{s}\""))?
                }
                _ => chart_tf(host),
            };
            b(cx.prev
                .is_none_or(|p| tf.bar_start(p.time, tz) != tf.bar_start(cx.bar.time, tz)))
        }
        E::RuntimeError => {
            return Err(text(arg(a, 0)).unwrap_or("runtime error").to_owned());
        }
        E::Log(level) => {
            let message = match str_format(a)? {
                Value::Str(s) => s.to_string(),
                _ => String::new(),
            };
            cx.logs.push(LogEvent {
                level,
                message,
                bar_index: cx.bar_index,
                time: cx.bar.time,
                confirmed: cx.confirmed,
                span: cx.span,
            });
            Value::Void
        }
    })
}

/// `time()` / `time_close()`: arguments are (timeframe, session, timezone, bars_back).
fn time_fn(a: &[Value], cx: &SpecCtx, close: bool) -> R {
    let tf_s = text(arg(a, 0)).unwrap_or("");
    let tf = if tf_s.trim().is_empty() {
        chart_tf(cx.host)
    } else {
        Tf::parse(tf_s).ok_or_else(|| format!("invalid timeframe \"{tf_s}\""))?
    };
    let tz_s = text(arg(a, 2)).unwrap_or("");
    let tz = if tz_s.is_empty() {
        cx.tz()
    } else {
        Tz::parse(tz_s).ok_or_else(|| format!("invalid timezone \"{tz_s}\""))?
    };
    let bars_back = int(arg(a, 3)).unwrap_or(0);
    let chart = chart_tf(cx.host);
    // The chart bar `bars_back` bars away (negative = future, extrapolated).
    let mut t = cx.bar.time;
    if bars_back != 0 {
        let step = chart.seconds().max(1) * 1000;
        t -= bars_back * step;
    }
    // Session filter: on the chart bar's open time.
    if let Some(sess) = text(arg(a, 1)).filter(|s| !s.trim().is_empty()) {
        let parsed: Session = sess
            .parse()
            .map_err(|_| format!("invalid session \"{sess}\""))?;
        let tz_model: Option<candela_model::Timezone> = match tz {
            Tz::Named(z) => z.name().parse().ok(),
            Tz::Fixed(0) => Some(candela_model::Timezone::UTC),
            Tz::Fixed(_) => None,
        };
        let inside = match tz_model {
            Some(z) => parsed.contains(z, t),
            None => {
                // Fixed offsets: check the local minute against the windows.
                let l = tz.local(t);
                let m = (l.hour() * 60 + l.minute()) as u16;
                let day = l.weekday().num_days_from_sunday() as u8 + 1;
                parsed.windows().iter().any(|w| {
                    let (s, e) = (w.start_minute(), w.end_minute());
                    w.trades_on(day)
                        && (s == e || (s < e && m >= s && m < e) || (s > e && (m >= s || m < e)))
                })
            }
        };
        if !inside {
            return Ok(Value::Na);
        }
    }
    let start = if tf == chart { t } else { tf.bar_start(t, tz) };
    Ok(Value::Int(if close {
        tf.next_start(start, tz)
    } else {
        start
    }))
}

/// `Arc<str>` helper for tests.
#[allow(dead_code)]
fn s(x: &str) -> Value {
    Value::Str(Arc::from(x))
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 1_700_000_000_000; // 2023-11-14T22:13:20Z, a Tuesday

    #[test]
    fn timezones() {
        assert_eq!(Tz::parse("UTC"), Some(Tz::Fixed(0)));
        assert_eq!(Tz::parse("GMT+3"), Some(Tz::Fixed(3 * 3600)));
        assert_eq!(Tz::parse("UTC-05:30"), Some(Tz::Fixed(-(5 * 3600 + 1800))));
        assert_eq!(Tz::parse("GMT+0530"), Some(Tz::Fixed(5 * 3600 + 1800)));
        assert!(matches!(Tz::parse("America/New_York"), Some(Tz::Named(_))));
        assert_eq!(Tz::parse("Mars/Base"), None);
        let ny = Tz::or_utc("America/New_York");
        assert_eq!(ny.offset_ms(T), -5 * 3_600_000);
    }

    #[test]
    fn calendar_parts() {
        let utc = Tz::Fixed(0);
        assert_eq!(part(Part::Year, T, utc), 2023);
        assert_eq!(part(Part::Month, T, utc), 11);
        assert_eq!(part(Part::DayOfMonth, T, utc), 14);
        assert_eq!(part(Part::DayOfWeek, T, utc), 3); // Tuesday
        assert_eq!(part(Part::Hour, T, utc), 22);
        assert_eq!(part(Part::Minute, T, utc), 13);
        assert_eq!(part(Part::Second, T, utc), 20);
        assert_eq!(part(Part::WeekOfYear, T, utc), 46);
        // Tokyo is already on Wednesday.
        assert_eq!(part(Part::DayOfWeek, T, Tz::or_utc("Asia/Tokyo")), 4);
        assert_eq!(part(Part::Hour, T, Tz::or_utc("GMT+3")), 1);
    }

    #[test]
    fn timestamps() {
        let v = |r: R| r.unwrap_or(Value::Na);
        assert_eq!(
            v(timestamp_str(&[s("2023-11-14T22:13:20Z")])),
            Value::Int(T)
        );
        assert_eq!(
            v(timestamp_str(&[s("14 Nov 2023 22:13:20 +0000")])),
            Value::Int(T)
        );
        assert_eq!(
            v(timestamp_str(&[s("Nov 14 2023 23:13:20 GMT+1")])),
            Value::Int(T)
        );
        assert_eq!(
            v(timestamp_str(&[s("2023-11-14")])),
            Value::Int(1_699_920_000_000)
        );
        let ints = |xs: &[i64]| xs.iter().map(|x| Value::Int(*x)).collect::<Vec<_>>();
        let mut args = vec![s("UTC")];
        args.extend(ints(&[2023, 11, 14, 22, 13, 20]));
        assert_eq!(v(timestamp_tz(&args)), Value::Int(T));
        // Exchange timezone as hidden last argument; month 13 overflows.
        let mut args = ints(&[2022, 23, 14, 17, 13, 20]);
        args.push(s("America/New_York"));
        assert_eq!(v(timestamp_exchange(&args)), Value::Int(T));
        assert!(timestamp_tz(&[s("nowhere"), Value::Int(2020)]).is_err());
    }

    #[test]
    fn timeframes() {
        let secs = |x: &str| tf_in_seconds(&[s(x)]).unwrap_or(Value::Na);
        assert_eq!(secs("1"), Value::Int(60));
        assert_eq!(secs("240"), Value::Int(14_400));
        assert_eq!(secs("15S"), Value::Int(15));
        assert_eq!(secs("D"), Value::Int(86_400));
        assert_eq!(secs("2W"), Value::Int(1_209_600));
        assert_eq!(secs("M"), Value::Int(MONTH_SECS));
        assert!(tf_in_seconds(&[s("7X")]).is_err());
        let back = |n: i64| tf_from_seconds(&[Value::Int(n)]).unwrap_or(Value::Na);
        assert_eq!(back(30), s("30S"));
        assert_eq!(back(60), s("1"));
        assert_eq!(back(3600), s("60"));
        assert_eq!(back(86_400), s("1D"));
        assert_eq!(back(604_800), s("1W"));
        assert_eq!(back(MONTH_SECS * 3), s("3M"));
        assert_eq!(Tf::parse("D").map(Tf::period), Some("1D".to_owned()));
        assert_eq!(Tf::parse("60").map(Tf::period), Some("60".to_owned()));
    }

    #[test]
    fn bar_alignment() {
        let utc = Tz::Fixed(0);
        let h4 = Tf {
            mult: 240,
            unit: 'm',
        };
        assert_eq!(h4.bar_start(T, utc), 1_699_992_000_000); // 20:00
        let d = Tf { mult: 1, unit: 'D' };
        assert_eq!(d.bar_start(T, utc), 1_699_920_000_000);
        assert_eq!(d.next_start(1_699_920_000_000, utc), 1_700_006_400_000);
        let w = Tf { mult: 1, unit: 'W' };
        assert_eq!(w.bar_start(T, utc), 1_699_833_600_000); // Monday 13th
        let m = Tf { mult: 1, unit: 'M' };
        assert_eq!(m.bar_start(T, utc), 1_698_796_800_000); // Nov 1st
        assert_eq!(m.next_start(1_698_796_800_000, utc), 1_701_388_800_000);
        // New York day starts at 05:00 UTC in November.
        let ny = Tz::or_utc("America/New_York");
        assert_eq!(d.bar_start(T, ny), 1_699_938_000_000);
    }

    #[test]
    fn date_formatting() {
        let utc = Tz::Fixed(0);
        assert_eq!(
            format_time(T, "yyyy-MM-dd'T'HH:mm:ssZ", utc),
            "2023-11-14T22:13:20+0000"
        );
        assert_eq!(
            format_time(T, "EEE, d MMM yy h:mm a", utc),
            "Tue, 14 Nov 23 10:13 PM"
        );
        assert_eq!(
            format_time(T, "EEEE MMMM dd HH:mm z", Tz::or_utc("GMT+3")),
            "Wednesday November 15 01:13 GMT+3:00"
        );
        let r = str_format(&[
            s(
                "{0,date,yyyy.MM.dd} at {0,time,HH:mm} '{literal}' {1,number,integer} {2,number,percent} {3,number,currency}",
            ),
            Value::Int(T),
            Value::Float(1234567.6),
            Value::Float(0.256),
            Value::Float(-1234.5),
        ]);
        assert_eq!(
            r,
            Ok(s("2023.11.14 at 22:13 {literal} 1,234,568 26% -$1,234.50"))
        );
        assert_eq!(
            str_format(&[s("{0} {1,number,#.#}"), s("x"), Value::Float(1.26)]),
            Ok(s("x 1.3"))
        );
    }

    #[test]
    fn regex_match() {
        assert_eq!(
            str_match(&[s("BINANCE:BTCUSDT"), s("[A-Z]+USDT")]),
            Ok(s("BTCUSDT"))
        );
        assert_eq!(str_match(&[s("abc"), s("\\d+")]), Ok(s("")));
        assert!(str_match(&[s("abc"), s("(")]).is_err());
    }
}
