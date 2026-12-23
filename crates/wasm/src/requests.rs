//! `request.security` data for the web app (TypeScript contract in `crates/AGENTS.md`,
//! section "TypeScript contract: requested data").
//!
//! The runtime never fetches anything: the chart lists what its indicators request
//! (`pendingRequests`, `requestedSeries`), the web app loads the bars through the server's
//! market gateway and pushes them (`setRequestBars`, `updateRequestBar`). For the one-shot
//! runs (`runStrategy`, `runPineAlerts`) the host asks `pineRequests` first and passes the
//! loaded series as `requestDataJson`.
//!
//! Everything here is target-independent and unit-tested natively; `web` only converts
//! arguments.

use candela_chart::replay::bars_known_at;
use candela_chart::{Chart, DataRequest};
use candela_model::Bar;
use candela_pine::{ChartContext, HostContext, Limits, Runtime, SymInfo};
use serde_json::{Value, json};

use crate::api::{diagnostic, parse_inputs, script_context};
use crate::strategy::bars_from_flat;

/// `DataRequest` as JSON: `{ symbol, timeframe, lower, calcBarsCount }`.
pub fn request_json(r: &DataRequest) -> Value {
    json!({
        "symbol": r.symbol,
        "timeframe": r.timeframe,
        "lower": r.lower,
        "calcBarsCount": r.calc_bars_count,
    })
}

fn requests_json(rs: &[DataRequest]) -> Value {
    Value::Array(rs.iter().map(request_json).collect())
}

/// `chart.pendingRequests()`.
pub fn pending_requests(chart: &Chart) -> Value {
    requests_json(&chart.pending_requests())
}

/// `chart.requestedSeries()`.
pub fn requested_series(chart: &Chart) -> Value {
    requests_json(&chart.requested_series())
}

/// `chart.setRequestBars(symbol, timeframe, flatBars, lastForming)`.
pub fn set_request_bars(
    chart: &mut Chart,
    symbol: &str,
    timeframe: &str,
    flat: &[f64],
    last_forming: bool,
) -> Result<bool, String> {
    let bars = bars_from_flat(flat)?;
    Ok(chart.set_request_bars(symbol, timeframe, bars, last_forming))
}

/// `chart.setRequestSymbolInfo(symbol, json)`: `json` as for `setScriptContext` (the
/// `timeframe` field is ignored).
pub fn set_request_symbol_info(chart: &mut Chart, symbol: &str, json: &str) -> Result<(), String> {
    let (info, _) = script_context(json)?;
    chart.set_request_symbol_info(symbol, info);
    Ok(())
}

/// One series of [`RequestData`]: symbol, timeframe, bars (or the error message) and
/// whether the last bar is forming.
type SeriesData = (String, String, Result<Vec<Bar>, String>, bool);

/// Requested data for one-shot runs (`requestDataJson`):
/// `{ series?: { symbol, timeframe, bars?: number[], lastForming?: boolean, error?: string }[],
///    symbols?: { [symbol: string]: ScriptContext } }`. `bars` is the flat bar layout.
#[derive(Debug, Default)]
pub struct RequestData {
    series: Vec<SeriesData>,
    infos: Vec<(String, SymInfo)>,
}

impl RequestData {
    /// Parses `requestDataJson` (`""` = none).
    pub fn parse(json: &str) -> Result<Self, String> {
        let mut out = Self::default();
        if json.trim().is_empty() {
            return Ok(out);
        }
        let v: Value = serde_json::from_str(json).map_err(|e| format!("request data: {e}"))?;
        let Value::Object(m) = v else {
            return Err("request data: expected an object".into());
        };
        if let Some(series) = m.get("series") {
            let Value::Array(series) = series else {
                return Err("request data: series must be an array".into());
            };
            for s in series {
                let text = |k: &str| s.get(k).and_then(Value::as_str);
                let (Some(symbol), Some(tf)) = (text("symbol"), text("timeframe")) else {
                    return Err("request data: every series needs symbol and timeframe".into());
                };
                let data = match text("error") {
                    Some(e) => Err(e.to_owned()),
                    None => {
                        let flat: Vec<f64> = match s.get("bars") {
                            None | Some(Value::Null) => Vec::new(),
                            Some(Value::Array(a)) => a
                                .iter()
                                .map(|x| x.as_f64().ok_or("request data: bars must be numbers"))
                                .collect::<Result<_, _>>()?,
                            Some(_) => return Err("request data: bars must be an array".into()),
                        };
                        Ok(bars_from_flat(&flat)?)
                    }
                };
                let forming = s
                    .get("lastForming")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                out.series
                    .push((symbol.to_owned(), tf.to_owned(), data, forming));
            }
        }
        if let Some(Value::Object(syms)) = m.get("symbols") {
            for (sym, ctx) in syms {
                let (info, _) = script_context(&ctx.to_string())?;
                out.infos.push((sym.clone(), info));
            }
        }
        Ok(out)
    }

