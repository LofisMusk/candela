//! Trading overlays for the web app: order/position lines and strategy trade markers. The
//! JSON conversions are target-independent and unit-tested natively; on `wasm32` the
//! `CandelaChart` methods are built on them. The TypeScript contract is in
//! `crates/AGENTS.md` (section "TypeScript contract: trading overlays").

use std::collections::HashSet;

use candela_chart::{MarkerKind, TradeMarker, TradeSide, TradingLine, TradingLineEvent};
use serde_json::Value;

/// The items of `json`: an array, or an object holding one under `key`.
fn items(json: &str, key: &str) -> Result<Vec<Value>, String> {
    match serde_json::from_str(json).map_err(|e| e.to_string())? {
        Value::Array(a) => Ok(a),
        Value::Object(mut m) => match m.remove(key) {
            Some(Value::Array(a)) => Ok(a),
            _ => Err(format!("expected an array of {key}")),
        },
        _ => Err(format!("expected an array of {key}")),
    }
}

/// Reads `TradingLineJson[]` (or `{ lines: [...] }`). Every entry must be valid (non-empty
/// unique id, known kind and side, finite price and quantity); otherwise nothing is set and
/// the error names the entry.
pub fn parse_trading_lines(json: &str) -> Result<Vec<TradingLine>, String> {
    let mut seen = HashSet::new();
    items(json, "lines")?
        .into_iter()
        .enumerate()
        .map(|(i, v)| {
            let l: TradingLine =
                serde_json::from_value(v).map_err(|e| format!("lines[{i}]: {e}"))?;
            if l.id.is_empty() {
                return Err(format!("lines[{i}]: empty id"));
            }
            if !seen.insert(l.id.clone()) {
                return Err(format!("lines[{i}]: duplicate id {:?}", l.id));
            }
            if !(l.price.is_finite() && l.qty.is_finite()) {
                return Err(format!("lines[{i}]: price and qty must be finite"));
            }
            Ok(l)
        })
        .collect()
}

/// The lines as `TradingLineJson[]` (a moved line carries its new price until the next
/// `setTradingLines`).
pub fn trading_lines_json(lines: &[TradingLine]) -> Value {
    serde_json::to_value(lines).unwrap_or(Value::Array(Vec::new()))
}

/// `TradingLineEvent[]`: `{ type: "move", id, price } | { type: "cancel", id } |
/// { type: "createBracket", id, kind: "takeProfit" | "stopLoss", price }`.
pub fn events_json(events: &[TradingLineEvent]) -> Value {
    serde_json::to_value(events).unwrap_or(Value::Array(Vec::new()))
}

/// Reads `TradeMarkerJson[]` (or `{ markers: [...] }`). `label` and `qty` are optional.
pub fn parse_trade_markers(json: &str) -> Result<Vec<TradeMarker>, String> {
    items(json, "markers")?
        .into_iter()
        .enumerate()
        .map(|(i, v)| {
            let m: TradeMarker =
                serde_json::from_value(v).map_err(|e| format!("markers[{i}]: {e}"))?;
            if !(m.price.is_finite() && m.qty.is_finite()) {
                return Err(format!("markers[{i}]: price and qty must be finite"));
            }
            Ok(m)
        })
        .collect()
}

/// Converts the strategy report's `fills` (`StrategyFill[]`, or the whole report) into
/// `TradeMarkerJson[]`: a fill that grows the position (or reverses it) is an entry, one
/// that shrinks it an exit; the label is the fill's comment, else its order id.
pub fn markers_from_fills(json: &str) -> Result<Value, String> {
    let fills = items(json, "fills")?;
    let mut out = Vec::with_capacity(fills.len());
    for (i, f) in fills.iter().enumerate() {
        let num = |k: &str| {
            f.get(k)
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("fills[{i}]: missing number {k:?}"))
        };
        let side = match f.get("side").and_then(Value::as_str) {
            Some("buy") => TradeSide::Buy,
            Some("sell") => TradeSide::Sell,
            _ => return Err(format!("fills[{i}]: side must be \"buy\" or \"sell\"")),
        };
        let qty = num("qty")?.abs();
        let after = num("positionAfter")?;
        let before = after - if side == TradeSide::Buy { qty } else { -qty };
        let kind = if after.abs() > before.abs() {
            MarkerKind::Entry
        } else {
            MarkerKind::Exit
        };
        let text = |k: &str| f.get(k).and_then(Value::as_str).unwrap_or_default();
        let label = if text("comment").is_empty() {
            text("id")
        } else {
            text("comment")
        };
        out.push(TradeMarker {
            time: num("time")? as i64,
            price: num("price")?,
            side,
            kind,
            label: label.to_owned(),
            qty,
        });
    }
    serde_json::to_value(out).map_err(|e| e.to_string())
}

#[cfg(target_arch = "wasm32")]
mod bindings {
    use wasm_bindgen::prelude::*;

    use super::*;
    use crate::web::{CandelaChart, js_err, to_js};

