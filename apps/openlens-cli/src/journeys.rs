//! `openlens-cli journeys` (#1093, D-248): the paths people really take to
//! each success event (`journeys.export`), as a spec to write the app's
//! end-to-end tests from. The same answer as the MCP `real_journeys`.

use crate::{Client, views};

/// The arguments of `openlens-cli journeys`.
#[derive(clap::Args, Debug)]
pub(crate) struct JourneysArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// The environment to read (production when absent).
    #[arg(long)]
    env: Option<String>,
}

/// `GET /api/projects/{project}/journeys`, printed.
pub(crate) fn run(c: &Client, a: &JourneysArgs) -> Result<bool, String> {
    views::get(c, &a.project, "journeys", &[("env", a.env.as_deref())])
}
