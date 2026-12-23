//! Simulated trading in a bar replay: `PracticeAccount`. The TypeScript contract is in
//! `crates/AGENTS.md` (section "TypeScript contract: practice account"); the rules are in
//! `candela_paper::Practice`. The JSON shapes are those of the paper API
//! (`docs/api-paper.md`), so the web app shows both kinds of account with the same code.
//!
//! Bars come in with the replay time, and only those that had closed by it reach the
//! account, whatever the host passes.

use candela_chart::SymInfo;
use candela_chart::replay::bars_known_at;
use candela_model::{Bar, Symbol, TimestampMs};
use candela_paper::{
    AccountConfig, ClosedBar, OrderId, OrderModify, OrderRequest, Practice, SymbolSpec,
    price_from_f64,
};
use candela_pine::bar_close_time;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::api::script_context;

fn parse<T: DeserializeOwned>(json: &str, what: &str) -> Result<T, String> {
    serde_json::from_str(json).map_err(|e| format!("{what}: {e}"))
}

fn to_json(v: impl serde::Serialize) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

/// Reads the account settings (`PaperAccountConfig`); a `null` field means its default, as
/// in the paper API.
pub fn parse_config(json: &str) -> Result<AccountConfig, String> {
    let mut v: Value = parse(json, "account settings")?;
    if let Value::Object(m) = &mut v {
        m.retain(|_, x| !x.is_null());
    }
    serde_json::from_value(v).map_err(|e| format!("account settings: {e}"))
}

/// The end of the trading day a bar opened in: the end of its session, or midnight on a
/// market that never closes (as the server's day orders).
fn day_end(open: TimestampMs, info: &SymInfo) -> Option<TimestampMs> {
    let always = info
        .session
        .parse::<candela_model::Session>()
        .is_ok_and(|s| s.is_always());
    bar_close_time(open, if always { "1D" } else { "1440" }, info)
}

/// The bars that had closed by `time`, with what the account needs to know about them.
fn closed_bars(bars: &[Bar], timeframe: &str, info: &SymInfo, time: TimestampMs) -> Vec<ClosedBar> {
    bars_known_at(bars, timeframe, Some(info), time)
        .iter()
        .filter_map(|&bar| {
            let closed_at = bar_close_time(bar.time, timeframe, info)?;
            Some(ClosedBar {
                bar,
                closed_at,
                day_end: day_end(bar.time, info).unwrap_or(closed_at),
            })
        })
        .collect()
}

/// Shows the account the bars of `symbol` on the chart at the replay `time`.
/// `context_json` is that of `setScriptContext`: the timeframe, the trading hours and
/// `mintick`, the tick size (absent: prices are not rounded).
pub fn advance(
    account: &mut Practice,
    symbol: &str,
    context_json: &str,
    bars: &[Bar],
    time: TimestampMs,
) -> Result<(), String> {
    let symbol: Symbol = symbol.parse().map_err(|e| format!("{symbol}: {e}"))?;
    let (info, timeframe) = script_context(context_json)?;
    let context: Value = parse(context_json, "script context")?;
    let tick_size = context
        .get("mintick")
        .and_then(Value::as_f64)
        .filter(|t| *t > 0.0)
        .and_then(|t| price_from_f64(t, None).ok())
        .map(|t| t.normalize());
    let spec = SymbolSpec {
        tick_size,
        ..SymbolSpec::default()
    };
    // Only the new bars and the one before them: a chart can have many.
    let new = account.seen_until(&symbol).map_or(0, |until| {
        bars.partition_point(|b| b.time < until).saturating_sub(1)
    });
    account
        .advance(
            &symbol,
            spec,
            &closed_bars(&bars[new..], &timeframe, &info, time),
        )
        .map_err(|e| e.to_string())
}

/// `PracticeState`: the fields of a `PaperAccount` plus the last price.
pub fn state_json(account: &Practice) -> Value {
    let engine = account.engine();
    json!({
        "config": to_json(engine.account().config()),
        "summary": to_json(engine.summary()),
        "positions": to_json(engine.positions()),
        "orders": engine.account().orders().map(to_json).collect::<Vec<_>>(),
        "last": to_json(account.last()),
        "used": account.used(),
    })
}

