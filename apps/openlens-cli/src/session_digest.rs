//! `openlens-cli session-digest <session>` (#961): one recorded session as
//! a short timeline of moments (`replays.digest`), through the REST API,
//! as the MCP `session_digest` tool reads it.

use openlens_agentkit::query_value;

use crate::{Client, views};

/// The arguments of `openlens-cli session-digest`.
#[derive(clap::Args, Debug)]
pub(crate) struct SessionDigestArgs {
    /// The session id.
    session: String,
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// Only moments from this many seconds into the recording.
    #[arg(long)]
    from: Option<u32>,
    /// Only moments up to this many seconds into the recording.
    #[arg(long)]
    to: Option<u32>,
}

/// `GET /api/projects/{project}/replays/{session}/digest`, printed.
pub(crate) fn run(c: &Client, a: &SessionDigestArgs) -> Result<bool, String> {
    let (from, to) = (a.from.map(|n| n.to_string()), a.to.map(|n| n.to_string()));
    let q = [("from", from.as_deref()), ("to", to.as_deref())];
    let tail = format!("replays/{}/digest", query_value(&a.session));
    views::get(c, &a.project, &tail, &q)
}
