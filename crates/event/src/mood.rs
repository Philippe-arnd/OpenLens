//! The mood check (#1083, D-177): one question, "how is it going?", with
//! three answers, asked by the browser SDK at most once every 30 days per
//! browser while the project has it on.
//!
//! Two events. `$mood_shown` when the prompt shows, so the share who
//! answer is known. `$mood` when the person answers: `$level` (1 not
//! great, 2 okay, 3 great), an optional `$text` after *not great*, and
//! `$after`, the success event the prompt followed, if it followed one.
//! Closing the prompt sends nothing more. Like a feedback (D-116), the
//! feature is a property (`$about`), never the `feature` column, so an
//! answer is no use of a feature; the text is cut here, removed from the
//! files after [`crate::feedback::TEXT_DAYS`] and erased with the person.

use serde_json::{Map, Value};

use crate::feedback::{ABOUT, TEXT, clean_text, key};

/// The answer: 1 (not great), 2 (okay) or 3 (great).
pub const LEVEL: &str = "$level";
/// The success event the prompt followed, if it followed one.
pub const AFTER: &str = "$after";
/// The levels, from *not great* to *great*.
pub const LEVELS: std::ops::RangeInclusive<i64> = 1..=3;
/// Longest event name kept in [`AFTER`], in bytes.
const MAX_EVENT: usize = 200;

/// A level from 1 to 3 (an integer, or a string holding one).
fn level(v: &Value) -> Option<i64> {
    let n = match v {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }?;
    LEVELS.contains(&n).then_some(n)
}

/// An event name as sent: not empty, bounded, no control character.
fn event_name(v: &Value) -> Option<String> {
    let s = v.as_str()?.trim();
    let ok = !s.is_empty() && s.len() <= MAX_EVENT && !s.chars().any(char::is_control);
    ok.then(|| s.to_owned())
}

/// Clean the properties of a `$mood` (`answer`) or a `$mood_shown` in
/// place. An answer keeps its level and its cleaned text; a shown prompt
/// keeps neither. Both keep a valid `$after` and feature key (`$about`,
/// or `$feature` moved there). False when an answer has no level from 1
/// to 3: the event is then refused.
pub fn clean(props: &mut Map<String, Value>, answer: bool) -> bool {
    let text = props
        .remove(TEXT)
        .as_ref()
        .and_then(Value::as_str)
        .map(clean_text)
        .filter(|t| !t.is_empty());
    let level = props.remove(LEVEL).as_ref().and_then(level);
    let after = props.remove(AFTER).as_ref().and_then(event_name);
    // `$feature` would make it a use of the feature: it is the subject.
    let column = props.remove("$feature");
    let about = props.remove(ABOUT).or(column).as_ref().and_then(key);
    if answer {
        let Some(l) = level else {
            return false;
        };
        props.insert(LEVEL.into(), Value::from(l));
        if let Some(t) = text {
            props.insert(TEXT.into(), Value::String(t));
        }
    }
    if let Some(a) = after {
        props.insert(AFTER.into(), Value::String(a));
    }
    if let Some(k) = about {
        props.insert(ABOUT.into(), Value::String(k));
    }
    true
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn props(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn an_answer_keeps_its_level_text_and_subject_never_the_feature_column() {
        let mut p = props(json!({
            "$level": "1", "$text": " Too\nslow ", "$after": "entry_saved",
            "$feature": "editor", "plan": "pro"
        }));
        assert!(clean(&mut p, true));
        assert_eq!(p["$level"], 1);
        assert_eq!(p["$text"], "Too slow");
        assert_eq!(p["$after"], "entry_saved");
        assert_eq!(p["$about"], "editor");
        assert!(p.get("$feature").is_none());
        assert_eq!(p["plan"], "pro");
    }

    #[test]
    fn an_answer_without_a_level_from_1_to_3_is_refused() {
        for bad in [
            json!({}),
            json!({"$level": 0}),
            json!({"$level": 4}),
            json!({"$level": "x"}),
        ] {
            assert!(!clean(&mut props(bad.clone()), true), "{bad}");
        }
        assert!(clean(&mut props(json!({"$level": 3})), true));
    }

    #[test]
    fn a_shown_prompt_keeps_no_level_nor_text() {
        let mut p = props(json!({"$level": 2, "$text": "hi", "$after": "  ", "$about": "a b"}));
        assert!(clean(&mut p, false));
        assert!(p.is_empty(), "{p:?}");
    }
}
