//! The trimmed reads the MCP tools return (#690), from the CLI: `features
//! overview`, `features suggestions`, `features relations`, `insights` and
//! `kpi-report` print what `map_overview`, `suggest_map_changes`,
//! `feature_relations`, `insights` and `kpi_report` answer, through the
//! same REST routes (the engine's `featuremap.*` and `board.*` views).

use openlens_agentkit::query_value;

use crate::{Client, out};

/// `GET /api/projects/{project}/{tail}` with the `pairs` that were given
/// as its query, printed.
pub(crate) fn get(
    c: &Client,
    project: &str,
    tail: &str,
    pairs: &[(&str, Option<&str>)],
) -> Result<bool, String> {
    let q: Vec<String> = pairs
        .iter()
        .filter_map(|(k, v)| v.map(|v| format!("{k}={}", query_value(v))))
        .collect();
    let mut path = format!("/api/projects/{}/{tail}", query_value(project));
    if !q.is_empty() {
        path.push('?');
        path.push_str(&q.join("&"));
    }
    let (status, v) = c.call("GET", &path, None)?;
    out(&v);
    Ok(status == 200)
}

/// The arguments of `openlens-cli insights`.
#[derive(clap::Args, Debug)]
pub(crate) struct InsightsArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// Environment (default production).
    #[arg(long)]
    env: Option<String>,
    /// Only this role.
    #[arg(long)]
    role: Option<String>,
    /// Only this release.
    #[arg(long)]
    release: Option<String>,
    /// Only this kind of candidate (`families` names those there are).
    #[arg(long)]
    kind: Option<String>,
    /// Only when the smaller group has this many.
    #[arg(long)]
    min_size: Option<u32>,
    /// Only when the difference is this large, up or down, in the
    /// candidate's unit (a share: 0.1 is ten points).
    #[arg(long)]
    min_difference: Option<f64>,
    /// The order: p (default), difference or size.
    #[arg(long)]
    sort: Option<String>,
    /// Candidates listed, 1 to 100 (default 30).
    #[arg(long)]
    limit: Option<u32>,
}

/// `GET /api/projects/{project}/insights`, printed.
pub(crate) fn insights(c: &Client, a: &InsightsArgs) -> Result<bool, String> {
    let size = a.min_size.map(|n| n.to_string());
    let difference = a.min_difference.map(|n| n.to_string());
    let limit = a.limit.map(|n| n.to_string());
    let q = [
        ("env", a.env.as_deref()),
        ("role", a.role.as_deref()),
        ("release", a.release.as_deref()),
        ("kind", a.kind.as_deref()),
        ("min_size", size.as_deref()),
        ("min_difference", difference.as_deref()),
        ("sort", a.sort.as_deref()),
        ("limit", limit.as_deref()),
    ];
    get(c, &a.project, "insights", &q)
}

/// The arguments of `openlens-cli features relations`.
#[derive(clap::Args, Debug)]
pub(crate) struct RelationsArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// Only the relations of this feature key.
    #[arg(long)]
    feature: Option<String>,
    /// Only the pairs used together in this many sessions.
    #[arg(long)]
    min_together: Option<u32>,
    /// Only the pairs whose success differs by this much, 0 to 1.
    #[arg(long)]
    min_difference: Option<f64>,
    /// The order: together (default), lift, difference or p.
    #[arg(long)]
    sort: Option<String>,
    /// Relations listed, 1 to 200 (default 50).
    #[arg(long)]
    limit: Option<u32>,
}

/// `GET /api/projects/{project}/feature-map/relations`, printed.
pub(crate) fn relations(c: &Client, a: &RelationsArgs) -> Result<bool, String> {
    let together = a.min_together.map(|n| n.to_string());
    let difference = a.min_difference.map(|n| n.to_string());
    let limit = a.limit.map(|n| n.to_string());
    let q = [
        ("feature", a.feature.as_deref()),
        ("min_together", together.as_deref()),
        ("min_difference", difference.as_deref()),
        ("sort", a.sort.as_deref()),
        ("limit", limit.as_deref()),
    ];
    get(c, &a.project, "feature-map/relations", &q)
}
