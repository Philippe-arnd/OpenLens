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
    /// The period: `28d` (when absent), `7d`, `rolling` or `fixed`.
    #[arg(long)]
    window: Option<String>,
    /// The period of this release.
    #[arg(long)]
    since: Option<String>,
    /// The first day of the period, YYYY-MM-DD in UTC (with `--to`).
    #[arg(long)]
    from: Option<String>,
    /// The last day of the period, YYYY-MM-DD in UTC (with `--from`).
    #[arg(long)]
    to: Option<String>,
    /// `users` (when absent) or `sessions`: the most first.
    #[arg(long)]
    sort: Option<String>,
}

/// `GET /api/projects/{project}/errors`, printed.
pub(crate) fn run(c: &Client, a: &ErrorsArgs) -> Result<bool, String> {
    let path = with_query(
        format!("/api/projects/{}/errors", query_value(&a.project)),
        &[
            ("env", a.env.as_ref()),
            ("role", a.role.as_ref()),
            ("release", a.release.as_ref()),
            ("origin", a.origin.as_ref()),
            ("window", a.window.as_ref()),
            ("since", a.since.as_ref()),
            ("from", a.from.as_ref()),
            ("to", a.to.as_ref()),
            ("sort", a.sort.as_ref()),
        ],
    );
    let (status, v) = c.call("GET", &path, None)?;
    out(&v);
    Ok(status == 200)
}