/// The open order `id` (`PaperOrder`), `null` when it is gone.
fn order_json(account: &Practice, id: OrderId) -> Value {
    to_json(account.engine().account().order(id))
}

/// Places an order from a `PaperOrderRequest`; returns the `PaperOrder`.
pub fn place_order(account: &mut Practice, json: &str) -> Result<Value, String> {
    let request: OrderRequest = parse(json, "order")?;
    let id = account.place_order(request).map_err(|e| e.to_string())?;
    Ok(order_json(account, id))
}

/// Changes order `id` as a `PaperOrderModify` says; returns the `PaperOrder`.
pub fn modify_order(account: &mut Practice, id: u64, json: &str) -> Result<Value, String> {
    let modify: OrderModify = parse(json, "order")?;
    let id = OrderId(id);
    account
        .modify_order(id, modify)
        .map_err(|e| e.to_string())?;
    Ok(order_json(account, id))
}

/// Closes the position in `symbol`; returns the market order, `null` without a position.
pub fn close_position(account: &mut Practice, symbol: &str) -> Result<Value, String> {
    let symbol: Symbol = symbol.parse().map_err(|e| format!("{symbol}: {e}"))?;
    let id = account.close_position(&symbol).map_err(|e| e.to_string())?;
    Ok(id.map_or(Value::Null, |id| order_json(account, id)))
}

#[cfg(target_arch = "wasm32")]
mod bindings {
    use super::*;
    use crate::web::{bars_from_flat, js_err, to_js};
    use wasm_bindgen::prelude::*;

    /// The account of one bar replay.
    #[wasm_bindgen]
    pub struct PracticeAccount {
        account: Practice,
    }

    #[wasm_bindgen]
    impl PracticeAccount {
        /// An account with these settings (`PaperAccountConfig`). Throws for invalid ones.
        #[wasm_bindgen(constructor)]
        pub fn new(config_json: &str) -> Result<PracticeAccount, JsError> {
            let config = parse_config(config_json).map_err(js_err)?;
            Ok(Self {
                account: Practice::new(config).map_err(js_err)?,
            })
        }

        /// Other settings. Throws once an order was placed.
        #[wasm_bindgen(js_name = setConfig)]
        pub fn set_config(&mut self, config_json: &str) -> Result<(), JsError> {
            let config = parse_config(config_json).map_err(js_err)?;
            self.account.set_config(config).map_err(js_err)
        }

        /// Shows the account the chart's bars (flat) at the replay time; those it has seen
        /// and those that had not closed are skipped. Throws for bad input and for a bar
        /// with impossible prices, after the other bars were processed.
        #[wasm_bindgen(js_name = advance)]
        pub fn advance(
            &mut self,
            symbol: &str,
            context_json: &str,
            flat: &[f64],
            time: f64,
        ) -> Result<(), JsError> {
            let bars = bars_from_flat(flat)?;
            super::advance(&mut self.account, symbol, context_json, &bars, time as i64)
                .map_err(js_err)
        }

        /// `PracticeState`.
        #[wasm_bindgen(js_name = state)]
        pub fn state(&self) -> JsValue {
            to_js(&state_json(&self.account))
        }

        /// Places a `PaperOrderRequest`; it can fill from the next bar on. Returns the
        /// `PaperOrder`; throws with the reason.
        #[wasm_bindgen(js_name = placeOrder)]
        pub fn place_order(&mut self, json: &str) -> Result<JsValue, JsError> {
            let order = super::place_order(&mut self.account, json);
            order.map(|o| to_js(&o)).map_err(js_err)
        }

        /// Applies a `PaperOrderModify`; returns the `PaperOrder`.
        #[wasm_bindgen(js_name = modifyOrder)]
        pub fn modify_order(&mut self, id: f64, json: &str) -> Result<JsValue, JsError> {
            let order = super::modify_order(&mut self.account, id as u64, json);
            order.map(|o| to_js(&o)).map_err(js_err)
        }

