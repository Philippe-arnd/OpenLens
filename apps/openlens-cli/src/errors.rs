//! `openlens-cli errors`: the errors of a period (`errors.list`), through the
//! REST API, as the MCP `errors` tool reads them.

use openlens_agentkit::query_value;

use crate::usage::with_query;
use crate::{Client, out};

/// The arguments of `openlens-cli errors`.
#[derive(clap::Args, Debug)]
pub(crate) struct ErrorsArgs {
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
    /// `browser` or `server`: only the errors raised there.
    #[arg(long)]
    origin: Option<String>,
    /// Days of the period: 7, 28 (when absent) or 90.
    #[arg(long)]
    days: Option<i64>,
    /// `users` (when absent) or `sessions`: the most first.
    #[arg(long)]
    sort: Option<String>,
}

/// `GET /api/projects/{project}/errors`, printed.
pub(crate) fn run(c: &Client, a: &ErrorsArgs) -> Result<bool, String> {
    let days = a.days.map(|d| d.to_string());
    let path = with_query(
        format!("/api/projects/{}/errors", query_value(&a.project)),
        &[
            ("env", a.env.as_ref()),
            ("role", a.role.as_ref()),
            ("release", a.release.as_ref()),
            ("origin", a.origin.as_ref()),
            ("days", days.as_ref()),
            ("sort", a.sort.as_ref()),
        ],
    );
    let (status, v) = c.call("GET", &path, None)?;
    out(&v);
    Ok(status == 200)
}
