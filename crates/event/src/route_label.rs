//! The label an app gives a request (#1239, D-321): one more dimension of
//! its route stats, such as `token`, `web` or `mcp:list_tasks`. It names a
//! kind of caller or of call, never a person: a label that may be an
//! address, an id, a sentence or a secret is stored as [`OTHER`], so its
//! requests still count. The Node SDK has the same rule
//! (`sdk/node/src/labels.js`); this one also holds for any other sender,
//! such as an app's own OpenTelemetry.

use std::borrow::Cow;

use serde_json::{Map, Value};

/// The label of a data point of the route stats; absent without one.
pub const LABEL: &str = "$request_label";
/// The same on a data point of OpenTelemetry's
/// `http.server.request.duration` (D-355): an attribute the app adds.
pub const OTLP_LABEL: &str = "openlens.label";
/// What counts together: a label not kept as it was sent, and those past
/// the most that are kept.
pub const OTHER: &str = "(other)";
/// Longest label, in bytes.
pub const MAX_LABEL: usize = 64;

/// Keep the label of `props` when it is one, else [`OTHER`]. Nothing and an
/// empty text are no label.
pub(crate) fn clean(props: &mut Map<String, Value>) {
    let label = match props.get(LABEL) {
        None => return,
        Some(Value::Null) => None,
        Some(Value::String(s)) if s.trim().is_empty() => None,
        Some(Value::String(s)) if is_label(s.trim()) => Some(s.trim().to_owned()),
        Some(_) => Some(OTHER.to_owned()),
    };
    match label {
        Some(l) => props.insert(LABEL.to_owned(), Value::String(l)),
        None => props.remove(LABEL),
    };
}

/// Letters, digits and `-_.:/`, and no part between `:` and `/` that is an
/// id or a secret.
fn is_label(s: &str) -> bool {
    s.len() <= MAX_LABEL
        && s.bytes()
            .all(|b| is_word(b) || matches!(b, b'.' | b':' | b'/'))
        && !s
            .split([':', '/'])
            .any(|part| is_id(part) || matches!(crate::secrets::mask(part), Cow::Owned(_)))
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')
}

/// A number, a UUID or a hash, a token: what the SDK takes for an id in a
/// route, and not for a word.
fn is_id(part: &str) -> bool {
    let all = |ok: fn(u8) -> bool| part.bytes().all(ok);
    part.bytes().any(|b| b.is_ascii_digit())
        && (all(|b| b.is_ascii_digit())
            || part.len() >= 16 && all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f' | b'-'))
            || part.len() >= 20 && all(|b| b.is_ascii_alphanumeric())
            || part.len() >= 16 && all(is_word) && part.bytes().any(|b| b.is_ascii_uppercase()))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn cleaned(label: Value) -> Option<Value> {
        let mut props = Map::from_iter([(LABEL.to_owned(), label), ("count".into(), 1.into())]);
        clean(&mut props);
        assert_eq!(props.get("count"), Some(&Value::from(1)));
        props.remove(LABEL)
    }

    #[test]
    fn a_label_that_names_a_kind_of_call_is_kept() {
        let longest = "a".repeat(MAX_LABEL);
        for good in [
            "token",
            "web",
            "mcp:list_tasks",
            "v2",
            "partner/acme",
            "GraphQL.Query",
            OTHER,
        ]
        .into_iter()
        .chain([longest.as_str()])
        {
            assert_eq!(cleaned(json!(good)), Some(json!(good)), "{good}");
        }
        assert_eq!(cleaned(json!(" web ")), Some(json!("web")));
        for none in [json!(null), json!(""), json!("  ")] {
            assert_eq!(cleaned(none.clone()), None, "{none}");
        }
    }

    #[test]
    fn a_label_that_may_be_a_person_or_a_secret_is_not_stored() {
        let address = format!("jane{}example.com", char::from(64));
        let tokens = ["ghp", "sk_live"].map(|kind| format!("{kind}_4bqxyzklmnpq1234"));
        let too_long = "a".repeat(MAX_LABEL + 1);
        for bad in [
            address.as_str(),
            too_long.as_str(),
            "Jane Doe",
            "user:42",
            "org/7f3b8c1e-0d4a-4c55-9d1e-2b7a1c9e0f11",
            "4bf92f3577b34da6a3ce929d0e0e4736",
            "a\nb",
            "é",
        ]
        .into_iter()
        .chain(tokens.iter().map(String::as_str))
        {
            assert_eq!(cleaned(json!(bad)), Some(json!(OTHER)), "{bad}");
        }
        for odd in [json!(42), json!(true), json!(["web"]), json!({"a": 1})] {
            assert_eq!(cleaned(odd.clone()), Some(json!(OTHER)), "{odd}");
        }
    }
}
