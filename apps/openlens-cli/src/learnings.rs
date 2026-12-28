//! `openlens-cli learnings` (#1092, D-235): what a project tried,
//! dismissed, decided and retired (`learnings.list`), through the REST
//! API.

use openlens_agentkit::query_value;

use crate::{Client, out};

/// `GET /api/projects/{project}/learnings`, printed.
pub(crate) fn run(
    c: &Client,
    project: &str,
    filters: [(&str, Option<&str>); 3],
) -> Result<bool, String> {
    let q: Vec<String> = filters
        .into_iter()
        .filter_map(|(k, v)| v.map(|v| format!("{k}={}", query_value(v))))
        .collect();
    let path = format!(
        "/api/projects/{}/learnings?{}",
        query_value(project),
        q.join("&")
    );
    let (status, v) = c.call("GET", &path, None)?;
    out(&v);
    Ok(status == 200)
}
