//! The trimmed reads the MCP tools return (#690), from the CLI: `features
//! overview`, `features suggestions`, `features relations`, `insights` and
//! `kpi-report` print what `map_overview`, `suggest_map_changes`,
//! `feature_relations`, `insights` and `kpi_report` answer, through the
//! same REST routes (the engine's `featuremap.*` and `board.*` views).

use openlens_agentkit::query_value;

use crate::{Client, out};

/// `GET /api/projects/{project}/{tail}` with the `pairs` that were given
/// as its query, printed.
pub(crate) fn get(
    c: &Client,
    project: &str,
    tail: &str,
    pairs: &[(&str, Option<&str>)],
) -> Result<bool, String> {
    let q: Vec<String> = pairs
        .iter()
        .filter_map(|(k, v)| v.map(|v| format!("{k}={}", query_value(v))))
        .collect();
    let mut path = format!("/api/projects/{}/{tail}", query_value(project));
    if !q.is_empty() {
        path.push('?');
        path.push_str(&q.join("&"));
    }
    let (status, v) = c.call("GET", &path, None)?;
    out(&v);
    Ok(status == 200)
}
