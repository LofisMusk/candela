//! Data for Pine `request.security` / `request.security_lower_tf`.
//!
//! The chart never fetches anything. Indicators list the series their scripts request
//! ([`Chart::pending_requests`](crate::Chart::pending_requests) for the ones not loaded yet,
//! [`Chart::requested_series`](crate::Chart::requested_series) for everything to keep
//! live); the host loads them through the server's market gateway and pushes them with
//! [`Chart::set_request_bars`](crate::Chart::set_request_bars) and
//! [`Chart::update_request_bar`](crate::Chart::update_request_bar).
//!
//! The [`RequestStore`] keeps every pushed series so that a recalculation (new chart bars,
//! new inputs, a new indicator) can hand them to a fresh [`Runtime`] without asking the
//! host again. Keys are the runtime's normalised `(symbol, timeframe)`
//! ([`candela_pine::request_key`]), so `binance:BTCUSDT`/`"D"` and `BINANCE:BTCUSDT`/`"1D"`
//! are the same series.

use std::collections::BTreeMap;

use candela_model::{Bar, TimestampMs};
use candela_pine::{DataRequest, Runtime, SymInfo, request_key};

use crate::replay::{forming_from, is_higher, known_bars};

/// The clock of a replay ([`crate::replay`]) and the chart it runs on.
pub(crate) struct Cut<'a> {
    /// Bars that closed after it are not known.
    pub(crate) time: TimestampMs,
    /// The chart's symbol and timeframe, normalised.
    pub(crate) symbol: String,
    pub(crate) timeframe: String,
    /// Session and time zone of the chart's symbol.
    pub(crate) info: &'a SymInfo,
    /// The chart's known bars.
    pub(crate) bars: &'a [Bar],
}

/// Bars of a series that became known.
pub(crate) struct RequestUpdate {
    pub(crate) key: SeriesKey,
    pub(crate) closed: Vec<Bar>,
    pub(crate) forming: Option<Bar>,
}

/// What a replay shows of a series.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Known {
    /// Number of confirmed bars that had closed.
    bars: usize,
    /// The bar that was open, built from the chart's bars.
    forming: Option<Bar>,
}

/// A requested series: normalised `(symbol, timeframe)`.
pub type SeriesKey = (String, String);

/// The key of a request.
pub(crate) fn key_of(r: &DataRequest) -> SeriesKey {
    (r.symbol.clone(), r.timeframe.clone())
}

#[derive(Debug, Clone, Default)]
struct StoredSeries {
    /// Confirmed bars, oldest first.
    bars: Vec<Bar>,
    /// The forming bar, newer than every confirmed one.
    forming: Option<Bar>,
    /// Set when the host could not load the series.
    error: Option<String>,
    /// Set during a replay.
    known: Option<Known>,
}

impl StoredSeries {
    /// The confirmed bars and the forming one that scripts may see.
    fn visible(&self) -> (&[Bar], Option<Bar>) {
        match self.known {
            Some(k) => (&self.bars[..k.bars.min(self.bars.len())], k.forming),
            None => (&self.bars, self.forming),
        }
    }
}

/// Series pushed by the host for `request.*` calls, shared by all indicators of a chart.
#[derive(Debug, Default)]
pub struct RequestStore {
    series: BTreeMap<SeriesKey, StoredSeries>,
    infos: BTreeMap<String, SymInfo>,
}

impl RequestStore {
    /// An empty store.
    pub const fn new() -> Self {
        Self {
            series: BTreeMap::new(),
            infos: BTreeMap::new(),
        }
    }

    /// Whether the series was pushed (bars or an error).
    pub fn has(&self, key: &SeriesKey) -> bool {
        self.series.contains_key(key)
    }

    /// Number of bars of a series (confirmed plus forming), `None` if not loaded.
    pub fn len(&self, key: &SeriesKey) -> Option<usize> {
        self.series
            .get(key)
            .map(|s| s.bars.len() + usize::from(s.forming.is_some()))
    }

    /// Replaces a series (sorted by time, duplicates dropped; with `last_forming` the
    /// last bar is still forming). `None` for an invalid timeframe.
    pub(crate) fn set(
        &mut self,
        symbol: &str,
        timeframe: &str,
        mut bars: Vec<Bar>,
        last_forming: bool,
    ) -> Option<SeriesKey> {
        let key = request_key(symbol, timeframe)?;
        bars.sort_by_key(|b| b.time);
        bars.dedup_by_key(|b| b.time);
        let forming = if last_forming { bars.pop() } else { None };
        self.series.insert(
            key.clone(),
            StoredSeries {
                bars,
                forming,
                error: None,
                known: None,
            },
        );
        Some(key)
    }

