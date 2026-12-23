//! Comparing JSON by content.

use serde_json::Value;

/// Whether two values say the same: the order of keys does not count, nor whether
/// a number is written `100` or `100.0` (the server changes both).
pub(super) fn json_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a == b || a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| json_equal(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, a)| b.get(key).is_some_and(|b| json_equal(a, b)))
        }
        _ => a == b,
    }
}

/// The same for values that may be absent.
pub(super) fn same(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => json_equal(a, b),
        (None, None) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use serde_json::json;

    use super::*;

    #[test]
    fn compares_content_not_form() {
        let parse = |text: &str| serde_json::from_str::<Value>(text).unwrap();
        assert!(json_equal(
            &parse(r#"{"a":{"x":1,"y":[1,2]},"b":100.0}"#),
            &parse(r#"{"b":100,"a":{"y":[1,2],"x":1}}"#)
        ));
        for (a, b) in [
            (json!([1, 2]), json!([2, 1])),
            (json!({}), json!([])),
            (json!("1"), json!(1)),
            (json!({"a": null}), json!({})),
            (json!(0.1), json!(0.2)),
        ] {
            assert!(!json_equal(&a, &b), "{a} {b}");
        }
        assert!(!same(None, Some(&Value::Null)));
    }
}
