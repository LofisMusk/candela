//! Three-way merge of JSON documents, with the rules of `docs/api-workspace.md`
//! ("Merge") and of the web app (`apps/web/src/sync/merge.ts`).

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

use super::json::same;

type Merge = fn(Option<&Value>, Option<&Value>, Option<&Value>) -> Option<Value>;
/// Whether a member stays that one side does not have: its key, what it was in
/// `base`, the member, and whether the member is `local`'s.
type Stays<'a> = &'a dyn Fn(&str, Option<&Value>, &Value, bool) -> bool;

/// Merges what two sides made of `base`. When both changed a value, `local` wins.
pub(super) fn merge3(
    base: Option<&Value>,
    local: Option<&Value>,
    remote: Option<&Value>,
) -> Option<Value> {
    if let Some(done) = one_side(base, local, remote) {
        return done.cloned();
    }
    if let Some([base, local, remote]) = lists(base, local, remote) {
        // Removed on one side: it stays only if the other one changed it.
        let stays = |_: &str, was: Option<&Value>, member: &Value, _| {
            !was.is_some_and(|was| means_the_same(was, member))
        };
        return Some(merge_lists(base, local, remote, merge3, &stays));
    }
    merge_objects(base, local, remote, merge3).or_else(|| local.cloned())
}

/// `next` as a document: `stored` with what changed since `read`, which is `stored`
/// as the app understands it. A member that was read and is not in `next` goes,
/// however it was stored. What the app could not read stays.
pub(super) fn rewrite(
    read: Option<&Value>,
    next: Option<&Value>,
    stored: Option<&Value>,
) -> Option<Value> {
    if let Some(done) = one_side(read, next, stored) {
        return done.cloned();
    }
    if let Some([read, next, stored]) = lists(read, next, stored) {
        let now: HashSet<_> = member_keys(next).into_iter().collect();
        let gone: HashSet<_> = member_keys(read)
            .into_iter()
            .filter(|key| !now.contains(key))
            .collect();
        // Reading may leave out repetitions; they go with the member they repeat.
        let stays = |key: &str, _: Option<&Value>, _: &Value, ours: bool| {
            let first = key.split('\n').next().unwrap_or(key);
            ours || !(gone.contains(key) || gone.contains(first))
        };
        return Some(merge_lists(read, next, stored, rewrite, &stays));
    }
    merge_objects(read, next, stored, rewrite).or_else(|| next.cloned())
}

/// The result when at most one side changed.
fn one_side<'a>(
    base: Option<&Value>,
    local: Option<&'a Value>,
    remote: Option<&'a Value>,
) -> Option<Option<&'a Value>> {
    if same(local, remote) || same(base, local) {
        Some(remote)
    } else if same(base, remote) {
        Some(local)
    } else {
        None
    }
}

fn merge_objects(
    base: Option<&Value>,
    local: Option<&Value>,
    remote: Option<&Value>,
    merge: Merge,
) -> Option<Value> {
    let (ours, theirs) = (local?.as_object()?, remote?.as_object()?);
    let kind = ours.get("kind");
    // Objects of another kind have other fields: they are one value.
    if !same(kind, theirs.get("kind")) {
        return None;
    }
    let base = base
        .and_then(Value::as_object)
        .filter(|base| same(base.get("kind"), kind));
    let mut out = Map::new();
    for name in theirs.keys().chain(ours.keys()) {
        if out.contains_key(name) {
            continue;
        }
        let was = base.and_then(|base| base.get(name));
        if let Some(value) = merge(was, ours.get(name), theirs.get(name)) {
            out.insert(name.clone(), value);
        }
    }
    Some(Value::Object(out))
}

/// The three as lists of objects, if both sides are.
fn lists<'a>(
    base: Option<&'a Value>,
    local: Option<&'a Value>,
    remote: Option<&'a Value>,
) -> Option<[&'a [Value]; 3]> {
    let of = |value: Option<&'a Value>| {
        let list = value?.as_array()?;
        list.iter().all(Value::is_object).then_some(list.as_slice())
    };
    Some([of(base).unwrap_or_default(), of(local)?, of(remote)?])
}

