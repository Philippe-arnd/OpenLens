//! The handbook, made to fit one tool result.

use serde_json::{Value, json};

/// The handbook as it is while it fits one tool result. A larger one is
/// one list, `entries`, each with its `area`, and without the Markdown,
/// which says the same again: the client then cuts at a feature, not at
/// an area or at the whole answer.
pub(crate) fn handbook_that_fits(mut v: Value) -> Value {
    if openlens_mcp::sent_bytes(&v) <= openlens_mcp::MAX_RESULT_BYTES {
        return v;
    }
    let Some(book) = v.as_object_mut() else {
        return v;
    };
    book.remove("markdown");
    let Some(Value::Array(areas)) = book.remove("areas") else {
        return v;
    };
    let mut entries = Vec::new();
    for mut area in areas {
        let name = area.get("name").cloned().unwrap_or(Value::Null);
        let Some(Value::Array(features)) = area.get_mut("features").map(Value::take) else {
            continue;
        };
        for mut e in features {
            if let Some(e) = e.as_object_mut() {
                e.insert("area".into(), name.clone());
            }
            entries.push(e);
        }
    }
    book.insert("entries".into(), Value::Array(entries));
    if let Some(notes) = book.get_mut("notes").and_then(Value::as_array_mut) {
        notes.push(json!(
            "Too long for one tool result: the features are one list, `entries`, without the Markdown. The Handbook page has it whole; `feature_context` has one feature."
        ));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_handbook_keeps_its_features_not_its_markdown() {
        let book = |n: usize| {
            let features: Vec<Value> = (0..n)
                .map(|i| json!({ "key": format!("f{i}"), "purpose": "p".repeat(900) }))
                .collect();
            json!({ "areas": [{ "name": "Buying", "features": features }],
                "notes": ["a"], "markdown": "m".repeat(900 * n) })
        };
        assert_eq!(handbook_that_fits(book(2)), book(2), "a short one is whole");
        let long = handbook_that_fits(book(40));
        assert!(long.get("markdown").is_none() && long.get("areas").is_none());
        assert_eq!(long["entries"].as_array().map(Vec::len), Some(40));
        assert_eq!(long["entries"][39]["area"], "Buying");
        assert_eq!(long["notes"].as_array().map(Vec::len), Some(2));
    }
}
