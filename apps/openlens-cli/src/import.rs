//! `openlens-cli import`: send a file of events and persons, in chunks the
//! server takes once each. Moved out of `main.rs` as is (file length,
//! #307).

use std::path::Path;

use openlens_agentkit::Body;
use serde_json::json;

use crate::{Client, convert, out};

/// `POST /api/projects/{project}/import`, chunk by chunk.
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
    let c = client()?;
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let (mut events, mut persons, mut skipped, mut rejected) = (0i64, 0i64, 0usize, Vec::new());
    for chunk in lines.chunks(5_000) {
        let (status, v) = c.call(
            "POST",
            &format!("/api/projects/{project}/import"),
            Some(Body::Raw(chunk.join("\n"))),
        )?;
        match status {
            200 => {
                events += v["accepted_events"].as_i64().unwrap_or(0);
                persons += v["persons"].as_i64().unwrap_or(0);
                rejected.extend(
                    v["rejected"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default()
                        .into_iter()
                        .take(20),
                );
            }
            409 => skipped += 1,
            _ => return Err(format!("import failed ({status}): {v}")),
        }
    }
    out(
        &json!({ "events": events, "persons": persons, "chunks_already_imported": skipped,
                "rejected_sample": rejected,
                "unreadable_rows": conversion_errors.len(),
                "unreadable_sample": conversion_errors.iter().take(20).collect::<Vec<_>>() }),
    );
    Ok(true)
}
