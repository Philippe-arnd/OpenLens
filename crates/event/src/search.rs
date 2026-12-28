//! `$search` (#1104, D-220): a search in the app and how many results it
//! gave.
//!
//! One event per search, from the browser SDK's `openlens.search()` or a
//! plain event: `$results` (a whole number, 0 or more) and, only when
//! nothing was found, `$text`, what the person searched for. The text of a
//! search that found something is never kept: nothing reads it. The plain
//! names `query`, `text` and `results` are folded into those. Any other plain
//! property is dropped: under another name it could hold the text.
//!
//! The text is personal data, handled like a feedback's (D-116): cut here,
//! its secrets masked, removed from the files after
//! [`crate::feedback::TEXT_DAYS`] and erased with the person.

use serde_json::{Map, Value};

use crate::feedback::{TEXT, clean_text};
use crate::secrets;

/// How many results the search gave.
pub const RESULTS: &str = "$results";
/// Longest search text kept, in characters (longer texts are cut).
pub const MAX_CHARS: usize = 200;

/// A count of results (a whole number, or a string holding one).
fn count(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// Clean the properties of a `$search` in place: a valid number of results
/// is kept, the text only when that number is 0, and of the rest only the
/// SDKs' own properties, whose names start with `$`.
pub fn clean(props: &mut Map<String, Value>) {
    let mut text = None;
    for k in [TEXT, "$query", "query", "text"] {
        let v = props.remove(k);
        text = text.or(v);
    }
    let named = props.remove(RESULTS);
    let plain = props.remove("results");
    props.retain(|k, _| k.starts_with('$'));
    let Some(n) = named.or(plain).as_ref().and_then(count) else {
        return;
    };
    props.insert(RESULTS.into(), Value::from(n));
    if n > 0 {
        return;
    }
    if let Some(s) = text.as_ref().and_then(Value::as_str) {
        let whole = clean_text(s);
        let cut: String = secrets::mask(&whole).chars().take(MAX_CHARS).collect();
        let cut = cut.trim_end();
        if !cut.is_empty() {
            props.insert(TEXT.into(), Value::String(cut.to_owned()));
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn cleaned(v: Value) -> Map<String, Value> {
        let mut p = v.as_object().cloned().unwrap_or_default();
        clean(&mut p);
        p
    }

    #[test]
    fn only_a_search_with_no_result_keeps_its_text() {
        let none = cleaned(json!({"query": " export\nto pdf ", "results": "0", "$lib": "web"}));
        assert_eq!(none[TEXT], "export to pdf");
        assert_eq!(none[RESULTS], 0);
        assert_eq!(none["$lib"], "web");
        for p in [
            json!({"$text": "secret plan", "$results": 3}),
            json!({"$query": "secret plan"}),
            json!({"text": "secret plan", "$results": -1}),
            json!({"text": "secret plan", "$results": "many"}),
            json!({"q": "secret plan", "$results": 3}),
            json!({"term": "secret plan", "$results": 0}),
        ] {
            let p = Value::Object(cleaned(p)).to_string();
            assert!(!p.contains("secret plan"), "{p}");
        }
    }

    #[test]
    fn a_long_search_is_cut() {
        let p = cleaned(json!({"$text": "é".repeat(3 * MAX_CHARS), "$results": 0}));
        let kept = p[TEXT].as_str().map_or(0, |s| s.chars().count());
        assert!(kept > 0 && kept <= MAX_CHARS, "{kept}");
    }
}
