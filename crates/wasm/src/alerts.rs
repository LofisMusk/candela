//! `runPineAlerts` and `formatAlertMessage`: Pine alerts over a bar history, e.g. to preview
//! where an alert would have triggered before creating it on the server (TypeScript contract in
//! `crates/AGENTS.md`, section candela-wasm). The alert metadata itself (`alertConditions`) is
//! part of `compilePine` and `IndicatorState`.
//!
//! The work is done by the target-independent functions here, unit-tested natively; the `wasm32`
//! exports only convert arguments.

use candela_model::Bar;
use candela_pine::{
    AlertPlaceholders, AlertPlotValue, HostContext, Limits, Runtime, format_alert_message,
};
use serde_json::{Value, json};

use crate::api::{diagnostic, parse_inputs, script_context, text_pos};

/// `runPineAlerts(source, inputsJson, flatBars, scriptContextJson, nowMs?)`.
///
/// Runs the script over `bars` as confirmed history and returns `{ ok: true, conditions,
/// events }`: one entry per bar and true `alertcondition()` (with its message expanded on that
/// bar, `{{timenow}}` = `now_ms` or the bar time) and every `alert()` event. Compile and
/// runtime errors come back as `{ ok: false, diagnostics }`; malformed JSON is an `Err`.
pub fn run_pine_alerts(
    src: &str,
    inputs_json: &str,
    bars: &[Bar],
    context_json: &str,
    now_ms: Option<f64>,
) -> Result<Value, String> {
    run_pine_alerts_with(src, inputs_json, bars, context_json, now_ms, "")
}

/// [`run_pine_alerts`] with data for the script's `request.*` calls (`requestDataJson`,
/// see [`crate::requests::RequestData`]; `""` = none). A run that fails because requested
/// data is missing lists it in `missingRequests`.
pub fn run_pine_alerts_with(
    src: &str,
    inputs_json: &str,
    bars: &[Bar],
    context_json: &str,
    now_ms: Option<f64>,
    request_data_json: &str,
) -> Result<Value, String> {
    let request_data = crate::requests::RequestData::parse(request_data_json)?;
    let program = match candela_pine::compile(src) {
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
    request_data.apply(&mut rt);
    let mut conditions = Vec::new();
    let mut events = Vec::new();
    for bar in bars {
        let out = match rt.update(bar, true) {
            Ok(out) => out,
            Err(e) => {
                let mut d = diagnostic(
                    src,
                    &candela_pine::Diagnostic {
                        span: e.span,
                        message: e.message,
                    },
                );
                if let Value::Object(m) = &mut d {
                    m.insert("barIndex".into(), json!(e.bar_index));
                }
                let mut v = json!({ "ok": false, "diagnostics": [d] });
                crate::requests::add_missing(&mut v, &rt);
                return Ok(v);
            }
        };
        if out.alert_conditions.iter().any(|&c| c) {
            let now = now_ms.map_or(bar.time, |t| t as i64);
            let placeholders = rt.alert_placeholders(bar, &out, now);
            for (info, _) in rt
                .info()
                .alert_conditions
                .iter()
                .zip(&out.alert_conditions)
                .filter(|(_, c)| **c)
            {
                conditions.push(json!({
                    "barIndex": out.bar_index,
                    "time": out.time,
                    "id": info.id,
                    "message": format_alert_message(&info.message, &placeholders),
                }));
            }
        }
        for e in &out.alerts {
            let (from, to) = (text_pos(src, e.span.start), text_pos(src, e.span.end));
            events.push(json!({
                "barIndex": out.bar_index,
                "time": out.time,
                "message": e.message,
                "freq": e.freq.as_str(),
                "line": from.line,
                "from": from.offset,
                "to": to.offset,
            }));
        }
    }
    Ok(json!({ "ok": true, "conditions": conditions, "events": events }))
}

/// `formatAlertMessage(template, placeholdersJson)`: expands `{{...}}` placeholders (see
/// `candela_pine::format_alert_message`). Every field of the JSON object is optional: strings
/// default to `""`, prices to `na` (`NaN`), times to 0; plot values may be `null` (`na`).
pub fn format_alert_message_json(
    template: &str,
    placeholders_json: &str,
) -> Result<String, String> {
    let v: Value =
        serde_json::from_str(placeholders_json).map_err(|e| format!("alert placeholders: {e}"))?;
    let Value::Object(m) = v else {
        return Err("alert placeholders: expected an object".into());
    };
    let text = |k: &str| m.get(k).and_then(Value::as_str).unwrap_or("").to_owned();
    let num = |k: &str| m.get(k).and_then(Value::as_f64).unwrap_or(f64::NAN);
    let int = |k: &str| m.get(k).and_then(Value::as_f64).map_or(0, |t| t as i64);
    let plots = match m.get("plots") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|p| AlertPlotValue {
                title: p["title"].as_str().unwrap_or("").to_owned(),
                value: p["value"].as_f64().unwrap_or(f64::NAN),
            })
            .collect(),
        Some(_) => return Err("alert placeholders: `plots` must be an array".into()),
    };
    let p = AlertPlaceholders {
        ticker: text("ticker"),
        exchange: text("exchange"),
        interval: text("interval"),
        bar: Bar {
            time: int("time"),
            open: num("open"),
            high: num("high"),
            low: num("low"),
            close: num("close"),
            volume: num("volume"),
        },
        timenow: int("timenow"),
        plots,
    };
    Ok(format_alert_message(template, &p))
}

#[cfg(target_arch = "wasm32")]
mod web {
    use wasm_bindgen::prelude::*;

    use crate::strategy::bars_from_flat;

