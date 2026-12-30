//! `openlens-cli flag-effects` (#1395): what changes with each feature flag
//! (`flags.effects`), through the REST API, as the MCP `flag_effects` tool
//! reads it.

use crate::{Client, views};

/// The arguments of `openlens-cli flag-effects`.
#[derive(clap::Args, Debug)]
pub(crate) struct FlagEffectsArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// The last days compared, 1 to 90 (default 30).
    #[arg(long)]
    days: Option<u32>,
    /// Environment (default: production).
    #[arg(long)]
    env: Option<String>,
}

/// `GET /api/projects/{project}/flag-effects`, printed.
pub(crate) fn run(c: &Client, a: &FlagEffectsArgs) -> Result<bool, String> {
    let days = a.days.map(|n| n.to_string());
    let q = [("days", days.as_deref()), ("env", a.env.as_deref())];
    views::get(c, &a.project, "flag-effects", &q)
}
