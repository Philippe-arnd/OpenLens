//! `openlens-cli recurring-revenue` (#1102, D-251): recurring revenue
//! month by month (`subscriptions.report`), through the REST API, as the
//! MCP `recurring_revenue` tool reads it.

use openlens_agentkit::query_value;

use crate::{Client, out};

/// The arguments of `openlens-cli recurring-revenue`.
#[derive(clap::Args, Debug)]
pub(crate) struct RecurringArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// Environment (production when absent).
    #[arg(long)]
    env: Option<String>,
    /// Accounts named per currency, 1 to 500 (default 50).
    #[arg(long)]
    limit: Option<u32>,
}

/// `GET /api/projects/{project}/recurring-revenue`, printed.
pub(crate) fn run(c: &Client, a: &RecurringArgs) -> Result<bool, String> {
    let mut path = format!(
        "/api/projects/{}/recurring-revenue?limit={}",
        query_value(&a.project),
        a.limit.unwrap_or(50)
    );
    if let Some(env) = &a.env {
        path.push_str(&format!("&env={}", query_value(env)));
    }
    let (status, v) = c.call("GET", &path, None)?;
    out(&v);
    Ok(status == 200)
}
