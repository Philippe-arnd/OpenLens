//! `openlens-cli agent-visitors` (#1094, D-233): the sessions browsing
//! agents made (`visitors.agents`), through the REST API, as the MCP
//! `agent_visitors` tool reads them.

use openlens_agentkit::query_value;

use crate::{Client, out};

/// The arguments of `openlens-cli agent-visitors`.
#[derive(clap::Args, Debug)]
pub(crate) struct AgentVisitorsArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// Days read, 1 to 30.
    #[arg(long, default_value_t = 30)]
    days: u32,
}

/// `GET /api/projects/{project}/agent-visitors`, printed.
pub(crate) fn run(c: &Client, a: &AgentVisitorsArgs) -> Result<bool, String> {
    let path = format!(
        "/api/projects/{}/agent-visitors?days={}",
        query_value(&a.project),
        a.days
    );
    let (status, v) = c.call("GET", &path, None)?;
    out(&v);
    Ok(status == 200)
}
