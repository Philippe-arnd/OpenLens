//! The name an app gives a person (D-451): only when it passes
//! `display_name` to `identify`. It is taken out of every event before the
//! event is stored, and kept beside the person's profile, for the pages.

use serde_json::Value;

use crate::{RawEvent, names};

/// The property of `$identify` that carries it.
pub const DISPLAY_NAME: &str = "$display_name";

/// Longest name kept, in characters.
const MAX_CHARS: usize = 80;

/// `raw` as a name to show: on one line and not too long. An empty one takes
/// the stored name away. None when it is no name: an address is never one.
#[must_use]
pub fn clean(raw: &str) -> Option<String> {
    let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let fits = name.chars().count() <= MAX_CHARS;
    let plain = !name.contains('@') && !name.chars().any(char::is_control);
    (fits && plain).then_some(name)
}

/// Take the name out of `raw`, whichever its event is, and give the one of an
/// `$identify`.
pub(crate) fn take(raw: &mut RawEvent) -> Option<String> {
    let value = raw.properties.as_mut()?.remove(DISPLAY_NAME)?;
    match value {
        Value::String(name) if raw.event.trim() == names::IDENTIFY => clean(&name),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::{CaptureBatch, normalize_batch};

    #[test]
    fn a_name_is_one_line_and_never_an_address() {
        assert_eq!(clean("  Lena \n Fischer ").as_deref(), Some("Lena Fischer"));
        assert_eq!(clean(" ").as_deref(), Some(""));
        assert_eq!(clean(&format!("lena{}example.com", '@')), None);
        assert_eq!(clean(&"é".repeat(80)).map(|n| n.chars().count()), Some(80));
        assert_eq!(clean(&"é".repeat(81)), None);
    }

    /// The name is beside the events, and in none of them.
    #[test]
    fn no_stored_event_holds_the_name() {
        let batch: CaptureBatch = serde_json::from_value(serde_json::json!({ "batch": [
            { "event": "$identify", "distinct_id": "u1",
              "properties": { "$role": "admin", "$display_name": "Lena Fischer" } },
            { "event": "$pageview", "distinct_id": "u2",
              "properties": { "$display_name": "Ada Lovelace" } },
        ]}))
        .unwrap();
        let out = normalize_batch("p", batch, chrono::Utc::now()).unwrap();
        assert_eq!(out.events.len(), 2);
        assert_eq!(out.names.len(), 1, "of an $identify only");
        assert_eq!(out.names["u1"], "Lena Fischer");
        for e in &out.events {
            let text = serde_json::to_string(e).unwrap();
            assert!(!text.contains("Lena") && !text.contains("Ada"), "{text}");
            assert!(!text.contains(DISPLAY_NAME), "{text}");
        }
    }
}
