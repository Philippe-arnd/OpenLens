//! `openlens-cli searches` (#1104) and `ai-outcomes` (#1101): what the app tells OpenLens on top of
//! the captured events, through the REST API.

use openlens_agentkit::query_value;

use crate::{Client, out};

// Not a doc comment: clap would show it as the whole CLI's description.
#[derive(clap::Subcommand)]
pub(crate) enum SignalsCmd {
    /// Searches with no result and help asked for (#1104, JSON), by page
    /// and feature, with the texts searched most (kept 90 days).
    Searches(SearchesArgs),
    /// What becomes of the AI features' answers (#1101, JSON): accepted,
    /// edited, rejected, retried, abandoned, per prompt version and model,
    /// with ranges and the newest version against the one before.
    AiOutcomes(AiOutcomesArgs),
}

/// The arguments of `openlens-cli ai-outcomes`.
#[derive(clap::Args, Debug)]
pub(crate) struct AiOutcomesArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// One feature key of the map.
    #[arg(long)]
    feature: Option<String>,
    /// Days of the period, 1 to 90 (30 when absent).
    #[arg(long)]
    days: Option<i64>,
    /// The environment (production when absent).
    #[arg(long)]
    env: Option<String>,
}

/// The arguments of `openlens-cli searches`.
#[derive(clap::Args, Debug)]
pub(crate) struct SearchesArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// One feature key of the map.
    #[arg(long)]
    feature: Option<String>,
    /// Days of the period, 1 to 90 (30 when absent).
    #[arg(long)]
    days: Option<i64>,
    /// The environment (production when absent).
    #[arg(long)]
    env: Option<String>,
    /// Texts listed, 1 to 200 (20 when absent).
    #[arg(long)]
    limit: Option<i64>,
}

/// `GET /api/projects/{project}/{tail}` with the parameters given, printed.
fn read(
    c: &Client,
    project: &str,
    tail: &str,
    params: &[(&str, Option<String>)],
) -> Result<bool, String> {
    let q: Vec<String> = params
        .iter()
        .filter_map(|(k, v)| v.as_ref().map(|v| format!("{k}={}", query_value(v))))
        .collect();
    let mut path = format!("/api/projects/{}/{tail}", query_value(project));
    if !q.is_empty() {
        path.push_str(&format!("?{}", q.join("&")));
    }
    let (status, v) = c.call("GET", &path, None)?;
    out(&v);
    Ok(status == 200)
}

/// Run one of them.
pub(crate) fn run(c: &Client, cmd: &SignalsCmd) -> Result<bool, String> {
    match cmd {
        SignalsCmd::AiOutcomes(a) => read(
            c,
            &a.project,
            "ai-outcomes",
            &[
                ("feature", a.feature.clone()),
                ("days", a.days.map(|n| n.to_string())),
                ("env", a.env.clone()),
            ],
        ),
        SignalsCmd::Searches(a) => read(
            c,
            &a.project,
            "searches",
            &[
                ("feature", a.feature.clone()),
                ("days", a.days.map(|n| n.to_string())),
                ("env", a.env.clone()),
                ("limit", a.limit.map(|n| n.to_string())),
            ],
        ),
    }
}