    /// Drops every bar that had not closed at `time` (a replay). `info` is the chart's
    /// symbol, `symbol` its name; for others without an own entry in `symbols` nothing is
    /// assumed about their session.
    pub fn cut(&mut self, time: i64, info: &SymInfo) {
        let chart = format!("{}:{}", info.prefix, info.ticker);
        for (sym, tf, data, forming) in &mut self.series {
            let own = self.infos.iter().find(|(s, _)| s == sym).map(|(_, i)| i);
            let info = own.or((*sym == chart).then_some(info));
            if let Ok(bars) = data {
                let known = bars_known_at(bars, tf, info, time).len();
                bars.truncate(known);
                *forming = false;
            }
        }
    }

    /// Pushes everything into `rt` (before its first update).
    pub fn apply(&self, rt: &mut Runtime) {
        for (sym, info) in &self.infos {
            rt.set_request_symbol_info(sym, info.clone());
        }
        for (sym, tf, data, forming) in &self.series {
            match data {
                Ok(bars) => rt.set_request_bars(sym, tf, bars, *forming),
                Err(e) => rt.set_request_error(sym, tf, e),
            };
        }
    }
}

/// `pineRequests(source, inputsJson, scriptContextJson, lastBarTime?)`: the series a
/// script requests, found by a dry run on one bar: `{ ok: true, requests: DataRequest[] }`
/// or `{ ok: false, diagnostics }` (compile errors). `lastBarTime` is the time of the last
/// bar the script will run on (scripts may compare times). Requests only reached on some
/// bars show up when the run fails with "data for … is not loaded" (`missingRequests` of
/// that result).
pub fn pine_requests(
    src: &str,
    inputs_json: &str,
    context_json: &str,
    last_bar_time: Option<f64>,
) -> Result<Value, String> {
    let program = match crate::api::compile(src) {
        Ok(p) => p,
        Err(diags) => {
            return Ok(json!({
                "ok": false,
                "diagnostics": diags.iter().map(|d| diagnostic(src, d)).collect::<Vec<_>>(),
            }));
        }
    };
    let inputs = if inputs_json.trim().is_empty() {
        Default::default()
    } else {
        parse_inputs(inputs_json, &program.info().inputs)?
    };
    let mut host = HostContext {
        inputs,
        ..HostContext::default()
    };
    if !context_json.trim().is_empty() {
        let (syminfo, timeframe) = script_context(context_json)?;
        host.syminfo = syminfo;
        if !timeframe.is_empty() {
            host.timeframe = timeframe;
        }
    }
    let mut rt = Runtime::new(program, host, Limits::default());
    rt.set_chart_context(ChartContext {
        last_bar_time: last_bar_time.map(|t| t as i64),
        ..ChartContext::default()
    });
    Ok(json!({ "ok": true, "requests": requests_json(&rt.requests()) }))
}

