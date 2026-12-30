//! `openlens-cli frictions` (#961): where people struggle across recorded
//! sessions (`frictions.list`), through the REST API, as the MCP
//! `frictions` tool reads it; and `openlens-cli feature-health` (#1062),
//! a feature's health in words (`features.health`), as the MCP
//! `feature_health` tool reads it.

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
    /// Only the sessions with an event in this environment (every one when
    /// absent).
    #[arg(long)]
    env: Option<String>,
    /// Only this kind: dead_click, rage, u_turn, correction, idle, error,
    /// failed_request, search_no_result or help.
    #[arg(long)]
    kind: Option<String>,
    /// Only the groups that touched this many sessions.
    #[arg(long)]
    min_sessions: Option<u32>,
    /// Only the groups with this share of their page's sessions, 0 to 1.
    #[arg(long)]
    min_share: Option<f64>,
    /// Only the groups whose share moved by this much, 0 to 1, up or down.
    #[arg(long)]
    min_difference: Option<f64>,
    /// The order: sessions, share, difference or p (default: the most
    /// sessions first, long pauses last).
    #[arg(long)]
    sort: Option<String>,
    /// Groups listed, 1 to 100 (default 20).
    #[arg(long)]
    limit: Option<u32>,
}

/// `GET /api/projects/{project}/frictions`, printed.
pub(crate) fn run(c: &Client, a: &FrictionsArgs) -> Result<bool, String> {
    let days = a.days.map(|n| n.to_string());
    let sessions = a.min_sessions.map(|n| n.to_string());
    let share = a.min_share.map(|n| n.to_string());
    let difference = a.min_difference.map(|n| n.to_string());
    let limit = a.limit.map(|n| n.to_string());
    let q = [
        ("days", days.as_deref()),
        ("feature", a.feature.as_deref()),
        ("path", a.path.as_deref()),
        ("release", a.release.as_deref()),
        ("segment", a.segment.as_deref()),
        ("env", a.env.as_deref()),
        ("kind", a.kind.as_deref()),
        ("min_sessions", sessions.as_deref()),
        ("min_share", share.as_deref()),
        ("min_difference", difference.as_deref()),
        ("sort", a.sort.as_deref()),
        ("limit", limit.as_deref()),
    ];
    views::get(c, &a.project, "frictions", &q)
}

/// The arguments of `openlens-cli feature-health`.
#[derive(clap::Args, Debug)]
pub(crate) struct FeatureHealthArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// The feature's key.
    key: String,
    /// The environment (production when absent).
    #[arg(long)]
    env: Option<String>,
}

/// `GET /api/projects/{project}/features/{key}/health`, printed.
pub(crate) fn health(c: &Client, a: &FeatureHealthArgs) -> Result<bool, String> {
    let tail = format!(
        "features/{}/health",
        openlens_agentkit::query_value(a.key.trim())
    );
    views::get(c, &a.project, &tail, &[("env", a.env.as_deref())])
}

/// The arguments of `openlens-cli feature-trend`.
#[derive(clap::Args, Debug)]
pub(crate) struct FeatureTrendArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// The feature's key.
    key: String,
    /// First day, YYYY-MM-DD (default: the last 28 whole days).
    #[arg(long)]
    from: Option<String>,
    /// Last day, YYYY-MM-DD (today when only --from is given).
    #[arg(long)]
    to: Option<String>,
    /// The environment (production when absent).
    #[arg(long)]
    env: Option<String>,
    /// Only this role.
    #[arg(long)]
    role: Option<String>,
    /// Only this release.
    #[arg(long)]
    release: Option<String>,
}

/// `GET /api/projects/{project}/features/{key}/trend`, printed.
pub(crate) fn trend(c: &Client, a: &FeatureTrendArgs) -> Result<bool, String> {
    let tail = format!(
        "features/{}/trend",
        openlens_agentkit::query_value(a.key.trim())
    );
    let pairs = [
        ("from", a.from.as_deref()),
        ("to", a.to.as_deref()),
        ("env", a.env.as_deref()),
        ("role", a.role.as_deref()),
        ("release", a.release.as_deref()),
    ];
    views::get(c, &a.project, &tail, &pairs)
}
