//! Bar replay for the web app. The TypeScript contract is in `crates/AGENTS.md` (section
//! "TypeScript contract: bar replay"); the rules are in `candela_chart::replay`.

use candela_chart::ReplayState;
use serde_json::{Value, json};

/// `ReplayStateJson`: `{ time, canStep, waiting }`.
pub fn state_json(s: &ReplayState) -> Value {
    json!({ "time": s.time, "canStep": s.can_step, "waiting": s.waiting })
}

#[cfg(target_arch = "wasm32")]
mod bindings {
    use super::*;
    use crate::web::{CandelaChart, to_js};
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    impl CandelaChart {
        /// Starts a replay at `time` (UTC ms) or moves the running one there.
        #[wasm_bindgen(js_name = startReplay)]
        pub fn start_replay(&mut self, time: f64) {
            self.chart.start_replay(time as i64);
        }

        /// Follows another chart's replay to a later `time` (UTC ms), bar by bar.
        #[wasm_bindgen(js_name = followReplay)]
        pub fn follow_replay(&mut self, time: f64) {
            self.chart.follow_replay(time as i64);
        }

        /// Back to the present, with everything that came in meanwhile.
        #[wasm_bindgen(js_name = stopReplay)]
        pub fn stop_replay(&mut self) {
            self.chart.stop_replay();
        }

        /// The running replay (`ReplayStateJson`); `undefined` without one.
        #[wasm_bindgen(js_name = replay)]
        pub fn replay(&self) -> JsValue {
            self.chart
                .replay()
                .map_or(JsValue::UNDEFINED, |s| to_js(&state_json(&s)))
        }

        /// Shows the next bar; `false` when there is none (yet).
        #[wasm_bindgen(js_name = stepReplay)]
        pub fn step_replay(&mut self) -> bool {
            self.chart.step_replay()
        }

        /// Where a replay has to start so that the bar at `x` (CSS px) is its last one.
        #[wasm_bindgen(js_name = replayTimeAt)]
        pub fn replay_time_at(&self, x: f64) -> Option<f64> {
            self.chart.replay_time_at(x).map(|t| t as f64)
        }

        /// While the user picks the start: dims the bars after the one under the pointer.
        #[wasm_bindgen(js_name = setPickingReplay)]
        pub fn set_picking_replay(&mut self, picking: bool) {
            self.chart.set_picking_replay(picking);
        }

        /// The symbol's bars that are on the chart (flat): in a replay without later ones.
        #[wasm_bindgen(js_name = sourceBars)]
        pub fn source_bars(&self) -> Vec<f64> {
            self.chart
                .source_bars()
                .iter()
                .flat_map(|b| [b.time as f64, b.open, b.high, b.low, b.close, b.volume])
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_names_match_the_contract() {
        let v = state_json(&ReplayState {
            time: 5,
            can_step: true,
            waiting: false,
        });
        assert_eq!(v, json!({ "time": 5, "canStep": true, "waiting": false }));
    }
}
