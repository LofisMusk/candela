//! `runStrategy`: runs a Pine strategy over a bar history and returns the strategy tester
//! report (TypeScript contract in `crates/AGENTS.md`, section candela-wasm).
//!
//! The work is done by the target-independent [`run_strategy`], unit-tested natively; the
//! `wasm32` export only converts arguments. Kept in its own file so it does not touch the
//! chart bindings in `web.rs`.

use candela_model::Bar;
use candela_pine::{HostContext, Limits, Runtime, StrategyProps};
use serde_json::{Value, json};

use crate::api::{diagnostic, parse_inputs, script_context, text_pos};

/// Number of `f64` values per bar in the flat bar array: `[time, o, h, l, c, v, ...]`.
pub const BAR_STRIDE: usize = 6;

/// Bars from a flat `[time, open, high, low, close, volume, ...]` array.
pub fn bars_from_flat(data: &[f64]) -> Result<Vec<Bar>, String> {
    let (chunks, rest) = data.as_chunks::<BAR_STRIDE>();
    if !rest.is_empty() {
        return Err("bar data length must be a multiple of 6".into());
    }
    Ok(chunks
        .iter()
        .map(|&[time, open, high, low, close, volume]| Bar {
            time: time as i64,
            open,
            high,
            low,
            close,
            volume,
        })
        .collect())
}

/// The script's own strategy properties with the JSON overrides in `json` applied
/// (camelCase `StrategyProps` fields, all optional; `""` means no overrides).
pub fn merge_props(base: &StrategyProps, json: &str) -> Result<StrategyProps, String> {
    if json.trim().is_empty() {
        return Ok(base.clone());
    }
    let overrides: Value =
        serde_json::from_str(json).map_err(|e| format!("strategy properties: {e}"))?;
    let Value::Object(overrides) = overrides else {
        return Err("strategy properties: expected an object".into());
    };
    let mut merged = serde_json::to_value(base).map_err(|e| format!("strategy properties: {e}"))?;
    if let Value::Object(m) = &mut merged {
        m.extend(overrides);
    }
    serde_json::from_value(merged).map_err(|e| format!("strategy properties: {e}"))
}

/// A `PineDiagnostic` for an error without a source position (start of the script).
fn whole_script_error(src: &str, message: &str) -> Value {
    let p = text_pos(src, 0);
    json!({
        "severity": "error",
        "message": message,
        "line": p.line, "column": p.column, "endLine": p.line, "endColumn": p.column,
        "from": 0, "to": 0, "byteStart": 0, "byteEnd": 0,
    })
}

/// `runStrategy(source, inputsJson, flatBars, scriptContextJson, propsJson?)`.
///
/// Returns `{ ok: true, report }` or `{ ok: false, diagnostics }` (compile errors, a script
/// that is not a strategy, or a runtime error with `barIndex`). Malformed JSON or bar data
/// is an `Err` (thrown in JS: a host bug, not a script error). `context_json` and
/// `props_json` may be empty.
pub fn run_strategy(
    src: &str,
    inputs_json: &str,
    bars: &[Bar],
    context_json: &str,
    props_json: &str,
) -> Result<Value, String> {
    run_strategy_with(src, inputs_json, bars, context_json, props_json, "", None)
}

