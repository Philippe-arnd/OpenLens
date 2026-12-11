//! `openlens-cli frictions` (#961): where people struggle across recorded
//! sessions (`frictions.list`), through the REST API, as the MCP
//! `frictions` tool reads it.

use crate::{Client, views};

/// The arguments of `openlens-cli frictions`.
#[derive(clap::Args, Debug)]
pub(crate) struct FrictionsArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// The window, in days ending now (1 to 14, default 7).
    #[arg(long)]
    days: Option<u32>,
    /// Only the moments on this feature.
    #[arg(long)]
    feature: Option<String>,
    /// Only the moments on this page.
    #[arg(long)]
    path: Option<String>,
    /// Only the sessions of this release.
    #[arg(long)]
    release: Option<String>,
    /// `errors`: only the sessions with an error or a failed request.
    #[arg(long)]
    segment: Option<String>,
}

/// `GET /api/projects/{project}/frictions`, printed.
pub(crate) fn run(c: &Client, a: &FrictionsArgs) -> Result<bool, String> {
    let days = a.days.map(|n| n.to_string());
    let q = [
        ("days", days.as_deref()),
        ("feature", a.feature.as_deref()),
        ("path", a.path.as_deref()),
        ("release", a.release.as_deref()),
        ("segment", a.segment.as_deref()),
    ];
    views::get(c, &a.project, "frictions", &q)
}
