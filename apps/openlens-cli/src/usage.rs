//! `openlens-cli rhythm` (#1098, D-226): how often people come back
//! (`use.rhythm`), and `openlens-cli use-shape` (#1105, D-227): how many
//! days they are active, and who came and left (`use.shape`). Both through
//! the REST API, as the MCP `rhythm` and `use_shape` tools read them.

use openlens_agentkit::query_value;

use crate::{Client, out};

/// The arguments of `openlens-cli rhythm`.
#[derive(clap::Args, Debug)]
pub(crate) struct RhythmArgs {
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
}

/// `path` with the given values as its query.
pub(crate) fn with_query(path: String, values: &[(&str, Option<&String>)]) -> String {
    let q: Vec<String> = values
        .iter()
        .filter_map(|(k, v)| v.map(|v| format!("{k}={}", query_value(v))))
        .collect();
    if q.is_empty() {
        path
    } else {
        format!("{path}?{}", q.join("&"))
    }
}

/// `GET /api/projects/{project}/rhythm`, printed.
pub(crate) fn rhythm(c: &Client, a: &RhythmArgs) -> Result<bool, String> {
    let path = with_query(
        format!("/api/projects/{}/rhythm", query_value(&a.project)),
        &[
            ("env", a.env.as_ref()),
            ("role", a.role.as_ref()),
            ("release", a.release.as_ref()),
        ],
    );
    let (status, v) = c.call("GET", &path, None)?;
    out(&v);
    Ok(status == 200)
}

/// The arguments of `openlens-cli use-shape`.
#[derive(clap::Args, Debug)]
pub(crate) struct ShapeArgs {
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
    /// Only the use of this feature (its key in the map).
    #[arg(long)]
    feature: Option<String>,
    /// Only the people of this account (at least 3).
    #[arg(long)]
    account: Option<String>,
    /// `week`, `month` or `quarter` (the one that fits the app's rhythm
    /// when absent).
    #[arg(long)]
    period: Option<String>,
}

/// `GET /api/projects/{project}/use-shape`, printed.
pub(crate) fn shape(c: &Client, a: &ShapeArgs) -> Result<bool, String> {
    let path = with_query(
        format!("/api/projects/{}/use-shape", query_value(&a.project)),
        &[
            ("env", a.env.as_ref()),
            ("role", a.role.as_ref()),
            ("release", a.release.as_ref()),
            ("feature", a.feature.as_ref()),
            ("account", a.account.as_ref()),
            ("period", a.period.as_ref()),
        ],
    );
    let (status, v) = c.call("GET", &path, None)?;
    out(&v);
    Ok(status == 200)
}
