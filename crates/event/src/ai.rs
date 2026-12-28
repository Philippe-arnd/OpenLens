//! `$ai_outcome` (#1101, D-221): what became of one answer of an AI
//! feature. The app says it: from the browser, or from its server.
//!
//! - `$outcome`: `shown`, `accepted`, `edited`, `rejected`, `retried` or
//!   `abandoned` (required);
//! - `$about`: the feature, a key of the map (else its page's);
//! - `$prompt_version` and `$model`: short labels, compared one with the
//!   one before;
//! - `$interaction`: an id the app makes for one answer, so its `shown` and
//!   what followed count once.
//!
//! **Never the content.** The properties are a fixed list: a prompt, an
//! answer or any other field is dropped here, whatever its name, and a
//! label holds no space, so no sentence fits in one.

use serde_json::{Map, Value};

use crate::feedback::{ABOUT, key};

/// What became of the answer.
pub const OUTCOME: &str = "$outcome";
/// The version of the prompt, a label.
pub const PROMPT_VERSION: &str = "$prompt_version";
/// The model, a label.
pub const MODEL: &str = "$model";
/// The app's id of one answer.
pub const INTERACTION: &str = "$interaction";
/// The outcome of an answer nobody acted on yet.
pub const SHOWN: &str = "shown";
/// What a person did with an answer.
pub const ACTED: [&str; 5] = ["accepted", "edited", "rejected", "retried", "abandoned"];
/// Longest label kept, in bytes.
pub const MAX_LABEL: usize = 64;

/// The usual fields of an event that are kept: those that become columns
/// (each bounded there).
const COLUMNS: [&str; 8] = [
    "$current_url",
    "$pathname",
    "$role",
    "$account",
    "$plan",
    "$environment",
    "$release",
    "$flags",
];
/// Those that are kept when they are a [`label`].
const LABELS: [&str; 4] = ["$lib", "$lib_version", "$build", "$agent"];

/// `v` as a label: a version or a model's name, letters, digits and
/// `-_.:/@+` only.
fn label(v: &Value) -> Option<String> {
    let s = match v {
        Value::String(s) => s.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    let ok = !s.is_empty()
        && s.len() <= MAX_LABEL
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:/@+".contains(&b));
    ok.then_some(s)
}

/// Clean the properties of a `$ai_outcome` in place: the fields above, the
/// event's usual ones, nothing else. False without one of the six
/// outcomes: the event is then refused.
pub fn clean(props: &mut Map<String, Value>) -> bool {
    let mut all = std::mem::take(props);
    let mut take = |names: [&str; 2]| names.map(|n| all.remove(n)).into_iter().flatten().next();
    let outcome = take([OUTCOME, "outcome"]);
    let about = take([ABOUT, "$feature"]).or_else(|| take(["feature", "about"]));
    let fields = [
        (PROMPT_VERSION, take([PROMPT_VERSION, "prompt_version"])),
        (MODEL, take([MODEL, "model"])),
        (INTERACTION, take([INTERACTION, "interaction"])),
    ];
    let outcome = outcome.as_ref().and_then(Value::as_str).map(str::trim);
    let Some(outcome) = outcome.filter(|o| *o == SHOWN || ACTED.contains(o)) else {
        return false;
    };
    props.insert(OUTCOME.into(), Value::String(outcome.to_owned()));
    if let Some(k) = about.as_ref().and_then(key) {
        props.insert(ABOUT.into(), Value::String(k));
    }
    for (name, v) in fields {
        if let Some(v) = v.as_ref().and_then(label) {
            props.insert(name.into(), Value::String(v));
        }
    }
    for name in COLUMNS {
        if let Some(v) = all.remove(name) {
            props.insert(name.into(), v);
        }
    }
    if all.get("$internal") == Some(&Value::Bool(true)) {
        props.insert("$internal".into(), Value::Bool(true));
    }
    for name in LABELS {
        if let Some(v) = all.remove(name).as_ref().and_then(label) {
            props.insert(name.into(), Value::String(v));
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn cleaned(v: Value) -> Option<Value> {
        let mut p = v.as_object().cloned().unwrap_or_default();
        clean(&mut p).then_some(Value::Object(p))
    }

    #[test]
    fn no_content_survives_whatever_its_field() {
        let p = cleaned(json!({
            "outcome": "edited", "feature": "summary", "prompt_version": "v7", "model": "acme/large-2",
            "interaction": "a1", "$pathname": "/notes", "$lib": "web",
            "prompt": "SECRET one", "answer": "SECRET two", "$text": "SECRET three",
            "messages": [{"content": "SECRET four"}], "$prompt": {"a": "SECRET five"},
            "$variants": "SECRET=six", "note": "SECRET seven",
        }))
        .unwrap_or_default();
        assert!(!p.to_string().contains("SECRET"), "{p}");
        assert_eq!(
            p,
            json!({"$outcome": "edited", "$about": "summary", "$prompt_version": "v7",
                "$model": "acme/large-2", "$interaction": "a1", "$pathname": "/notes", "$lib": "web"})
        );
    }

    #[test]
    fn a_label_holds_no_sentence() {
        let p = cleaned(json!({
            "$outcome": "accepted", "$prompt_version": "You are a helpful assistant",
            "$model": "x".repeat(MAX_LABEL + 1), "$interaction": ["a"],
            "$lib": "my secret text",
        }));
        assert_eq!(p, Some(json!({"$outcome": "accepted"})));
        let p = cleaned(json!({"$outcome": "shown", "$prompt_version": 12}));
        assert_eq!(
            p,
            Some(json!({"$outcome": "shown", "$prompt_version": "12"}))
        );
    }

    #[test]
    fn an_unknown_outcome_is_refused() {
        for bad in [
            json!({}),
            json!({"$outcome": "liked"}),
            json!({"$outcome": 1}),
        ] {
            assert_eq!(cleaned(bad), None);
        }
    }
}