    /// Converts the strategy report's fills (or the whole report) into trade markers for
    /// `setTradeMarkers`. Throws for malformed JSON.
    #[wasm_bindgen(js_name = tradeMarkersFromFills)]
    pub fn trade_markers_from_fills(json: &str) -> Result<JsValue, JsError> {
        markers_from_fills(json).map(|v| to_js(&v)).map_err(js_err)
    }

    #[wasm_bindgen]
    impl CandelaChart {
        /// Replaces the order and position lines (`TradingLineJson[]`). Throws for invalid
        /// JSON or entries, leaving the lines unchanged.
        #[wasm_bindgen(js_name = setTradingLines)]
        pub fn set_trading_lines(&mut self, json: &str) -> Result<(), JsError> {
            let lines = parse_trading_lines(json).map_err(js_err)?;
            self.chart.set_trading_lines(lines);
            Ok(())
        }

        /// The lines as last set (a moved line has its new price until the next set).
        #[wasm_bindgen(js_name = tradingLines)]
        pub fn trading_lines(&self) -> JsValue {
            to_js(&trading_lines_json(self.chart.trading_lines()))
        }

        /// User actions on the lines since the last call (take semantics; `[]` if none).
        #[wasm_bindgen(js_name = takeTradingLineEvents)]
        pub fn take_trading_line_events(&mut self) -> JsValue {
            to_js(&events_json(&self.chart.take_trading_line_events()))
        }

        /// The instrument's tick size for snapping dragged lines (`undefined` = from
        /// `setScriptContext`'s `mintick`, else the price precision).
        #[wasm_bindgen(js_name = setTickSize)]
        pub fn set_tick_size(&mut self, tick: Option<f64>) {
            self.chart.set_tick_size(tick);
        }

        /// The tick size in use.
        #[wasm_bindgen(js_name = tickSize)]
        pub fn tick_size(&self) -> f64 {
            self.chart.tick_size()
        }

        /// The id of the trading line (or its label) under (x, y), CSS px.
        #[wasm_bindgen(js_name = tradingLineAt)]
        pub fn trading_line_at(&self, x: f64, y: f64) -> Option<String> {
            self.chart.trading_line_at(x, y).map(str::to_owned)
        }

        /// Replaces the strategy trade markers (`TradeMarkerJson[]`). Throws for invalid
        /// JSON or entries, leaving the markers unchanged.
        #[wasm_bindgen(js_name = setTradeMarkers)]
        pub fn set_trade_markers(&mut self, json: &str) -> Result<(), JsError> {
            let markers = parse_trade_markers(json).map_err(js_err)?;
            self.chart.set_trade_markers(markers);
            Ok(())
        }

        /// Removes all trade markers.
        #[wasm_bindgen(js_name = clearTradeMarkers)]
        pub fn clear_trade_markers(&mut self) {
            self.chart.clear_trade_markers();
        }

        /// Shows or hides the lines from entries to their exits (on by default).
        #[wasm_bindgen(js_name = setTradeMarkerConnectors)]
        pub fn set_trade_marker_connectors(&mut self, on: bool) {
            self.chart.set_trade_marker_connectors(on);
        }

        /// Whether the connecting lines are shown.
        #[wasm_bindgen(js_name = tradeMarkerConnectors)]
        pub fn trade_marker_connectors(&self) -> bool {
            self.chart.trade_marker_connectors()
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub use bindings::trade_markers_from_fills;

#[cfg(test)]
mod tests {
    use candela_chart::{BracketKind, TradingLineKind};
    use serde_json::json;

    use super::*;

    #[test]
    fn lines_round_trip() {
        let json = r#"[
          {"id":"o1","kind":"order","side":"buy","price":64000.5,"qty":0.25,
           "label":"BUY LMT","draggable":true,"cancellable":true},
          {"id":"p1","kind":"position","side":"sell","price":65000,"qty":1,"pnl":-12.5},
          {"id":"tp","kind":"takeProfit","side":"buy","price":60000,"qty":1,"pnl":null},
          {"id":"sl","kind":"stopLoss","side":"buy","price":66000,"qty":1,"extra":1}
        ]"#;
        let lines = parse_trading_lines(json).unwrap();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].kind, TradingLineKind::Order);
        assert_eq!(lines[0].label.as_deref(), Some("BUY LMT"));
        assert!(lines[0].draggable && lines[0].cancellable);
        assert_eq!(lines[1].side, TradeSide::Sell);
        assert_eq!(lines[1].pnl, Some(-12.5));
        assert!(!lines[1].draggable && !lines[1].cancellable, "defaults");
        assert_eq!(lines[2].pnl, None);
        assert_eq!(lines[3].kind, TradingLineKind::StopLoss);
        let out = trading_lines_json(&lines);
        assert_eq!(
            out[0],
            json!({"id":"o1","kind":"order","side":"buy","price":64000.5,"qty":0.25,
                   "label":"BUY LMT","draggable":true,"cancellable":true})
        );
        assert!(out[1].get("label").is_none(), "absent stays absent");
        let wrapped = format!(r#"{{"lines":{json}}}"#);
        assert_eq!(parse_trading_lines(&wrapped).unwrap(), lines);
    }

