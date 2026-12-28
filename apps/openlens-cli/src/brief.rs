//! `openlens-cli brief` (#1088, D-188): the change brief
//! (`features.brief`), through the REST API, as the MCP `change_brief`
//! tool reads it.

use openlens_agentkit::query_value;

use crate::{Client, out};

/// The arguments of `openlens-cli brief`.
#[derive(clap::Args, Debug)]
pub(crate) struct BriefArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// The feature the change concerns: its key in the map.
    #[arg(long, required_unless_present = "paths")]
    feature: Option<String>,
    /// The files the change touches, from the repository root (100 at
    /// most): `openlens-cli brief $(git diff --name-only main)`.
    paths: Vec<String>,
    /// The environment to read (production when absent).
    #[arg(long)]
    env: Option<String>,
}

/// `GET /api/projects/{project}/brief`, printed.
pub(crate) fn run(c: &Client, a: &BriefArgs) -> Result<bool, String> {
    let mut q: Vec<String> = Vec::new();
    if let Some(k) = &a.feature {
        q.push(format!("feature={}", query_value(k)));
    }
    q.extend(a.paths.iter().map(|p| format!("path={}", query_value(p))));
    if let Some(e) = &a.env {
        q.push(format!("env={}", query_value(e)));
    }
    let path = format!(
        "/api/projects/{}/brief?{}",
        query_value(&a.project),
        q.join("&")
    );
    let (status, v) = c.call("GET", &path, None)?;
    out(&v);
    Ok(status == 200)
}
