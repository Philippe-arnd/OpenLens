//! `openlens-cli people`: the people of a period (`people.list`), through
//! the REST API, as the MCP `people` tool reads them.

use openlens_agentkit::query_value;

use crate::usage::with_query;
use crate::{Client, out};

/// The arguments of `openlens-cli people`.
#[derive(clap::Args, Debug)]
pub(crate) struct PeopleArgs {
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
    /// `week`, `month` (28 days, when absent) or `quarter` (84 days).
    #[arg(long)]
    period: Option<String>,
    /// `all` (when absent), `new`, `back` or `left`.
    #[arg(long)]
    state: Option<String>,
    /// The start of an id, or of the name of an account with 3 known users
    /// or more.
    #[arg(long)]
    search: Option<String>,
    /// The page of 50 people, from 1.
    #[arg(long)]
    page: Option<u32>,
}

/// `GET /api/projects/{project}/people`, printed.
pub(crate) fn run(c: &Client, a: &PeopleArgs) -> Result<bool, String> {
    let page = a.page.map(|n| n.to_string());
    let path = with_query(
        format!("/api/projects/{}/people", query_value(&a.project)),
        &[
            ("env", a.env.as_ref()),
            ("role", a.role.as_ref()),
            ("release", a.release.as_ref()),
            ("period", a.period.as_ref()),
            ("state", a.state.as_ref()),
            ("q", a.search.as_ref()),
            ("page", page.as_ref()),
        ],
    );
    let (status, v) = c.call("GET", &path, None)?;
    out(&v);
    Ok(status == 200)
}
