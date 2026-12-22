//! `$feedback` (#718, D-116): what a user says, next to what they do.
//!
//! One event per message, from the browser SDK's `openlens.feedback()`, a
//! server SDK or `POST /capture`: a free text (`$text`), optionally the
//! feature it is about (`$about`, a key of the feature map) and a rating
//! (`$rating`, 1 to 5). The plain names `text`, `feature` and `rating` are
//! accepted too, for a support tool that sends a plain event, and folded
//! into the `$` names (`$feature` as well). The feature stays a property,
//! not the `feature` column: a feedback is no use of the feature.
//!
//! The text is personal data: it is cut here, removed from the files after
//! [`TEXT_DAYS`] (`openlens_storage::trim_feedback`), and erased with the
//! person.

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};

use crate::{Event, limits, names};

/// The free text.
pub const TEXT: &str = "$text";
/// The feature key it is about.
pub const ABOUT: &str = "$about";
/// The rating, 1 to 5.
pub const RATING: &str = "$rating";
/// Longest text kept, in characters (longer texts are cut).
pub const MAX_CHARS: usize = 1_000;
/// Days a feedback keeps its text; the event row stays, with its feature
/// and rating. Fixed (D-015, D-116).
pub const TEXT_DAYS: i64 = 90;
/// Longest feature key accepted, in bytes.
const MAX_KEY: usize = 100;
/// Where a recorded feedback was heard (#1130, D-183).
pub const SOURCE: &str = "$source";
/// The places a recorded feedback can be heard.
pub const SOURCES: [&str; 3] = ["conversation", "email", "support"];
/// The distinct id of a recorded feedback tied to no known person.
pub const NO_PERSON: &str = "$nobody";

/// A feedback someone heard, before [`recorded`] checks it (#1130).
#[derive(Debug, Clone, Copy)]
pub struct Heard<'a> {
    /// The project it belongs to.
    pub project: &'a str,
    /// What was said.
    pub text: &'a str,
    /// Where it was heard: one of [`SOURCES`].
    pub source: &'a str,
    /// The feature it is about (a key of the map), when known.
    pub about: Option<&'a str>,
    /// Its rating, 1 to 5, when one was given.
    pub rating: Option<i64>,
    /// The person who said it, when known.
    pub distinct_id: Option<&'a str>,
}

/// The `$feedback_recorded` event of `h`, stored at `now` in production:
/// its text cleaned like a feedback's, and [`NO_PERSON`] when no one is
/// named. Why it cannot be stored otherwise: an empty text, an unknown
/// source, a feature that is no key, a rating outside 1 to 5 or a
/// distinct id too long.
pub fn recorded(h: &Heard<'_>, now: DateTime<Utc>) -> Result<Event, &'static str> {
    let text = clean_text(h.text);
    if text.is_empty() {
        return Err("the text is empty");
    }
    if !SOURCES.contains(&h.source) {
        return Err("the source is conversation, email or support");
    }
    let about = match h.about.map(str::trim).filter(|k| !k.is_empty()) {
        Some(k) => Some(key(&Value::from(k)).ok_or("the feature is not a key of the map")?),
        None => None,
    };
    if h.rating.is_some_and(|n| !(1..=5).contains(&n)) {
        return Err("the rating is from 1 to 5");
    }
    let who = match h.distinct_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) if id.len() > limits::MAX_ID => return Err("the distinct id is too long"),
        Some(id) => id.to_owned(),
        None => NO_PERSON.to_owned(),
    };
    let mut props = Map::new();
    props.insert(TEXT.into(), Value::String(text));
    props.insert(SOURCE.into(), Value::String(h.source.to_owned()));
    if let Some(k) = about {
        props.insert(ABOUT.into(), Value::String(k));
    }
    if let Some(n) = h.rating {
        props.insert(RATING.into(), Value::from(n));
    }
    Ok(Event {
        uuid: uuid::Uuid::now_v7().to_string(),
        project: h.project.to_owned(),
        event: names::FEEDBACK_RECORDED.to_owned(),
        distinct_id: who,
        session_id: None,
        timestamp: now,
        received_at: now,
        url: None,
        path: None,
        feature: None,
        role: None,
        account: None,
        plan: None,
        environment: crate::default_environment(),
        release: None,
        flags: None,
        properties: Value::Object(props).to_string(),
    })
}

/// The text as kept: control characters removed (line breaks and tabs
/// become spaces), trimmed, and cut to [`MAX_CHARS`] characters.
#[must_use]
pub fn clean_text(s: &str) -> String {
    let flat: String = s
        .chars()
        .filter_map(|c| {
            if c.is_whitespace() {
                Some(' ')
            } else if c.is_control() {
                None
            } else {
                Some(c)
            }
        })
        .collect();
    let cut: String = flat.trim().chars().take(MAX_CHARS).collect();
    cut.trim_end().to_owned()
}

/// A rating from 1 to 5 (an integer, or a string holding one).
fn rating(v: &Value) -> Option<i64> {
    let n = match v {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }?;
    (1..=5).contains(&n).then_some(n)
}

/// A feature key as the map writes them: letters, digits, `-`, `_`, `.`.
pub(crate) fn key(v: &Value) -> Option<String> {
    let k = v.as_str()?.trim();
    let ok = !k.is_empty()
        && k.len() <= MAX_KEY
        && k.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    ok.then(|| k.to_owned())
}

/// The value of `name`, else of `plain`; both are removed.
fn take(props: &mut Map<String, Value>, name: &str, plain: &str) -> Option<Value> {
    let a = props.remove(name);
    let b = props.remove(plain);
    a.or(b)
}

/// Clean the properties of a `$feedback` event in place: the text cut and
/// cleaned, a valid rating and feature key kept, anything else in those
/// fields dropped. False when nothing is left to keep (no text and no
/// rating): the event is then refused.
pub fn clean(props: &mut Map<String, Value>) -> bool {
    let text = take(props, TEXT, "text")
        .as_ref()
        .and_then(Value::as_str)
        .map(clean_text)
        .filter(|t| !t.is_empty());
    let rated = take(props, RATING, "rating").as_ref().and_then(rating);
    // `$feature` would make it a use of the feature: it is the subject.
    let column = props.remove("$feature");
    let about = take(props, ABOUT, "feature")
        .or(column)
        .as_ref()
        .and_then(key);
    if let Some(t) = &text {
        props.insert(TEXT.into(), Value::String(t.clone()));
    }
    if let Some(r) = rated {
        props.insert(RATING.into(), Value::from(r));
    }
    if let Some(k) = about {
        props.insert(ABOUT.into(), Value::String(k));
    }
    text.is_some() || rated.is_some()
}
