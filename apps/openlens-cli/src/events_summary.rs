//! `openlens-cli events-summary` (#1402): how many events match, day by day
//! and since the latest release (`events.summary`), through the REST API, as
//! the MCP `events_summary` tool reads them.

use crate::{Client, views};

/// The arguments of `openlens-cli events-summary`.
#[derive(clap::Args, Debug)]
pub(crate) struct EventsSummaryArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// The last days read, 1 to 90 (default 30).
    #[arg(long)]
    days: Option<u32>,
    /// One event, by its exact name.
    #[arg(long)]
    event: Option<String>,
    /// One family: page, click, form, feature, identify, error, vital,
    /// survey, custom or other.
    #[arg(long)]
    family: Option<String>,
    /// One person, by their exact id.
    #[arg(long)]
    person: Option<String>,
    /// Only on the pages whose address holds this text.
    #[arg(long)]
    path: Option<String>,
    /// Only the sessions in this browser.
    #[arg(long)]
    browser: Option<String>,
    /// An exact event name, an exact person id, or a part of a page's
    /// address.
    #[arg(long)]
    search: Option<String>,
    /// Environment (default production).
    #[arg(long)]
    env: Option<String>,
    /// Only this role.
    #[arg(long)]
    role: Option<String>,
    /// Only this release.
    #[arg(long)]
    release: Option<String>,
}

/// `GET /api/projects/{project}/events/summary`, printed.
pub(crate) fn run(c: &Client, a: &EventsSummaryArgs) -> Result<bool, String> {
    let days = a.days.map(|n| n.to_string());
    let q = [
        ("days", days.as_deref()),
        ("event", a.event.as_deref()),
        ("family", a.family.as_deref()),
        ("person", a.person.as_deref()),
        ("path", a.path.as_deref()),
        ("browser", a.browser.as_deref()),
        ("search", a.search.as_deref()),
        ("env", a.env.as_deref()),
        ("role", a.role.as_deref()),
        ("release", a.release.as_deref()),
    ];
    views::get(c, &a.project, "events/summary", &q)
}