    /// A live update with the runtime's rules (the same time replaces the forming bar, a
    /// newer bar confirms it, older ones are ignored, except a correction of the last
    /// confirmed bar). Updates of series that were never set are dropped: the first
    /// [`RequestStore::set`] brings the history. `None` when dropped.
    pub(crate) fn update(
        &mut self,
        symbol: &str,
        timeframe: &str,
        bar: Bar,
        confirmed: bool,
    ) -> Option<SeriesKey> {
        let key = request_key(symbol, timeframe)?;
        let s = self.series.get_mut(&key)?;
        if s.error.is_some() {
            return None;
        }
        if let Some(last) = s.bars.last_mut()
            && bar.time <= last.time
        {
            if bar.time == last.time && confirmed {
                *last = bar;
                return Some(key);
            }
            return None;
        }
        if let Some(f) = s.forming
            && f.time < bar.time
        {
            s.bars.push(f);
            s.forming = None;
        }
        if confirmed {
            s.bars.push(bar);
            s.forming = None;
        } else {
            s.forming = Some(bar);
        }
        Some(key)
    }

    /// Marks a series as unavailable. `None` for an invalid timeframe.
    pub(crate) fn set_error(
        &mut self,
        symbol: &str,
        timeframe: &str,
        message: &str,
    ) -> Option<SeriesKey> {
        let key = request_key(symbol, timeframe)?;
        self.series.insert(
            key.clone(),
            StoredSeries {
                error: Some(message.to_owned()),
                ..StoredSeries::default()
            },
        );
        Some(key)
    }

    /// `syminfo.*` of a requested symbol; returns the normalised symbol.
    pub(crate) fn set_info(&mut self, symbol: &str, info: SymInfo) -> String {
        let sym = request_key(symbol, "1D").map_or_else(|| symbol.to_owned(), |k| k.0);
        self.infos.insert(sym.clone(), info);
        sym
    }

    /// Drops everything.
    pub(crate) fn clear(&mut self) {
        self.series.clear();
        self.infos.clear();
    }

    /// Hides everything that is not known at the time of a replay (`None`: no replay) and
    /// returns what became known since the last call.
    pub(crate) fn set_cut(&mut self, cut: Option<&Cut<'_>>) -> Vec<RequestUpdate> {
        let Some(cut) = cut else {
            for s in self.series.values_mut() {
                s.known = None;
            }
            return Vec::new();
        };
        let mut out = Vec::new();
        for ((symbol, timeframe), s) in &mut self.series {
            // Not the chart's session for another symbol: its day may end earlier.
            let own = (*symbol == cut.symbol).then_some(cut.info);
            let info = self.infos.get(symbol).or(own);
            // Once the forming bar has opened, all the ones before it have closed.
            let bars = match s.forming {
                Some(f) if f.time <= cut.time => s.bars.len(),
                _ => known_bars(&s.bars, timeframe, info, cut.time),
            };
            // The bar that is open now looks like the chart's bars so far. Other symbols
            // have no such bars here: their last closed bar stays.
            let open = s.bars.get(bars).copied().or(s.forming).map(|b| b.time);
            let forming = open
                .filter(|&t| {
                    t < cut.time && *symbol == cut.symbol && is_higher(timeframe, &cut.timeframe)
                })
                .and_then(|t| forming_from(cut.bars, t));
            let now = Known { bars, forming };
            let before = s.known.replace(now);
            if before != Some(now) {
                let from = before.map_or(bars, |k| k.bars.min(bars));
                out.push(RequestUpdate {
                    key: (symbol.clone(), timeframe.clone()),
                    closed: s.bars[from..bars].to_vec(),
                    forming,
                });
            }
        }
        out
    }

    /// Pushes every series and symbol info into a fresh runtime.
    pub(crate) fn load_into(&self, rt: &mut Runtime) {
        for (sym, info) in &self.infos {
            rt.set_request_symbol_info(sym, info.clone());
        }
        for ((sym, tf), s) in &self.series {
            if let Some(e) = &s.error {
                rt.set_request_error(sym, tf, e);
                continue;
            }
            let (bars, forming) = s.visible();
            if let Some(f) = forming {
                let mut all = Vec::with_capacity(bars.len() + 1);
                all.extend_from_slice(bars);
                all.push(f);
                rt.set_request_bars(sym, tf, &all, true);
            } else {
                rt.set_request_bars(sym, tf, bars, false);
            }
        }
    }
}