/// [`run_strategy`] with data for the script's `request.*` calls (`requestDataJson`, see
/// [`crate::requests::RequestData`]; `""` = none). A run that fails because requested
/// data is missing lists it in `missingRequests`. `replay_time` is the time of a bar replay:
/// requested bars that had not closed by then are left out (`bars` has to end there already).
pub fn run_strategy_with(
    src: &str,
    inputs_json: &str,
    bars: &[Bar],
    context_json: &str,
    props_json: &str,
    request_data_json: &str,
    replay_time: Option<i64>,
) -> Result<Value, String> {
    let mut request_data = crate::requests::RequestData::parse(request_data_json)?;
    let program = match crate::api::compile(src) {
        Ok(p) => p,
        Err(diags) => {
            return Ok(json!({
                "ok": false,
                "diagnostics": diags.iter().map(|d| diagnostic(src, d)).collect::<Vec<_>>(),
            }));
        }
    };
    let Some(script_props) = program.info().strategy.clone() else {
        return Ok(json!({
            "ok": false,
            "diagnostics": [whole_script_error(
                src,
                "Not a strategy: the script must have a 'strategy()' declaration statement",
            )],
        }));
    };
    let props = merge_props(&script_props, props_json)?;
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
    if let Some(time) = replay_time {
        request_data.cut(time, &host.syminfo);
    }
    let mut rt = Runtime::new(program, host, Limits::default());
    rt.set_strategy_props(props);
    request_data.apply(&mut rt);
    if let Err(e) = rt.run_history(bars) {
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
    let report = rt
        .strategy_report()
        .map(|r| serde_json::to_value(r).map_err(|e| format!("strategy report: {e}")))
        .transpose()?;
    Ok(json!({ "ok": true, "report": report }))
}

#[cfg(target_arch = "wasm32")]
mod web {
    use wasm_bindgen::prelude::*;

    /// Runs a Pine strategy over `flatBars` (`[time, o, h, l, c, v, ...]`, oldest first)
    /// and returns `{ ok: true, report: StrategyReport }` or `{ ok: false, diagnostics }`.
    /// `inputsJson` uses the same shape as `addIndicator`; `scriptContextJson` the same as
    /// `setScriptContext`; `propsJson` (optional) overrides the `strategy()` properties.
    /// `replayTime` (optional) hides requested bars that closed after it.
    /// Throws only for malformed JSON or bar data.
    #[wasm_bindgen(js_name = runStrategy)]
    pub fn run_strategy_js(
        source: &str,
        inputs_json: &str,
        flat_bars: &[f64],
        script_context_json: &str,
        props_json: Option<String>,
        request_data_json: Option<String>,
        replay_time: Option<f64>,
    ) -> Result<JsValue, JsError> {
        let bars = super::bars_from_flat(flat_bars).map_err(|e| JsError::new(&e))?;
        let v = super::run_strategy_with(
            source,
            inputs_json,
            &bars,
            script_context_json,
            props_json.as_deref().unwrap_or(""),
            request_data_json.as_deref().unwrap_or(""),
            replay_time.map(|t| t as i64),
        )
        .map_err(|e| JsError::new(&e))?;
        js_sys::JSON::parse(&v.to_string()).map_err(|_| JsError::new("report is not valid JSON"))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const CROSS: &str = "//@version=6\n\
        strategy(\"T\", initial_capital = 1000)\n\
        len = input.int(2, \"Length\")\n\
        if close > ta.sma(close, len)\n    strategy.entry(\"L\", strategy.long, qty = 1)\n\
        if close < ta.sma(close, len)\n    strategy.close(\"L\")\n";

    fn flat() -> Vec<f64> {
        let closes = [100.0, 102.0, 104.0, 103.0, 99.0, 98.0, 101.0, 103.0];
        let mut out = Vec::new();
        for (i, c) in closes.iter().enumerate() {
            let o = if i == 0 { *c } else { closes[i - 1] };
            out.extend([
                (i as f64) * 86_400_000.0,
                o,
                o.max(*c) + 0.5,
                o.min(*c) - 0.5,
                *c,
                1000.0,
            ]);
        }
        out
    }

    fn run(props: &str, inputs: &str, ctx: &str) -> Value {
        run_strategy(CROSS, inputs, &bars_from_flat(&flat()).unwrap(), ctx, props).unwrap()
    }

    #[test]
    fn flat_bars() {
        let b = bars_from_flat(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]).unwrap();
        assert_eq!((b[0].time, b[0].open, b[0].volume), (1, 2.0, 6.0));
        assert!(bars_from_flat(&[1.0; 7]).is_err());
        assert!(bars_from_flat(&[]).unwrap().is_empty());
    }

    #[test]
    fn report_json_shape() {
        let v = run("", "", "");
        assert_eq!(v["ok"], json!(true));
        let r = &v["report"];
        // close > sma(2) on bar 1 (102 > 101): long at bar 2's open (102); 103 < 103.5 on
        // bar 3: closed at bar 4's open (103); 101 > 99.5 on bar 6: long again at bar 7's
        // open (101).
        let trades = r["trades"].as_array().unwrap();
        assert_eq!(trades.len(), 2);
        assert_eq!(trades[0]["entryPrice"], json!(102.0));
        assert_eq!(trades[0]["exitPrice"], json!(103.0));
        assert_eq!(trades[0]["profit"], json!(1.0));
        assert_eq!(trades[0]["exitId"], json!("Close L"));
        assert_eq!(trades[1]["open"], json!(true));
        assert_eq!(trades[1]["exitPrice"], Value::Null);
        assert_eq!(r["performance"]["all"]["netProfit"], json!(1.0));
        // No losing trade: the profit factor is undefined.
        assert_eq!(r["performance"]["all"]["profitFactor"], Value::Null);
        assert_eq!(r["performance"]["long"]["totalClosedTrades"], json!(1));
        assert_eq!(r["performance"]["short"]["avgTrade"], Value::Null);
        assert_eq!(r["fills"].as_array().unwrap().len(), 3);
        assert_eq!(r["fills"][0]["side"], json!("buy"));
        assert_eq!(r["equity"].as_array().unwrap().len(), 8);
        assert_eq!(r["props"]["initialCapital"], json!(1000.0));
        assert_eq!(r["props"]["defaultQtyType"], json!("fixed"));
    }

    #[test]
    fn props_inputs_and_context_overrides() {
        let v = run(
            r#"{"initialCapital": 5000, "commissionType": "cash_per_order", "commissionValue": 1}"#,
            "",
            "",
        );
        let r = &v["report"];
        assert_eq!(r["initialCapital"], json!(5000.0));
        // 1 - 2 x 1 of commission.
        assert_eq!(r["trades"][0]["profit"], json!(-1.0));
        // Length 1: close > close is never true, so there are no trades.
        let v = run("", r#"{"0": 1}"#, "");
        assert!(v["report"]["trades"].as_array().unwrap().is_empty());
        let v = run(
            "",
            "",
            r#"{"ticker": "AAPL", "type": "stock", "currency": "USD"}"#,
        );
        assert_eq!(v["ok"], json!(true));
    }

    #[test]
    fn errors() {
        let bars = bars_from_flat(&flat()).unwrap();
        // Compile error.
        let v = run_strategy(
            "//@version=6\nstrategy(\"x\")\nplot(nope)\n",
            "",
            &bars,
            "",
            "",
        )
        .unwrap();
        assert_eq!(v["ok"], json!(false));
        assert_eq!(v["diagnostics"][0]["line"], json!(3));
        // An indicator is not a strategy.
        let v = run_strategy(
            "//@version=6\nindicator(\"x\")\nplot(close)\n",
            "",
            &bars,
            "",
            "",
        )
        .unwrap();
        assert!(
            v["diagnostics"][0]["message"]
                .as_str()
                .unwrap()
                .contains("Not a strategy")
        );
        // Runtime error.
        let v = run_strategy(
            "//@version=6\nstrategy(\"x\")\nplot(close[bar_index * 10000])\n",
            "",
            &bars,
            "",
            "",
        )
        .unwrap();
        assert_eq!(v["ok"], json!(false));
        assert!(v["diagnostics"][0]["barIndex"].is_i64());
        // Host bugs are errors.
        assert!(run_strategy(CROSS, "{", &bars, "", "").is_err());
        assert!(run_strategy(CROSS, "", &bars, "[", "").is_err());
        assert!(run_strategy(CROSS, "", &bars, "", "[1]").is_err());
        assert!(run_strategy(CROSS, "", &bars, "", r#"{"pyramiding": "x"}"#).is_err());
    }

    #[test]
    fn a_replay_hides_requested_bars_of_the_future() {
        // Enters at the requested daily close; day n closes at price n.
        let src = "//@version=6\nstrategy(\"T\")\n\
            d = request.security(\"X:B\", \"1D\", close, lookahead = barmerge.lookahead_on)\n\
            if barstate.isfirst\n    strategy.entry(\"L\", strategy.long, comment = str.tostring(nz(d, -1)))\n";
        const HOUR: i64 = 3_600_000;
        let bars: Vec<Bar> = (24..30)
            .map(|h| Bar {
                time: h * HOUR,
                open: 1.0,
                high: 1.0,
                low: 1.0,
                close: 1.0,
                volume: 1.0,
            })
            .collect();
        let days: Vec<f64> = (0..5)
            .flat_map(|d| [(d * 24 * HOUR) as f64, 1.0, 9.0, 0.0, d as f64, 1.0])
            .collect();
        let data = json!({ "series": [{ "symbol": "X:B", "timeframe": "1D", "bars": days }] });
        let run = |replay| {
            let ctx = r#"{"ticker":"A","prefix":"X","timeframe":"60"}"#;
            let v = run_strategy_with(src, "", &bars, ctx, "", &data.to_string(), replay).unwrap();
            v["report"]["trades"][0]["entryComment"].clone()
        };
        assert_eq!(run(None), "1", "look-ahead shows the day's close");
        assert_eq!(run(Some(30 * HOUR)), "0", "that day is still open");
    }

    #[test]
    fn builtin_strategies_run() {
        let bars = bars_from_flat(&flat()).unwrap();
        for s in candela_pine::builtin_scripts()
            .iter()
            .filter(|s| s.category == "Strategies")
        {
            let v = run_strategy(s.source, "", &bars, "", "").unwrap();
            assert_eq!(v["ok"], json!(true), "{}", s.id);
        }
    }
}
