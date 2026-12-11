//! `json_get_str(text, key)` (#951, D-152): one property of a JSON
//! object, as text, for the properties the `events` view has no column
//! for (`json_get_str(properties, 'plan_tier')`).
//!
//! The key is the property's exact name (`'$utm_medium'`), not a path.
//! A string reads as itself, a number or a boolean as its JSON text, an
//! object or an array as compact JSON; a missing key, a JSON `null`, a
//! text that is not an object, and an input over the bounds below read
//! NULL. Every row parses its text: the query's time and memory limits
//! bound the work, like any other function.

use std::sync::Arc;

use datafusion::logical_expr::ScalarUDF;
use serde_json::{Map, Value};

use crate::functions::udf;

/// The function's SQL name.
pub(crate) const NAME: &str = "json_get_str";

/// Longest text read: the capture limit on `properties` (64 KiB).
const MAX_TEXT: usize = 64 * 1024;
/// Longest key read.
const MAX_KEY: usize = 200;

/// The function, for a query context.
pub(crate) fn json_get_str_udf() -> ScalarUDF {
    udf(
        NAME,
        2,
        Arc::new(|args: &[Option<&str>], out: &mut String| match args {
            [Some(text), Some(key)] => get(text, key, out),
            _ => false,
        }),
    )
}

/// Write property `key` of the object `text` into `out`, or return
/// `false` for NULL.
fn get(text: &str, key: &str, out: &mut String) -> bool {
    if text.len() > MAX_TEXT || key.len() > MAX_KEY {
        return false;
    }
    let Ok(mut obj) = serde_json::from_str::<Map<String, Value>>(text) else {
        return false;
    };
    match obj.remove(key) {
        None | Some(Value::Null) => false,
        Some(Value::String(s)) => {
            out.push_str(&s);
            true
        }
        Some(v) => {
            out.push_str(&v.to_string());
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str, key: &str) -> Option<String> {
        let mut out = String::new();
        get(text, key, &mut out).then_some(out)
    }

    #[test]
    fn reads_one_property_and_null_for_the_rest() {
        let p = r#"{"$device":"phone","$sw":390,"n":null,"o":{"a":1}}"#;
        assert_eq!(read(p, "$device").as_deref(), Some("phone"));
        assert_eq!(read(p, "$sw").as_deref(), Some("390"));
        assert_eq!(read(p, "o").as_deref(), Some(r#"{"a":1}"#));
        assert_eq!(read(p, "n"), None);
        assert_eq!(read(p, "missing"), None);
        assert_eq!(read("not json", "$device"), None);
        assert_eq!(read("[1,2]", "0"), None);
    }

    #[test]
    fn oversized_input_reads_null() {
        let big = format!(r#"{{"k":"{}"}}"#, "x".repeat(MAX_TEXT));
        assert_eq!(read(&big, "k"), None);
        assert_eq!(read(r#"{"k":"v"}"#, &"k".repeat(MAX_KEY + 1)), None);
    }
}