/// Adds `r` to `out`, merging it with a request for the same series (the merged request
/// is `lower` only if both are, and keeps the larger `calc_bars_count`, `None` = all).
pub(crate) fn merge_request(out: &mut Vec<DataRequest>, r: &DataRequest) {
    if let Some(e) = out
        .iter_mut()
        .find(|e| e.symbol == r.symbol && e.timeframe == r.timeframe)
    {
        e.lower &= r.lower;
        e.calc_bars_count = match (e.calc_bars_count, r.calc_bars_count) {
            (Some(a), Some(b)) => Some(a.max(b)),
            _ => None,
        };
    } else {
        out.push(r.clone());
    }
}

/// Status-line text while an indicator waits for requested data.
pub(crate) fn loading_text(waiting: &[DataRequest]) -> Option<String> {
    let first = waiting.first()?;
    let more = match waiting.len() {
        1 => String::new(),
        n => format!(" +{}", n - 1),
    };
    Some(format!(
        "Loading {} ({}){more}\u{2026}",
        first.symbol, first.timeframe
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(t: i64, c: f64) -> Bar {
        Bar {
            time: t,
            open: c,
            high: c,
            low: c,
            close: c,
            volume: 1.0,
        }
    }

    #[test]
    fn keys_are_normalised_and_updates_follow_runtime_rules() {
        let mut s = RequestStore::new();
        assert_eq!(s.update("x:A", "D", bar(1, 1.0), false), None);
        let k = s
            .set(
                "x:A",
                "D",
                vec![bar(2, 2.0), bar(1, 1.0), bar(2, 2.5)],
                true,
            )
            .unwrap();
        assert_eq!(k, ("X:A".to_owned(), "1D".to_owned()));
        assert!(s.has(&k));
        assert_eq!(s.len(&k), Some(2));
        // replaces the forming bar, then confirms it with a newer one
        assert!(s.update("X:A", "1D", bar(2, 3.0), false).is_some());
        assert!(s.update("X:A", "1D", bar(3, 4.0), false).is_some());
        assert_eq!(s.len(&k), Some(3));
        assert_eq!(s.series[&k].bars.last().map(|b| b.close), Some(3.0));
        // older ticks are ignored, a confirmed correction of the last bar is kept
        assert!(s.update("X:A", "1D", bar(1, 9.0), false).is_none());
        assert!(s.update("X:A", "1D", bar(2, 3.5), true).is_some());
        assert_eq!(s.series[&k].bars.last().map(|b| b.close), Some(3.5));
        assert!(s.set("X:A", "nonsense", Vec::new(), false).is_none());
    }

    #[test]
    fn merge_and_loading_text() {
        let r = |sym: &str, lower, calc| DataRequest {
            symbol: sym.to_owned(),
            timeframe: "1D".to_owned(),
            lower,
            calc_bars_count: calc,
        };
        let mut out = Vec::new();
        merge_request(&mut out, &r("X:A", true, Some(10)));
        merge_request(&mut out, &r("X:A", false, Some(20)));
        merge_request(&mut out, &r("X:B", true, None));
        assert_eq!(out.len(), 2);
        assert!(!out[0].lower);
        assert_eq!(out[0].calc_bars_count, Some(20));
        assert_eq!(
            loading_text(&out).as_deref(),
            Some("Loading X:A (1D) +1\u{2026}")
        );
        assert_eq!(loading_text(&[]), None);
    }

    mod chart {
        use super::bar;
        use crate::chart::tests::{HOUR, T0};
        use crate::legend::LegendEntry;
        use crate::{Chart, IndicatorId};
        use std::collections::BTreeMap;

        const DAY: i64 = 24 * HOUR;
        const SCRIPT: &str =
            "//@version=6\nindicator(\"R\")\nplot(request.security(\"x:OTHER\", \"D\", close))\n";

        /// An hourly chart of `X:TEST`.
        fn chart(n: usize) -> Chart {
            let mut c = crate::chart::tests::chart(n);
            let info = crate::SymInfo {
                ticker: "TEST".into(),
                prefix: "X".into(),
                ..Default::default()
            };
            c.set_script_context(info, "60");
            c
        }

        fn days(n: usize) -> Vec<candela_model::Bar> {
            (0..n)
                .map(|d| bar(T0 + d as i64 * DAY, 1000.0 + d as f64))
                .collect()
        }

        fn value(c: &Chart, id: IndicatorId, i: usize) -> f64 {
            c.indicator(id).unwrap().data()[0].value(0, i)
        }

        fn status(c: &Chart) -> Vec<LegendEntry> {
            c.legend()
        }

        #[test]
        fn indicators_wait_for_requested_data_then_run() {
            let mut c = chart(50);
            let id = c.add_indicator(SCRIPT, BTreeMap::new()).unwrap();
            let pending = c.pending_requests();
            assert_eq!(pending.len(), 1);
            assert_eq!(
                (pending[0].symbol.as_str(), pending[0].timeframe.as_str()),
                ("X:OTHER", "1D")
            );
            assert!(!pending[0].lower);
            let ind = c.indicator(id).unwrap();
            assert!(ind.error().is_none());
            assert_eq!(ind.len(), 0);
            assert_eq!(
                status(&c)[0].status.as_deref(),
                Some("Loading X:OTHER (1D)\u{2026}")
            );

            // day 2 is still forming
            assert!(c.set_request_bars("X:OTHER", "1D", days(3), true));
            assert!(c.pending_requests().is_empty());
            assert_eq!(c.requested_series().len(), 1);
            assert_eq!(c.indicator(id).unwrap().len(), 50);
            assert!(status(&c)[0].status.is_none());
            // lookahead off: a day's close shows on its last hour
            assert!(value(&c, id, 22).is_nan());
            assert_eq!(value(&c, id, 23), 1000.0);
            assert_eq!(value(&c, id, 47), 1001.0);
            assert_eq!(value(&c, id, 48), 1001.0);
            // the chart's last bar is live: the forming day repaints it
            assert_eq!(value(&c, id, 49), 1002.0);

            // a live tick of the requested series recalculates the last bar
            assert!(c.update_request_bar("X:OTHER", "1D", bar(T0 + 2 * DAY, 1500.0), false));
            assert_eq!(value(&c, id, 49), 1500.0);
            // older updates and unknown series are dropped
            assert!(!c.update_request_bar("X:OTHER", "1D", bar(T0, 1.0), false));
            assert!(!c.update_request_bar("X:NEW", "1D", bar(T0, 1.0), false));
            // the data is kept for recalculations
            c.set_bars(crate::chart::tests::sample_bars(50));
            assert_eq!(value(&c, id, 49), 1500.0);
            c.clear_request_data();
            c.set_bars(crate::chart::tests::sample_bars(50));
            assert_eq!(c.pending_requests().len(), 1);
        }

        #[test]
        fn unavailable_series_stop_the_script_or_give_na() {
            let mut c = chart(30);
            let id = c.add_indicator(SCRIPT, BTreeMap::new()).unwrap();
            let src = SCRIPT.replace("close)", "close, ignore_invalid_symbol = true)");
            let id2 = c.add_indicator(&src, BTreeMap::new()).unwrap();
            assert_eq!(c.pending_requests().len(), 1);
            assert!(c.set_request_error("X:OTHER", "D", "no data provider for X:OTHER"));
            assert!(c.pending_requests().is_empty());
            let err = c.indicator(id).unwrap().error().unwrap();
            assert!(err.message.contains("no data provider"), "{}", err.message);
            let ok = c.indicator(id2).unwrap();
            assert!(ok.error().is_none());
            assert_eq!(ok.len(), 30);
            assert!(value(&c, id2, 29).is_nan());
        }

        #[test]
        fn requests_found_while_running_are_loaded_later() {
            // not reached by the discovery run (its bar has prices of 1.0)
            let mut c = chart(30);
            let src = "//@version=6\nindicator(\"L\")\nfloat v = na\nif close > 50\n    v := request.security(\"X:LATE\", \"1D\", close)\nplot(v)\n";
            let id = c.add_indicator(src, BTreeMap::new()).unwrap();
            let pending = c.pending_requests();
            assert_eq!(pending.len(), 1, "{pending:?}");
            assert_eq!(pending[0].symbol, "X:LATE");
            assert!(c.indicator(id).unwrap().error().is_none());
            c.set_request_bars("X:LATE", "1D", days(2), true);
            let ind = c.indicator(id).unwrap();
            assert!(ind.error().is_none(), "{:?}", ind.error());
            assert_eq!(ind.len(), 30);
            assert_eq!(value(&c, id, 23), 1000.0);
        }
    }
}
