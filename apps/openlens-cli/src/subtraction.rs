//! `openlens-cli subtraction` (#1082, D-176): the subtraction review
//! (`features.subtraction`), through the REST API, as the MCP
//! `subtraction_review` tool reads it.

use openlens_agentkit::query_value;

use crate::{Client, out};

/// The arguments of `openlens-cli subtraction`.
#[derive(clap::Args, Debug)]
pub(crate) struct SubtractionArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// The environment to review (production when absent).
    #[arg(long)]
    env: Option<String>,
    /// Days of releases the effort is read over, 1 to 90 (default 60).
    #[arg(long)]
    days: Option<i64>,
}

/// `GET /api/projects/{project}/subtraction`, printed.
pub(crate) fn run(c: &Client, a: &SubtractionArgs) -> Result<bool, String> {
    let mut path = format!("/api/projects/{}/subtraction", query_value(&a.project));
    let mut sep = '?';
    if let Some(env) = &a.env {
        path.push_str(&format!("{sep}env={}", query_value(env)));
        sep = '&';
    }
    if let Some(days) = a.days {
        path.push_str(&format!("{sep}days={days}"));
    }
    let (status, v) = c.call("GET", &path, None)?;
    out(&v);
    Ok(status == 200)
}