        /// Cancels an open order.
        #[wasm_bindgen(js_name = cancelOrder)]
        pub fn cancel_order(&mut self, id: f64) -> Result<(), JsError> {
            self.account
                .cancel_order(OrderId(id as u64))
                .map_err(js_err)
        }

        /// Closes a position at the next bar; returns the `PaperOrder`, `null` when flat.
        #[wasm_bindgen(js_name = closePosition)]
        pub fn close_position(&mut self, symbol: &str) -> Result<JsValue, JsError> {
            let order = super::close_position(&mut self.account, symbol);
            order.map(|o| to_js(&o)).map_err(js_err)
        }

        /// Cancels every order and closes every position at the last price.
        #[wasm_bindgen(js_name = flatten)]
        pub fn flatten(&mut self) -> Result<(), JsError> {
            self.account.flatten().map_err(js_err)
        }

        /// `PaperFill[]`, oldest first.
        #[wasm_bindgen(js_name = fills)]
        pub fn fills(&self) -> JsValue {
            to_js(&to_json(self.account.fills()))
        }

        /// `PaperEventRecord[]` since the last call, oldest first.
        #[wasm_bindgen(js_name = takeEvents)]
        pub fn take_events(&mut self) -> JsValue {
            to_js(&to_json(self.account.take_events()))
        }