/// Adds `missingRequests` to a failed run's result.
pub(crate) fn add_missing(result: &mut Value, rt: &Runtime) {
    let missing = rt.missing_requests();
    if let Value::Object(m) = result
        && !missing.is_empty()
    {
        m.insert("missingRequests".into(), requests_json(&missing));
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    use wasm_bindgen::prelude::*;

    /// The series a Pine script requests with `request.security` /
    /// `request.security_lower_tf`: `{ ok: true, requests: DataRequest[] }` or
    /// `{ ok: false, diagnostics }`. Load them before `runStrategy` / `runPineAlerts` and
    /// pass them as `requestDataJson`. Throws only for malformed JSON.
    #[wasm_bindgen(js_name = pineRequests)]
    pub fn pine_requests_js(
        source: &str,
        inputs_json: &str,
        script_context_json: &str,
        last_bar_time: Option<f64>,
    ) -> Result<JsValue, JsError> {
        let v = super::pine_requests(source, inputs_json, script_context_json, last_bar_time)
            .map_err(|e| JsError::new(&e))?;
        js_sys::JSON::parse(&v.to_string()).map_err(|_| JsError::new("result is not valid JSON"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str =
        "//@version=6\nindicator(\"R\")\nplot(request.security(\"X:OTHER\", \"D\", close))\n";

    #[test]
    fn requests_of_a_script() {
        let v = pine_requests(
            SRC,
            "",
            r#"{"ticker":"TEST","prefix":"X","timeframe":"60"}"#,
            None,
        )
        .unwrap();
        assert_eq!(
            v,
            json!({ "ok": true, "requests": [
                { "symbol": "X:OTHER", "timeframe": "1D", "lower": false, "calcBarsCount": null }
            ]})
        );
        let bad =
            pine_requests("//@version=6\nindicator(\"x\")\nplot(nope)\n", "", "", None).unwrap();
        assert_eq!(bad["ok"], json!(false));
        assert!(pine_requests(SRC, "{", "", None).is_err());
    }

    #[test]
    fn request_data_parses_and_applies() {
        let json = r#"{
            "series": [
                { "symbol": "X:OTHER", "timeframe": "D", "bars": [0, 1, 1, 1, 5, 1], "lastForming": true },
                { "symbol": "X:GONE", "timeframe": "D", "error": "no provider" }
            ],
            "symbols": { "X:OTHER": { "currency": "EUR" } }
        }"#;
        let d = RequestData::parse(json).unwrap();
        assert_eq!(d.series.len(), 2);
        assert_eq!(d.infos.len(), 1);
        assert!(d.series[0].3);
        assert!(d.series[1].2.is_err());
        assert!(RequestData::parse("").unwrap().series.is_empty());
        assert!(RequestData::parse("[]").is_err());
        assert!(RequestData::parse(r#"{"series":[{"symbol":"X:A"}]}"#).is_err());
        assert!(
            RequestData::parse(r#"{"series":[{"symbol":"X:A","timeframe":"D","bars":[1,2]}]}"#)
                .is_err()
        );
    }

    #[test]
    fn chart_bindings() {
        let mut c = Chart::new(800.0, 600.0, 1.0);
        let flat: Vec<f64> = (0..48)
            .flat_map(|i| {
                let t = (i * 3_600_000) as f64;
                [t, 1.0, 1.0, 1.0, 1.0, 1.0]
            })
            .collect();
        c.set_bars(bars_from_flat(&flat).unwrap());
        let (info, tf) =
            script_context(r#"{"ticker":"TEST","prefix":"X","timeframe":"60"}"#).unwrap();
        c.set_script_context(info, tf);
        let added = crate::api::add_indicator(&mut c, SRC, "").unwrap();
        let id = added["id"].as_u64().unwrap() as u32;
        assert_eq!(pending_requests(&c)[0]["symbol"], json!("X:OTHER"));
        let state = crate::api::indicators(&c);
        assert_eq!(state[0]["loading"], json!("Loading X:OTHER (1D)\u{2026}"));
        assert_eq!(state[0]["requests"][0]["timeframe"], json!("1D"));

        set_request_symbol_info(&mut c, "X:OTHER", r#"{"currency":"USD"}"#).unwrap();
        assert!(set_request_bars(&mut c, "X:OTHER", "1D", &[0.0; 7], false).is_err());
        let day: Vec<f64> = vec![
            0.0,
            1.0,
            1.0,
            1.0,
            7.0,
            1.0,
            86_400_000.0,
            1.0,
            1.0,
            1.0,
            8.0,
            1.0,
        ];
        assert!(set_request_bars(&mut c, "X:OTHER", "1D", &day, true).unwrap());
        assert_eq!(pending_requests(&c), json!([]));
        assert_eq!(requested_series(&c)[0]["symbol"], json!("X:OTHER"));
        let state = crate::api::indicators(&c);
        assert_eq!(state[0]["loading"], Value::Null);
        assert_eq!(state[0]["error"], Value::Null);
        let ind = c.indicator(candela_chart::IndicatorId(id)).unwrap();
        assert_eq!(ind.data()[0].value(0, 23), 7.0);
    }
}

#[cfg(test)]
mod run_tests {
    use super::*;
    use crate::alerts::run_pine_alerts_with;

    #[test]
    fn one_shot_runs_take_request_data() {
        let src = "//@version=6\nindicator(\"A\")\nd = request.security(\"X:OTHER\", \"D\", close)\nalertcondition(d > 7, \"up\", \"up\")\n";
        let bars = bars_from_flat(
            &(0..48)
                .flat_map(|i| [(i * 3_600_000) as f64, 1.0, 1.0, 1.0, 1.0, 1.0])
                .collect::<Vec<_>>(),
        )
        .unwrap();
        let ctx = r#"{"ticker":"TEST","prefix":"X","timeframe":"60"}"#;
        let v = run_pine_alerts_with(src, "", &bars, ctx, None, "").unwrap();
        assert_eq!(v["ok"], json!(false));
        assert_eq!(v["missingRequests"][0]["symbol"], json!("X:OTHER"));
        let data = r#"{"series":[{"symbol":"X:OTHER","timeframe":"1D","bars":[0,1,1,1,8,1,86400000,1,1,1,9,1]}]}"#;
        let v = run_pine_alerts_with(src, "", &bars, ctx, None, data).unwrap();
        assert_eq!(v["ok"], json!(true), "{v}");
        // day 0 (close 8) shows from its last hour on
        assert_eq!(v["conditions"][0]["barIndex"], json!(23));
    }
}
