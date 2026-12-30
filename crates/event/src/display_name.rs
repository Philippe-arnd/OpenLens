//! The name an app gives a person (D-451): only when it passes
//! `display_name` to `identify`. It is taken out of every event before the
//! event is stored, and kept beside the person's profile, for the pages.

use serde_json::Value;

use crate::{RawEvent, names};

/// The property of `$identify` that carries it.
pub const DISPLAY_NAME: &str = "$display_name";

/// Longest name kept, in characters.
const MAX_CHARS: usize = 80;

/// Whether `c` turns the direction of the text around it, or cannot be seen:
/// with one, a name can look like another. The joiners U+200C and U+200D stay,
/// since names of several languages are written with them.
fn deceives(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{FEFF}'
        | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}')
}

/// Whether `c` draws nothing, alone.
fn blank(c: char) -> bool {
    matches!(c, '\u{00AD}' | '\u{034F}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}'
        | '\u{180B}'..='\u{180F}' | '\u{200C}' | '\u{200D}' | '\u{2800}' | '\u{3164}'
        | '\u{FE00}'..='\u{FE0F}' | '\u{FFA0}' | '\u{E0000}'..='\u{E0FFF}')
        || c.is_whitespace()
}

/// `raw` as a name to show: on one line and not too long. An empty one takes
/// the stored name away. None when it is no name: an address is never one, nor
/// a text that hides something.
#[must_use]
pub fn clean(raw: &str) -> Option<String> {
    let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let fits = name.chars().count() <= MAX_CHARS;
    let plain = !name.contains('@') && !name.chars().any(|c| c.is_control() || deceives(c));
    let seen = name.is_empty() || !name.chars().all(blank);
    (fits && plain && seen).then_some(name)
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

    #[test]
    fn a_name_hides_nothing() {
        for c in [
            '\u{061C}', '\u{200B}', '\u{200E}', '\u{200F}', '\u{202A}', '\u{202E}', '\u{2060}',
            '\u{2066}', '\u{2069}', '\u{FEFF}',
        ] {
            assert_eq!(clean(&format!("Le{c}na")), None, "{c:?}");
        }
        // Persian and several scripts of India are written with these two.
        let joined = "نیک\u{200C}زاد";
        assert_eq!(clean(joined).as_deref(), Some(joined));
        assert!(clean("क्\u{200D}ष").is_some());
        assert_eq!(clean("\u{200C}\u{200D} \u{3164}"), None, "nothing to see");
    }

    /// The events of a server are of nobody.
    #[test]
    fn a_server_has_no_name() {
        let batch: CaptureBatch = serde_json::from_value(serde_json::json!({ "batch": [
            { "event": "$identify", "distinct_id": names::SERVER_ID,
              "properties": { "$display_name": "Lena Fischer" } },
        ]}))
        .unwrap();
        let out = normalize_batch("p", batch, chrono::Utc::now()).unwrap();
        assert!(out.names.is_empty());
    }

    /// The browser SDK sends null for a name that waited in the browser.
    #[test]
    fn a_null_is_no_name_and_is_not_stored() {
        let batch: CaptureBatch = serde_json::from_value(serde_json::json!({ "batch": [
            { "event": "$identify", "distinct_id": "u1", "properties": { "$display_name": null } },
        ]}))
        .unwrap();
        let out = normalize_batch("p", batch, chrono::Utc::now()).unwrap();
        assert_eq!((out.events.len(), out.names.len()), (1, 0));
        let text = serde_json::to_string(&out.events[0]).unwrap();
        assert!(!text.contains(DISPLAY_NAME), "{text}");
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