        /// `PracticeReport`.
        #[wasm_bindgen(js_name = report)]
        pub fn report(&self) -> JsValue {
            to_js(&to_json(self.account.report()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_chart::Chart;

    const HOUR: i64 = 3_600_000;
    const CONTEXT: &str = r#"{"ticker":"ABC","prefix":"TEST","timeframe":"60","mintick":0.01}"#;
    const CONFIG: &str = r#"{"currency":"USD","starting_balance":"10000","leverage":"10",
        "commission":{"percent":"0.1","maximum":null},"slippage":null}"#;

    fn account() -> Practice {
        Practice::new(parse_config(CONFIG).unwrap()).unwrap()
    }

    /// Hour bars around `price(hour)`.
    fn bars(hours: std::ops::Range<i64>, price: impl Fn(i64) -> f64) -> Vec<Bar> {
        hours
            .map(|h| {
                let p = price(h);
                Bar {
                    time: h * HOUR,
                    open: p,
                    high: p + 2.0,
                    low: p - 2.0,
                    close: p + 1.0,
                    volume: 1.0,
                }
            })
            .collect()
    }

    /// Everything a host can read from the account.
    fn visible(a: &Practice) -> [Value; 3] {
        [state_json(a), to_json(a.fills()), to_json(a.report())]
    }

    #[test]
    fn json_has_the_shape_of_the_paper_api() {
        let mut a = account();
        let b = bars(0..3, |h| 100.0 + h as f64);
        advance(&mut a, "TEST:ABC", CONTEXT, &b, 2 * HOUR).unwrap();
        let s = state_json(&a);
        assert_eq!(
            s["last"],
            json!({ "symbol": "TEST:ABC", "price": "102.00", "time": 2 * HOUR })
        );
        assert_eq!(s["used"], json!(false));
        let order = place_order(
            &mut a,
            r#"{"symbol":"TEST:ABC","side":"buy","quantity":"2","kind":{"type":"limit","limit_price":"101.504"},
                "time_in_force":"gtc","reduce_only":false,"bracket":{"take_profit":"150","stop_loss":null}}"#,
        )
        .unwrap();
        assert_eq!(
            order["kind"],
            json!({ "type": "limit", "limit_price": "101.50" })
        );
        let order = modify_order(&mut a, 1, r#"{"quantity":"3"}"#).unwrap();
        assert_eq!(order["quantity"], json!("3"));
        advance(&mut a, "TEST:ABC", CONTEXT, &b, 3 * HOUR).unwrap();
        let s = state_json(&a);
        assert_eq!(s["positions"][0]["position"]["quantity"], json!("3"));
        assert_eq!(s["positions"][0]["unrealized_pnl"], json!("4.50"));
        assert_eq!(s["orders"][0]["leg"], json!("take_profit"));
        assert_eq!(
            to_json(a.fills())[0]["fill"]["commission"],
            json!("0.30450")
        );
        let close = close_position(&mut a, "TEST:ABC").unwrap();
        assert_eq!(close["reduce_only"], json!(true));
        assert!(place_order(&mut a, "{}").is_err());
        assert!(modify_order(&mut a, 99, "{}").is_err());
    }

    /// Two markets with the same past and another future, each on a chart in a replay: at
    /// every step everything the user can see of the account is the same, until the bars
    /// that differ have closed.
    #[test]
    fn nothing_depends_on_prices_after_the_replay_time() {
        const NOW: i64 = 20;
        let past = |h: i64| 100.0 + (h % 5) as f64;
        let futures: [fn(i64) -> f64; 2] = [|h| 100.0 + h as f64, |h| 100.0 - h as f64];
        let mut seen: Vec<Vec<[Value; 3]>> = Vec::new();
        for future in futures {
            let all = bars(0..60, |h| if h < NOW { past(h) } else { future(h) });
            let mut chart = Chart::new(800.0, 600.0, 1.0);
            let (info, timeframe) = script_context(CONTEXT).unwrap();
            chart.set_script_context(info, &timeframe);
            chart.start_replay(10 * HOUR);
            chart.set_bars(all.clone());
            let mut a = account();
            let mut log = Vec::new();
            for hour in 10..=NOW {
                let time = chart.replay().unwrap().time;
                assert_eq!(time, hour * HOUR);
                // What the web app passes, and what it must not matter that it passes.
                advance(&mut a, "TEST:ABC", CONTEXT, chart.source_bars(), time).unwrap();
                advance(&mut a, "TEST:ABC", CONTEXT, &all, time).unwrap();
                let order = match hour {
                    12 | NOW => r#"{"type":"market"}"#,
                    14 => r#"{"type":"limit","limit_price":"99"}"#,
                    16 => r#"{"type":"stop","stop_price":"104.5"}"#,
                    _ => "",
                };
                if !order.is_empty() {
                    let json = format!(
                        r#"{{"symbol":"TEST:ABC","side":"buy","quantity":"1","kind":{order},
                            "bracket":{{"take_profit":"110","stop_loss":"90"}}}}"#
                    );
                    place_order(&mut a, &json).unwrap();
                }
                log.push(visible(&a));
                if hour < NOW {
                    assert!(chart.step_replay());
                }
            }
            assert_eq!(a.fills().len(), 3);
            // The order of the last step fills at the open of the next bar.
            chart.step_replay();
            let time = chart.replay().unwrap().time;
            advance(&mut a, "TEST:ABC", CONTEXT, chart.source_bars(), time).unwrap();
            let open = to_json(a.fills())[3]["fill"]["price"].clone();
            assert_eq!(open, json!(format!("{:.2}", future(NOW))));
            seen.push(log);
        }
        assert_eq!(seen[0], seen[1]);
    }

    #[test]
    fn day_orders_end_with_the_session() {
        let info = |session: &str| SymInfo {
            timezone: "America/New_York".into(),
            session: session.into(),
            ..SymInfo::default()
        };
        // Tuesday, 2 January 2024, 10:00 in New York; closing at 16:00.
        let ten = 1_704_153_600_000 + 15 * HOUR;
        assert_eq!(day_end(ten, &info("0930-1600:23456")), Some(ten + 6 * HOUR));
        // Futures from 18:00 to 17:00 on the next day.
        assert_eq!(
            day_end(ten + 9 * HOUR, &info("1800-1700:23456")),
            Some(ten + 31 * HOUR)
        );
        assert_eq!(day_end(ten, &info("24x7")), Some(ten + 14 * HOUR));
    }
}
