//! The drawings of a symbol between its document (`docs/api-drawings.md`) and the chart.

use std::collections::HashMap;

use candela_chart::drawings::Drawing;
use serde_json::{Map, Value};

/// The drawings of one symbol as stored, and what the chart made of them.
#[derive(Default)]
pub struct Board {
    entries: Vec<Entry>,
}

struct Entry {
    stored: Value,
    /// `None`: a kind or a format this version does not know.
    shown: Option<Drawing>,
}

impl Board {
    pub fn read(stored: Vec<Value>) -> Self {
        let entry = |stored: Value| Entry {
            shown: Drawing::from_json_value(stored.clone())
                .ok()
                .filter(|d| !d.id.is_empty()),
            stored,
        };
        Self {
            entries: stored.into_iter().map(entry).collect(),
        }
    }

    /// The drawings for the chart.
    pub fn shown(&self) -> Vec<Drawing> {
        let shown = self.entries.iter().filter_map(|e| e.shown.as_ref());
        shown.cloned().collect()
    }

    /// How many drawings there are that the chart cannot show.
    pub fn unknown(&self) -> usize {
        self.entries.iter().filter(|e| e.shown.is_none()).count()
    }

    /// Takes over what the user made of [`Board::shown`] and returns what to store. Only what
    /// they changed differs from before: a drawing that is merely written in another way would
    /// count as their change and win over one made elsewhere.
    pub fn update(&mut self, now: &[Drawing]) -> Vec<Value> {
        let mut left: HashMap<&str, &Drawing> = now.iter().map(|d| (d.id.as_str(), d)).collect();
        self.entries.retain_mut(|entry| {
            let Some(before) = &mut entry.shown else {
                return true;
            };
            let Some(after) = left.remove(before.id.as_str()) else {
                return false;
            };
            if *after != *before {
                let change = (before.to_json_value(), after.to_json_value());
                apply(&mut entry.stored, &change.0, &change.1);
                *before = after.clone();
            }
            true
        });
        let new = now.iter().filter(|d| left.contains_key(d.id.as_str()));
        self.entries.extend(new.map(|d| Entry {
            stored: d.to_json_value(),
            shown: Some(d.clone()),
        }));
        self.entries.iter().map(|e| e.stored.clone()).collect()
    }
}

/// Makes the change `before` → `after` to `stored`, which can have more in it.
fn apply(stored: &mut Value, before: &Value, after: &Value) {
    match (stored, before, after) {
        (_, before, after) if before == after => {}
        (Value::Object(stored), Value::Object(before), Value::Object(after)) => {
            stored.retain(|name, _| after.contains_key(name) || !before.contains_key(name));
            for (name, new) in after {
                member(stored, name, before.get(name), new);
            }
        }
        (Value::Array(stored), Value::Array(before), Value::Array(after))
            if stored.len() == before.len() && before.len() == after.len() =>
        {
            for ((stored, before), after) in stored.iter_mut().zip(before).zip(after) {
                apply(stored, before, after);
            }
        }
        (stored, _, after) => *stored = after.clone(),
    }
}

fn member(stored: &mut Map<String, Value>, name: &str, before: Option<&Value>, after: &Value) {
    match (stored.get_mut(name), before) {
        (_, Some(before)) if before == after => {}
        (Some(stored), Some(before)) => apply(stored, before, after),
        _ => {
            stored.insert(name.to_owned(), after.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use serde_json::json;

    use super::*;

    fn line(id: &str, price: i64) -> Value {
        json!({ "id": id, "kind": "horizontal_line", "points": [{ "time": 1, "price": price }] })
    }

    fn stored() -> Vec<Value> {
        vec![
            line("a", 10),
            json!({ "id": "new kind", "kind": "hologram", "points": [], "deep": [1] }),
            json!({ "id": "new format", "version": 2, "shape": "?" }),
            json!({
                "id": "b", "kind": "trend_line", "future": { "x": 1 },
                "points": [{ "time": 1, "price": 1, "snap": "high" }, { "time": 2, "price": 2 }],
                "style": { "color": "#112233FF", "glow": 3 },
            }),
        ]
    }

    #[test]
    fn what_nobody_touched_is_stored_as_it_was() {
        let mut board = Board::read(stored());
        let shown = board.shown();
        let ids: Vec<_> = shown.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(board.unknown(), 2);
        assert_eq!(board.update(&shown), stored());
    }

    #[test]
    fn only_the_change_is_written() {
        let mut board = Board::read(stored());
        let mut now = board.shown();
        now[1].points[0].price = 5.5;
        now[1].style.color = None;
        now[1].style.width = 3.0;
        let mut expected = stored();
        expected[3]["points"][0]["price"] = json!(5.5);
        expected[3]["style"] = json!({ "glow": 3, "width": 3.0 });
        assert_eq!(board.update(&now), expected);
        // The next change is one of this.
        now[1].locked = true;
        expected[3]["locked"] = json!(true);
        assert_eq!(board.update(&now), expected);
        // Back again: what it says now, not what was missing before.
        now[1].locked = false;
        expected[3]["locked"] = json!(false);
        assert_eq!(board.update(&now), expected);
    }

    #[test]
    fn creates_and_deletes() {
        let mut board = Board::read(stored());
        let mut now = board.shown();
        let mut copy = now.remove(0);
        copy.id = "c".into();
        now.push(copy.clone());
        let after = board.update(&now);
        assert_eq!(after[..3], stored()[1..]);
        assert_eq!(after[3], copy.to_json_value());
        // Everything the chart has is gone, the rest is not.
        assert_eq!(board.update(&[]), stored()[1..3]);
    }

    #[test]
    fn another_number_of_points_replaces_them() {
        let path = |n: i64| {
            let points: Vec<_> = (0..n).map(|i| json!({ "time": i, "price": i })).collect();
            json!({ "id": "p", "kind": "path", "points": points, "x": 1 })
        };
        let mut board = Board::read(vec![path(3)]);
        let now = Board::read(vec![path(5)]).shown();
        let after = &board.update(&now)[0];
        assert_eq!(after["points"].as_array().unwrap().len(), 5);
        assert_eq!(after["x"], 1);
    }
}
