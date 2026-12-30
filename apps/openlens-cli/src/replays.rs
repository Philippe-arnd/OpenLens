//! `openlens-cli replays` (#1388): the recorded sessions of the last days
//! (`replays.list`), through the REST API, as the MCP `replays` tool reads
//! them.

use crate::{Client, views};

/// The arguments of `openlens-cli replays`.
#[derive(clap::Args, Debug)]
pub(crate) struct ReplaysArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// The last days read, 1 to 30 (default 28).
    #[arg(long)]
    days: Option<u32>,
    /// `troubled`: only those with a friction or an error; `errors`: only
    /// those with an error; `all` (the default).
    #[arg(long)]
    show: Option<String>,
    /// Only those of a person (id, or a part of it) or that saw a page whose
    /// address holds this text.
    #[arg(long)]
    search: Option<String>,
    /// Only the sessions with an event in this environment (every one when
    /// absent).
    #[arg(long)]
    env: Option<String>,
    /// Recordings listed, 1 to 50 (default 50).
    #[arg(long)]
    limit: Option<u32>,
    /// `next` of the answer before, for the ones after it.
    #[arg(long)]
    cursor: Option<String>,
}

/// `GET /api/projects/{project}/recordings`, printed.
pub(crate) fn run(c: &Client, a: &ReplaysArgs) -> Result<bool, String> {
    let days = a.days.map(|n| n.to_string());
    let limit = a.limit.map(|n| n.to_string());
    let q = [
        ("days", days.as_deref()),
        ("show", a.show.as_deref()),
        ("search", a.search.as_deref()),
        ("env", a.env.as_deref()),
        ("limit", limit.as_deref()),
        ("cursor", a.cursor.as_deref()),
    ];
    views::get(c, &a.project, "recordings", &q)
}