fn merge_lists(
    base: &[Value],
    local: &[Value],
    remote: &[Value],
    merge: Merge,
    stays: Stays<'_>,
) -> Value {
    let keys = [base, local, remote].map(member_keys);
    let [b, l, r] =
        [(&keys[0], base), (&keys[1], local), (&keys[2], remote)].map(|(keys, list)| {
            keys.iter()
                .map(String::as_str)
                .zip(list)
                .collect::<HashMap<_, _>>()
        });
    let mut kept: HashMap<&str, Value> = HashMap::new();
    for key in keys[1].iter().chain(&keys[2]).map(String::as_str) {
        if kept.contains_key(key) {
            continue;
        }
        let was = b.get(key).copied();
        let member = match (l.get(key).copied(), r.get(key).copied()) {
            (Some(ours), Some(theirs)) => merge(was, Some(ours), Some(theirs)),
            (Some(one), None) if stays(key, was, one, true) => Some(one.clone()),
            (None, Some(one)) if stays(key, was, one, false) => Some(one.clone()),
            _ => None,
        };
        if let Some(member) = member {
            kept.insert(key, member);
        }
    }
    let (first, second) = if reordered(&keys[0], &keys[1]) {
        (&keys[1], &keys[2])
    } else {
        (&keys[2], &keys[1])
    };
    let mut order: Vec<&str> = first
        .iter()
        .map(String::as_str)
        .filter(|key| kept.contains_key(key))
        .collect();
    // Members only the other side has go behind the one they follow there.
    let known: HashSet<&str> = order.iter().copied().collect();
    let mut behind: HashMap<Option<&str>, Vec<&str>> = HashMap::new();
    let mut last = None;
    for key in second.iter().map(String::as_str) {
        if known.contains(key) {
            last = Some(key);
        } else if kept.contains_key(key) {
            behind.entry(last).or_default().push(key);
        }
    }
    let mut sorted = behind.remove(&None).unwrap_or_default();
    for key in order.drain(..) {
        sorted.push(key);
        sorted.extend(behind.remove(&Some(key)).unwrap_or_default());
    }
    sorted
        .into_iter()
        .filter_map(|key| kept.remove(key))
        .collect()
}

/// What the members of a list are recognised by; equal ones are numbered in a
/// second line.
fn member_keys(list: &[Value]) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    list.iter()
        .map(|member| {
            let key = member_key(member);
            let n = seen.entry(key.clone()).or_default();
            *n += 1;
            if *n == 1 {
                key
            } else {
                format!("{key}\n{}", *n - 1)
            }
        })
        .collect()
}

fn member_key(member: &Value) -> String {
    if let Some(uid) = member["uid"].as_str() {
        format!("uid {uid}")
    } else if let Some(id) = member["id"].as_str() {
        format!("id {id}")
    } else if member["type"] == "section" {
        format!("section {}", member["title"])
    } else if let Some(symbol) = member["symbol"].as_str() {
        format!("symbol {symbol}")
    } else {
        member.to_string()
    }
}

/// Whether two members differ at most in defaults that only one of them spells out:
/// apps write them or leave them out, and that is no change by the user.
fn means_the_same(a: &Value, b: &Value) -> bool {
    let (Some(a), Some(b)) = (a.as_object(), b.as_object()) else {
        return same(Some(a), Some(b));
    };
    let without_defaults = |member: &Map<String, Value>| {
        let mut member = member.clone();
        member.retain(|name, value| match name.as_str() {
            "visible" => *value != Value::Bool(true),
            "inputs" => !value.as_object().is_some_and(Map::is_empty),
            // Of a compared symbol; a chart's is an object.
            "scale" => value != "percent",
            _ => true,
        });
        Value::Object(member)
    };
    same(Some(&without_defaults(a)), Some(&without_defaults(b)))
}