    #[test]
    fn preview_lines_round_trip() {
        let json = r#"[{"id":"draft:tp","kind":"takeProfit","side":"sell","price":105,
                        "qty":2,"draggable":true,"preview":true,"pnlFrom":100}]"#;
        let lines = parse_trading_lines(json).unwrap();
        assert!(lines[0].preview);
        assert_eq!(lines[0].pnl_from, Some(100.0));
        assert_eq!(lines[0].pnl_at(105.0), Some(10.0));
        let out = trading_lines_json(&lines);
        assert_eq!(out[0]["preview"], json!(true));
        assert_eq!(out[0]["pnlFrom"], json!(100.0));
        let plain =
            parse_trading_lines(r#"[{"id":"a","kind":"order","side":"buy","price":1,"qty":1}]"#)
                .unwrap();
        assert!(!plain[0].preview && plain[0].pnl_from.is_none(), "defaults");
        let out = trading_lines_json(&plain);
        assert!(out[0].get("preview").is_none() && out[0].get("pnlFrom").is_none());
    }

    #[test]
    fn invalid_lines_are_refused() {
        let base = r#"{"id":"a","kind":"order","side":"buy","price":1,"qty":1}"#;
        assert!(parse_trading_lines(&format!("[{base}]")).is_ok());
        for bad in [
            r#"[{"id":"","kind":"order","side":"buy","price":1,"qty":1}]"#.to_owned(),
            r#"[{"id":"a","kind":"limit","side":"buy","price":1,"qty":1}]"#.to_owned(),
            r#"[{"id":"a","kind":"order","side":"long","price":1,"qty":1}]"#.to_owned(),
            r#"[{"id":"a","kind":"order","side":"buy","qty":1}]"#.to_owned(),
            r#"[{"id":"a","kind":"order","side":"buy","price":"1","qty":1}]"#.to_owned(),
            format!("[{base},{base}]"),
            "{}".to_owned(),
            "nope".to_owned(),
        ] {
            assert!(parse_trading_lines(&bad).is_err(), "{bad}");
        }
        let err = parse_trading_lines(&format!("[{base},{base}]")).unwrap_err();
        assert!(err.starts_with("lines[1]"), "{err}");
    }

    #[test]
    fn events_json_shapes() {
        let events = [
            TradingLineEvent::Move {
                id: "o1".into(),
                price: 101.25,
            },
            TradingLineEvent::Cancel { id: "o2".into() },
            TradingLineEvent::CreateBracket {
                id: "p1".into(),
                kind: BracketKind::StopLoss,
                price: 95.0,
            },
        ];
        assert_eq!(
            events_json(&events),
            json!([
                {"type":"move","id":"o1","price":101.25},
                {"type":"cancel","id":"o2"},
                {"type":"createBracket","id":"p1","kind":"stopLoss","price":95.0}
            ])
        );
        assert_eq!(events_json(&[]), json!([]));
    }

    #[test]
    fn markers_parse_with_defaults() {
        let m = parse_trade_markers(
            r#"[{"time":1765152000000,"price":100.5,"side":"buy","kind":"entry","label":"Long","qty":2},
                {"time":1765155600000,"price":101,"side":"sell","kind":"exit"}]"#,
        )
        .unwrap();
        assert_eq!(m[0].time, 1_765_152_000_000);
        assert_eq!(m[0].kind, MarkerKind::Entry);
        assert_eq!((m[1].label.as_str(), m[1].qty), ("", 0.0));
        assert!(parse_trade_markers(r#"{"markers":[]}"#).unwrap().is_empty());
        assert!(parse_trade_markers(r#"[{"time":1,"price":1,"side":"buy"}]"#).is_err());
        assert!(
            parse_trade_markers(r#"[{"time":1.5,"price":1,"side":"buy","kind":"entry"}]"#).is_err()
        );
    }

    #[test]
    fn fills_become_markers() {
        let report = r#"{"fills":[
          {"barIndex":3,"time":1000,"price":10,"side":"buy","id":"Long","comment":"","qty":2,"positionAfter":2},
          {"barIndex":5,"time":2000,"price":12,"side":"sell","id":"Long","comment":"TP","qty":1,"positionAfter":1},
          {"barIndex":7,"time":3000,"price":11,"side":"sell","id":"Short","comment":"","qty":3,"positionAfter":-2}
        ]}"#;
        let v = markers_from_fills(report).unwrap();
        assert_eq!(
            v,
            json!([
                {"time":1000,"price":10.0,"side":"buy","kind":"entry","label":"Long","qty":2.0},
                {"time":2000,"price":12.0,"side":"sell","kind":"exit","label":"TP","qty":1.0},
                {"time":3000,"price":11.0,"side":"sell","kind":"entry","label":"Short","qty":3.0}
            ])
        );
        // The output feeds setTradeMarkers.
        assert_eq!(parse_trade_markers(&v.to_string()).unwrap().len(), 3);
        assert!(markers_from_fills(r#"[{"side":"buy"}]"#).is_err());
    }
}
