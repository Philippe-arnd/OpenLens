//! `openlens-cli rhythm` (#1098, D-226): how often people come back
//! (`use.rhythm`), through the REST API, as the MCP `rhythm` tool reads it.

use openlens_agentkit::query_value;

use crate::{Client, out};

/// The arguments of `openlens-cli rhythm`.
#[derive(clap::Args, Debug)]
pub(crate) struct RhythmArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// The environment to read (production when absent).
    #[arg(long)]
    env: Option<String>,
    /// Only the people with this role.
    #[arg(long)]
    role: Option<String>,
    /// Only this release.
    #[arg(long)]
    release: Option<String>,
}

/// `path` with the given values as its query.
fn with_query(path: String, values: &[(&str, Option<&String>)]) -> String {
    let q: Vec<String> = values
        .iter()
        .filter_map(|(k, v)| v.map(|v| format!("{k}={}", query_value(v))))
        .collect();
    if q.is_empty() {
        path
    } else {
        format!("{path}?{}", q.join("&"))
    }
}

/// `GET /api/projects/{project}/rhythm`, printed.
pub(crate) fn rhythm(c: &Client, a: &RhythmArgs) -> Result<bool, String> {
    let path = with_query(
        format!("/api/projects/{}/rhythm", query_value(&a.project)),
        &[
            ("env", a.env.as_ref()),
            ("role", a.role.as_ref()),
            ("release", a.release.as_ref()),
        ],
    );
    let (status, v) = c.call("GET", &path, None)?;
    out(&v);
    Ok(status == 200)
}
