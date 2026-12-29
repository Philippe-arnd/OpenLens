//! `openlens-cli import`: send a file of events and persons, in chunks the
//! server takes once each. Moved out of `main.rs` as is (file length,
//! #307).

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;

use openlens_agentkit::Body;
use serde_json::{Value, json};

use crate::{Client, convert, out, query_value};

/// Lines sent at once.
const CHUNK: usize = 5_000;

/// The first refusals of a chunk that starts after `before` lines, each
/// `line` counted from the start of the file (blank lines left out): the
/// server counts from the start of the chunk.
fn rejections(v: &Value, before: usize) -> Vec<Value> {
    let mut all: Vec<Value> = v["rejected"].as_array().cloned().unwrap_or_default();
    all.truncate(20);
    for r in &mut all {
        if let Some(n) = r["line"].as_u64() {
            r["line"] = json!(n + before as u64);
        }
    }
    all
}

/// `line` with how many times the chunks before had it, when they did. The
/// server counts the same lines of a chunk as so many events, but cannot tell
/// a line that comes back in a later chunk from one sent again (D-274).
fn repeated(line: &str, before: usize) -> Cow<'_, str> {
    if before == 0 {
        return Cow::Borrowed(line);
    }
    match serde_json::from_str::<Value>(line) {
        Ok(Value::Object(mut o)) if o.get("type") != Some(&json!("person")) => {
            o.insert("repeat".into(), json!(before));
            Cow::Owned(Value::Object(o).to_string())
        }
        _ => Cow::Borrowed(line),
    }
}

/// `POST /api/projects/{project}/import`, chunk by chunk. `Ok(false)` when
/// nothing of the file was taken.
pub(crate) fn run(
    client: &dyn Fn() -> Result<Client, String>,
    project: &str,
    file: &Path,
    format: Option<&str>,
    map: &str,
) -> Result<bool, String> {
    let raw = std::fs::read_to_string(file)
        .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let (text, conversion_errors) = match format {
        Some(f) => {
            let (lines, errors) = convert::convert(&raw, f, &convert::mapping(map)?)?;
            (lines.join("\n"), errors)
        }
        None => (raw, Vec::new()),
    };
    let (report, ok) = send(&client()?, project, &text, &conversion_errors)?;
    out(&report);
    Ok(ok)
}