    /// Runs a Pine script over `flatBars` (`[time, o, h, l, c, v, ...]`, oldest first) as
    /// confirmed history and returns `{ ok: true, conditions, events }` or
    /// `{ ok: false, diagnostics }`. `inputsJson` and `scriptContextJson` as for `runStrategy`;
    /// `nowMs` is `{{timenow}}` in condition messages (default: the bar time). Throws only for
    /// malformed JSON or bar data.
    #[wasm_bindgen(js_name = runPineAlerts)]
    pub fn run_pine_alerts_js(
        source: &str,
        inputs_json: &str,
        flat_bars: &[f64],
        script_context_json: &str,
        now_ms: Option<f64>,
        request_data_json: Option<String>,
    ) -> Result<JsValue, JsError> {
        let bars = bars_from_flat(flat_bars).map_err(|e| JsError::new(&e))?;
        let v = super::run_pine_alerts_with(
            source,
            inputs_json,
            &bars,
            script_context_json,
            now_ms,
            request_data_json.as_deref().unwrap_or(""),
        )
        .map_err(|e| JsError::new(&e))?;
        js_sys::JSON::parse(&v.to_string()).map_err(|_| JsError::new("result is not valid JSON"))
    }

    /// Expands the `{{...}}` placeholders of an alert message template. Throws only for
    /// malformed JSON.
    #[wasm_bindgen(js_name = formatAlertMessage)]
    pub fn format_alert_message_js(
        template: &str,
        placeholders_json: &str,
    ) -> Result<String, JsError> {
        super::format_alert_message_json(template, placeholders_json).map_err(|e| JsError::new(&e))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::strategy::bars_from_flat;

    const SRC: &str = "//@version=6\n\
        indicator(\"A\")\n\
        lvl = input.float(102, \"Level\")\n\
        plot(close, \"Close\")\n\
        alertcondition(ta.crossover(close, lvl), \"Above\", \"{{ticker}} {{plot_0}} > level at {{time}} ({{timenow}})\")\n\
        if close < 100\n    alert(\"low \" + str.tostring(close), alert.freq_once_per_bar_close)\n";

    fn bars() -> Vec<Bar> {
        let closes = [101.0, 103.0, 99.0, 104.0];
        let flat: Vec<f64> = closes
            .iter()
            .enumerate()
            .flat_map(|(i, &c)| [(i as f64) * 86_400_000.0, c, c + 1.0, c - 1.0, c, 10.0])
            .collect();
        bars_from_flat(&flat).unwrap()
    }

    #[test]
    fn conditions_and_events_over_history() {
        let v = run_pine_alerts(SRC, "", &bars(), r#"{"ticker":"X"}"#, None).unwrap();
        assert_eq!(v["ok"], true);
        assert_eq!(
            v["conditions"],
            json!([
                { "barIndex": 1, "time": 86_400_000, "id": 0,
                  "message": "X 103 > level at 1970-01-02T00:00:00Z (1970-01-02T00:00:00Z)" },
                { "barIndex": 3, "time": 259_200_000, "id": 0,
                  "message": "X 104 > level at 1970-01-04T00:00:00Z (1970-01-04T00:00:00Z)" },
            ])
        );
        let events = v["events"].as_array().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["barIndex"], 2);
        assert_eq!(events[0]["message"], "low 99");
        assert_eq!(events[0]["freq"], "once_per_bar_close");
        assert_eq!(events[0]["line"], 7);
        let (from, to) = (
            events[0]["from"].as_u64().unwrap() as usize,
            events[0]["to"].as_u64().unwrap() as usize,
        );
        assert!(SRC[from..to].starts_with("alert(\"low"));
    }

    #[test]
    fn inputs_now_and_errors() {
        let v = run_pine_alerts(SRC, r#"{"0": 200}"#, &bars(), "", Some(5000.0)).unwrap();
        assert_eq!(v["conditions"], json!([]));
        let v = run_pine_alerts(SRC, "", &bars(), "", Some(5000.0)).unwrap();
        assert!(
            v["conditions"][0]["message"]
                .as_str()
                .unwrap()
                .ends_with("(1970-01-01T00:00:05Z)")
        );
        let v = run_pine_alerts(
            "//@version=6\nindicator(\"x\")\nalert(close)\n",
            "",
            &[],
            "",
            None,
        )
        .unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["diagnostics"][0]["line"], 3);
        let v = run_pine_alerts(
            "//@version=6\nindicator(\"x\")\nalert(\"x\", input.string(\"often\"))\n",
            "",
            &bars(),
            "",
            None,
        )
        .unwrap();
        assert_eq!(v["ok"], false);
        assert_eq!(v["diagnostics"][0]["barIndex"], 0);
        assert!(run_pine_alerts(SRC, "{", &bars(), "", None).is_err());
    }

    #[test]
    fn format_message_from_json() {
        let json = r#"{"ticker":"BTCUSDT","exchange":"BINANCE","interval":"60","time":0,
            "close":101.5,"timenow":60000,"plots":[{"title":"RSI","value":70.5},{"title":"X","value":null}]}"#;
        assert_eq!(
            format_alert_message_json(
                "{{exchange}}:{{ticker}} {{interval}} {{close}} {{open}} {{plot(\"RSI\")}} {{plot_1}} {{timenow}} {{nope}}",
                json
            )
            .unwrap(),
            "BINANCE:BTCUSDT 60 101.5 NaN 70.5 NaN 1970-01-01T00:01:00Z {{nope}}"
        );
        assert_eq!(format_alert_message_json("{{ticker}}", "{}").unwrap(), "");
        assert!(format_alert_message_json("x", "[]").is_err());
        assert!(format_alert_message_json("x", r#"{"plots": 1}"#).is_err());
    }
}