/// Whether the members both lists have are in another order.
fn reordered(a: &[String], b: &[String]) -> bool {
    let (in_a, in_b): (HashSet<_>, HashSet<_>) = (a.iter().collect(), b.iter().collect());
    let ours = a.iter().filter(|key| in_b.contains(key));
    let theirs = b.iter().filter(|key| in_a.contains(key));
    !ours.eq(theirs)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use serde_json::json;

    use super::*;

    fn s(symbols: &[&str]) -> Value {
        symbols
            .iter()
            .map(|s| match s.strip_prefix('#') {
                Some(title) => json!({"type": "section", "title": title}),
                None => json!({"type": "symbol", "symbol": s}),
            })
            .collect()
    }

    #[allow(clippy::needless_pass_by_value)]
    fn m(base: Value, local: Value, remote: Value) -> Value {
        merge3(Some(&base), Some(&local), Some(&remote)).unwrap()
    }

    #[allow(clippy::needless_pass_by_value)]
    fn w(read: Value, next: Value, stored: Value) -> Value {
        rewrite(Some(&read), Some(&next), Some(&stored)).unwrap()
    }

    fn base() -> Value {
        s(&["#A", "a1", "a2", "#B", "b1"])
    }

    #[test]
    fn takes_what_only_one_side_changed() {
        assert_eq!(
            m(
                json!({"x": 1, "y": 1}),
                json!({"x": 2, "y": 1}),
                json!({"x": 1, "y": 3})
            ),
            json!({"x": 2, "y": 3})
        );
        assert_eq!(
            m(
                json!({"x": 1, "y": 1}),
                json!({"x": 1}),
                json!({"x": 1, "y": 1, "z": 1})
            ),
            json!({"x": 1, "z": 1})
        );
    }

    #[test]
    fn this_side_wins_when_both_changed_a_value() {
        assert_eq!(
            m(json!({"x": 1}), json!({"x": 2}), json!({"x": 3})),
            json!({"x": 2})
        );
        assert_eq!(
            m(json!(["a"]), json!(["a", "b"]), json!(["c"])),
            json!(["a", "b"])
        );
    }

    #[test]
    fn objects_of_another_kind_are_not_mixed() {
        let atr = json!({"kind": "atr", "length": 14});
        let fixed = json!({"kind": "fixed", "value": 2});
        assert_eq!(
            m(
                atr.clone(),
                fixed.clone(),
                json!({"kind": "atr", "length": 9})
            ),
            fixed
        );
        assert_eq!(m(atr.clone(), atr.clone(), fixed.clone()), fixed);
        assert_eq!(
            m(
                atr,
                json!({"kind": "atr", "length": 9}),
                json!({"kind": "atr", "length": 14, "more": 1})
            ),
            json!({"kind": "atr", "length": 9, "more": 1})
        );
    }

    #[test]
    fn additions_stay_where_they_were_made() {
        let local = s(&["#A", "a1", "mine", "a2", "#B", "b1"]);
        let remote = s(&["#A", "a1", "a2", "#B", "b1", "theirs", "#C", "c1"]);
        let both = s(&["#A", "a1", "mine", "a2", "#B", "b1", "theirs", "#C", "c1"]);
        assert_eq!(m(base(), local.clone(), remote.clone()), both);
        assert_eq!(m(base(), remote.clone(), local), both);
        assert_eq!(
            m(base(), s(&["top", "#A", "a1", "a2", "#B", "b1"]), remote),
            s(&["top", "#A", "a1", "a2", "#B", "b1", "theirs", "#C", "c1"])
        );
    }

    #[test]
    fn removals_count_unless_the_other_side_changed_the_member() {
        assert_eq!(
            m(
                base(),
                s(&["#A", "a2", "#B", "b1"]),
                s(&["#A", "a1", "a2", "#B"])
            ),
            s(&["#A", "a2", "#B"])
        );
        let ind = |uid: &str, length: i64| json!({"uid": uid, "inputs": {"0": length}});
        let was = json!([ind("x", 1), ind("y", 1)]);
        assert_eq!(
            m(
                was.clone(),
                json!([ind("y", 1)]),
                json!([ind("x", 5), ind("y", 1)])
            ),
            json!([ind("x", 5), ind("y", 1)])
        );
        assert_eq!(
            m(was, json!([ind("x", 5), ind("y", 1)]), json!([])),
            json!([ind("x", 5)])
        );
    }

    #[test]
    fn spelling_out_a_default_is_no_change() {
        let was = json!([{"symbol": "a", "color": "red"}, {"uid": "x"}]);
        let full = json!([
            {"symbol": "a", "color": "red", "scale": "percent", "visible": true},
            {"uid": "x", "inputs": {}, "visible": true},
        ]);
        assert_eq!(m(was.clone(), json!([]), full.clone()), json!([]));
        assert_eq!(m(full, json!([]), was.clone()), json!([]));
        let hidden = json!([{"uid": "x", "visible": false}]);
        assert_eq!(m(was, json!([]), hidden.clone()), hidden);
    }

    #[test]
    fn the_order_is_that_of_the_side_that_moved_something() {
        let moved = s(&["#B", "b1", "#A", "a1", "a2"]);
        let added = s(&["#A", "a1", "a2", "new", "#B", "b1"]);
        let both = s(&["#B", "b1", "#A", "a1", "a2", "new"]);
        assert_eq!(m(base(), moved.clone(), added.clone()), both);
        assert_eq!(m(base(), added, moved), both);
    }

    #[test]
    fn lists_that_began_separately_are_joined() {
        let (local, remote) = (s(&["a", "mine"]), s(&["a", "theirs"]));
        assert_eq!(
            merge3(None, Some(&local), Some(&remote)),
            Some(s(&["a", "mine", "theirs"]))
        );
    }

    #[test]
    fn sections_with_one_name_are_told_apart() {
        assert_eq!(
            m(
                s(&["#A", "a1", "#A", "a2"]),
                s(&["#A", "a1", "#A", "a2", "x"]),
                s(&["#A", "a1", "#A"])
            ),
            s(&["#A", "a1", "#A", "x"])
        );
        assert_eq!(
            m(
                s(&["#A", "#A", "#A #1"]),
                s(&["#A", "#A", "#A #1", "x"]),
                s(&["#A", "#A", "#A #1", "y"])
            ),
            s(&["#A", "#A", "#A #1", "x", "y"])
        );
    }

    #[test]
    fn rewriting_removes_what_was_read_and_is_gone() {
        let coloured = json!({"type": "symbol", "symbol": "a", "color": "red"});
        let note = json!({"type": "note", "text": "n"});
        let b = json!({"type": "symbol", "symbol": "b"});
        let stored = json!([coloured, b, note]);
        assert_eq!(
            w(s(&["a", "b"]), s(&["b"]), stored.clone()),
            json!([b, note])
        );
        // Between devices the same difference is a change, and that stays.
        assert_eq!(m(s(&["a", "b"]), s(&["b"]), stored.clone()), stored);
        // Repetitions that reading left out go too.
        let stored = json!([{"type": "symbol", "symbol": "a"}, coloured, b]);
        assert_eq!(w(s(&["a", "b"]), s(&["b"]), stored), json!([b]));
    }

    #[test]
    fn rewriting_changes_only_what_changed() {
        let stored = json!([{"uid": "x", "inputs": {"0": 1, "later": 2}, "pane": 2}, {"uid": "y"}]);
        let read = |n: i64| {
            json!([
                {"uid": "x", "inputs": {"0": n}, "visible": true},
                {"uid": "y", "inputs": {}, "visible": true},
            ])
        };
        assert_eq!(w(read(1), read(1), stored.clone()), stored);
        assert_eq!(
            w(read(1), read(5), stored),
            json!([{"uid": "x", "inputs": {"0": 5, "later": 2}, "pane": 2}, {"uid": "y"}])
        );
    }
}