/// Send `text` in chunks: the report, and whether the import did
/// something. It did not when lines were given and all were refused or
/// `unreadable` (#1187); a chunk that was already imported counts as done.
fn send(
    c: &Client,
    project: &str,
    text: &str,
    unreadable: &[String],
) -> Result<(Value, bool), String> {
    let path = format!("/api/projects/{}/import", query_value(project));
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let (mut events, mut persons, mut skipped) = (0i64, 0i64, 0usize);
    let (mut rejected, mut sample) = (0usize, Vec::new());
    // How many times the chunks sent so far had each line.
    let mut sent: HashMap<&str, usize> = HashMap::new();
    for (k, chunk) in lines.chunks(CHUNK).enumerate() {
        let body: Vec<Cow<'_, str>> = chunk
            .iter()
            .map(|l| repeated(l, sent.get(l).copied().unwrap_or(0)))
            .collect();
        for l in chunk {
            *sent.entry(*l).or_default() += 1;
        }
        let (status, v) = c.call("POST", &path, Some(Body::Raw(body.join("\n"))))?;
        match status {
            200 => {
                events += v["accepted_events"].as_i64().unwrap_or(0);
                persons += v["persons"].as_i64().unwrap_or(0);
                rejected += v["rejected"].as_array().map_or(0, Vec::len);
                sample.extend(rejections(&v, k * CHUNK));
            }
            409 => skipped += 1,
            _ => return Err(format!("import failed ({status}): {v}")),
        }
    }
    let mut report = json!({ "events": events, "persons": persons, "chunks_already_imported": skipped,
                "rejected": rejected, "rejected_sample": sample,
                "unreadable_rows": unreadable.len(),
                "unreadable_sample": unreadable.iter().take(20).collect::<Vec<_>>() });
    let given = !lines.is_empty() || !unreadable.is_empty();
    let ok = !given || events > 0 || persons > 0 || skipped > 0;
    if !ok {
        report["error"] = json!("nothing was imported: every line was refused or unreadable");
    }
    Ok((report, ok))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http_tests::scripted;

    fn answered(status: u16, v: &Value) -> Option<(u16, String)> {
        Some((status, v.to_string()))
    }

    #[test]
    fn an_import_that_took_nothing_fails_with_its_report() {
        let refused: Vec<Value> = (1..=30)
            .map(|n| json!({ "line": n, "reason": "not a JSON object" }))
            .collect();
        let none = json!({ "accepted_events": 0, "persons": 0, "rejected": refused });
        let (c, _) = scripted(vec![answered(200, &none)]);
        let (report, ok) = send(&c, "p", "x\ny\n", &[]).unwrap();
        assert!(!ok, "{report}");
        assert_eq!(report["rejected"], 30, "all of them, not the sample");
        assert!(report["rejected_sample"].as_array().unwrap().len() < 30);
        assert!(report["error"].is_string());

        // Not one row of the export could be read: nothing to send.
        let (c, seen) = scripted(Vec::new());
        let (report, ok) = send(&c, "p", "", &["row 1: no `event`".to_owned()]).unwrap();
        assert!(!ok, "{report}");
        assert_eq!(report["unreadable_rows"], 1);
        assert!(seen.lock().unwrap().is_empty());
    }

    #[test]
    fn an_import_that_took_something_or_had_it_already_succeeds() {
        let one = json!({ "line": 1, "reason": "not a JSON object" });
        for answer in [
            answered(
                200,
                &json!({ "accepted_events": 1, "persons": 0, "rejected": [one] }),
            ),
            answered(
                200,
                &json!({ "accepted_events": 0, "persons": 2, "rejected": [] }),
            ),
            answered(409, &json!({ "error": "this chunk was already imported" })),
        ] {
            let (c, _) = scripted(vec![answer]);
            let (report, ok) = send(&c, "p", "x\ny\n", &[]).unwrap();
            assert!(ok && report["error"].is_null(), "{report}");
        }
        let (c, _) = scripted(Vec::new());
        assert!(send(&c, "p", "\n", &[]).unwrap().1, "an empty file");
    }

    #[test]
    fn a_line_that_comes_back_in_a_later_chunk_says_so() {
        let event = r#"{"event":"saved","distinct_id":"1"}"#;
        assert_eq!(repeated(event, 0), event, "sent as it is");
        let again: Value = serde_json::from_str(&repeated(event, 2)).unwrap();
        assert_eq!(again["repeat"], 2);
        assert_eq!(again["event"], "saved");
        for other in [r#"{"type":"person","id":"1"}"#, "not json"] {
            assert_eq!(repeated(other, 2), other);
        }
    }

    #[test]
    fn the_project_id_cannot_change_the_address() {
        let (c, seen) = scripted(vec![answered(409, &json!({}))]);
        send(&c, "a/b?c", "x", &[]).unwrap();
        let seen = seen.lock().unwrap();
        assert!(
            seen[0].starts_with("POST /api/projects/a%2Fb%3Fc/import "),
            "{}",
            seen[0]
        );
    }

    #[test]
    fn a_refused_line_is_counted_from_the_start_of_the_file() {
        let v = json!({ "rejected": [{ "line": 3, "reason": "r" }, { "event_index": 1, "reason": "s" }] });
        let got = rejections(&v, 2 * CHUNK);
        assert_eq!(got[0]["line"], 10_003);
        assert_eq!(got[1], json!({ "event_index": 1, "reason": "s" }));
    }
}
