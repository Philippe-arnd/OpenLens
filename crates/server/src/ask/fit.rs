//! A tool result written as JSON within a size (#1189): what does not fit
//! is whole items of the longest lists, and the result says how many.

use serde_json::{Map, Value, json};

/// Characters of one feature, at most.
const MAX_FEATURE: usize = 4000;
/// Characters of the Web Vitals, at most.
const MAX_VITALS: usize = 6000;
/// Characters of one text in a result that has to be shortened.
const MAX_TEXT: usize = 300;

/// One feature as the model reads it, its health always in it.
pub(super) fn feature(ctx: &openlens_engine::FeatureContext) -> String {
    let mut v = serde_json::to_value(ctx).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.remove("definition");
        // Session ids help the page, not the answer.
        o.remove("sessions");
        let errors = o.get_mut("errors").and_then(Value::as_array_mut);
        for e in errors.into_iter().flatten() {
            if let Some(e) = e.as_object_mut() {
                e.remove("last_session");
            }
        }
    }
    within(v, MAX_FEATURE)
}

/// The Web Vitals as the model reads them, each vital always in them.
pub(super) fn vitals(reports: &[openlens_engine::VitalReport]) -> String {
    within(json!(reports), MAX_VITALS)
}

/// A list of an object, while its last items are taken out.
struct List {
    object: usize,
    name: String,
    size: usize,
    left_out: usize,
}

fn size(v: &Value) -> usize {
    v.to_string().chars().count()
}

/// `v`, an object or a list of objects, as JSON of `max` characters. Only
/// the lists directly in those objects get shorter, from their end, the
/// longest first; `items_left_out` counts what is missing from each. The
/// other fields always stay, so a result made of them alone may be longer.
fn within(mut v: Value, max: usize) -> String {
    if size(&v) <= max {
        return v.to_string();
    }
    cut_texts(&mut v);
    let mut total = size(&v);
    let mut objects: Vec<&mut Map<String, Value>> = match &mut v {
        Value::Array(a) => a.iter_mut().filter_map(Value::as_object_mut).collect(),
        Value::Object(o) => vec![o],
        _ => Vec::new(),
    };
    let mut lists = Vec::new();
    if total > max {
        for (object, o) in objects.iter().enumerate() {
            // Room for `items_left_out` and a count per list.
            total += 22;
            for (name, l) in o.iter().filter(|(_, l)| l.is_array()) {
                total += name.len() + 12;
                lists.push(List {
                    object,
                    name: name.clone(),
                    size: size(l),
                    left_out: 0,
                });
            }
        }
    }
    while total > max {
        // Two characters are an empty list.
        let longest = lists
            .iter_mut()
            .filter(|l| l.size > 2)
            .max_by_key(|l| l.size);
        let Some(l) = longest else { break };
        let last = objects
            .get_mut(l.object)
            .and_then(|o| o.get_mut(&l.name))
            .and_then(Value::as_array_mut)
            .and_then(Vec::pop);
        let Some(last) = last else {
            l.size = 0;
            continue;
        };
        // With its comma.
        let gone = size(&last) + 1;
        l.size = l.size.saturating_sub(gone);
        l.left_out += 1;
        total = total.saturating_sub(gone);
    }
    for l in lists.iter().filter(|l| l.left_out > 0) {
        if let Some(o) = objects.get_mut(l.object) {
            let left = o.entry("items_left_out").or_insert_with(|| json!({}));
            left[l.name.as_str()] = json!(l.left_out);
        }
    }
    v.to_string()
}

/// Every text of `v` within [`MAX_TEXT`], and marked when it was longer.
fn cut_texts(v: &mut Value) {
    match v {
        Value::String(s) => {
            if s.chars().count() > MAX_TEXT {
                *s = s.chars().take(MAX_TEXT).chain("… (cut)".chars()).collect();
            }
        }
        Value::Array(a) => a.iter_mut().for_each(cut_texts),
        Value::Object(o) => o.values_mut().for_each(cut_texts),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::FeatureContext;
    use openlens_engine::maphealth::{FeatureError, FeatureHealth, Finding, Numbers};

    #[test]
    fn a_feature_with_many_errors_and_findings_keeps_its_health() {
        let error = |i: usize| FeatureError {
            message: format!(
                "TypeError {i}: {}",
                "é".repeat(if i == 0 { 9000 } else { 60 })
            ),
            ..FeatureError::default()
        };
        let finding = |i: usize| Finding {
            kind: "overlap",
            level: "warning",
            feature: Some("export".into()),
            message: format!("message {i}"),
            evidence: "seen".into(),
            numbers: Numbers::default(),
            fix: None,
            impact: 1,
        };
        let ctx = FeatureContext {
            health: Some(FeatureHealth {
                key: "export".into(),
                users: 4321,
                ..FeatureHealth::default()
            }),
            errors: (0..200).map(error).collect(),
            findings: (0..200).map(finding).collect(),
            required_by: vec!["billing".into()],
            ..FeatureContext::default()
        };
        let text = feature(&ctx);
        assert!(text.chars().count() <= MAX_FEATURE, "{text}");
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["health"]["users"], 4321);
        for list in ["errors", "findings"] {
            let kept = v[list].as_array().unwrap().len();
            assert!(kept > 0, "{list}: {text}");
            assert_eq!(v["items_left_out"][list], 200 - kept, "{list}");
        }
        assert_eq!(v["required_by"], json!(["billing"]), "short lists stay");
        assert!(v["items_left_out"]["required_by"].is_null());
        assert!(text.contains("(cut)"));
    }

    #[test]
    fn shortened_vitals_are_all_there() {
        let page = json!({ "path": "/a/long/enough/path", "p75": 2500.5, "samples": 40 });
        let vital = |name: &str| json!({ "name": name, "p75": 2500.5, "worst_pages": vec![page.clone(); 60], "causes": ["one"] });
        let all = json!([vital("LCP"), vital("INP"), vital("CLS")]);
        let text = within(all, MAX_VITALS);
        assert!(text.chars().count() <= MAX_VITALS, "{text}");
        let v: Value = serde_json::from_str(&text).unwrap();
        let vitals = v.as_array().unwrap();
        assert_eq!(vitals.len(), 3);
        for x in vitals {
            assert_eq!(x["p75"], 2500.5);
            assert!(x["items_left_out"]["worst_pages"].as_u64() > Some(0));
        }
    }

    #[test]
    fn a_result_that_fits_is_left_as_it_is() {
        let v = json!({ "health": null, "errors": [1, 2], "note": "x".repeat(MAX_TEXT + 1) });
        assert_eq!(within(v.clone(), MAX_FEATURE), v.to_string());
        let bare = json!({ "health": "x".repeat(200) });
        assert_eq!(within(bare.clone(), 10), bare.to_string(), "no list to cut");
    }
}
