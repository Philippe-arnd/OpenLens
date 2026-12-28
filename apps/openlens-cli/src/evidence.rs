//! `openlens-cli evidence` (#1095, D-243): what the data allow to say,
//! through the REST API, as the MCP `evidence_*` tools read it. It prints
//! numbers and never a verdict.

use clap::Subcommand;
use openlens_agentkit::query_value;

use crate::{Client, out};

#[derive(Subcommand, Debug)]
pub(crate) enum EvidenceCmd {
    /// A share before and after a change, with the range of the true
    /// difference: it holds however often you look.
    Compare(CompareArgs),
}

/// The arguments of `openlens-cli evidence compare`.
#[derive(clap::Args, Debug)]
pub(crate) struct CompareArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// errors, task_completion, not_great, lcp, inp or cls.
    #[arg(long)]
    measure: String,
    /// A feature's key: only what happens on it.
    #[arg(long)]
    feature: Option<String>,
    /// A release, against the days before it.
    #[arg(long, conflicts_with = "flag")]
    release: Option<String>,
    /// A flag: the sessions with it on against the others, since --from.
    #[arg(long, requires = "from")]
    flag: Option<String>,
    /// First day of the later side (YYYY-MM-DD). Keep it the same at
    /// every look.
    #[arg(long, required_unless_present = "release")]
    from: Option<String>,
    /// Its last day (default: today).
    #[arg(long)]
    to: Option<String>,
    /// First day compared with (default: 28 days before --base-to).
    #[arg(long)]
    base_from: Option<String>,
    /// Last day compared with (default: the day before the change).
    #[arg(long)]
    base_to: Option<String>,
    /// The size of change that matters to you: 0.05 is 5 points.
    #[arg(long)]
    effect: Option<f64>,
    /// The rate of false alarms you accept (default: 0.05).
    #[arg(long)]
    false_alarm: Option<f64>,
    /// The environment (production when absent).
    #[arg(long)]
    env: Option<String>,
}

/// `GET /api/projects/{project}/evidence/{read}`, printed.
fn get(
    c: &Client,
    project: &str,
    read: &str,
    query: &[(&str, Option<String>)],
) -> Result<bool, String> {
    let q: Vec<String> = query
        .iter()
        .filter_map(|(k, v)| Some(format!("{k}={}", query_value(v.as_deref()?))))
        .collect();
    let path = format!(
        "/api/projects/{}/evidence/{read}?{}",
        query_value(project),
        q.join("&")
    );
    let (status, v) = c.call("GET", &path, None)?;
    out(&v);
    Ok(status == 200)
}

/// Run one read.
pub(crate) fn run(c: &Client, action: EvidenceCmd) -> Result<bool, String> {
    let number = |v: Option<f64>| v.map(|v| v.to_string());
    match action {
        EvidenceCmd::Compare(a) => get(
            c,
            &a.project,
            "compare",
            &[
                ("measure", Some(a.measure)),
                ("feature", a.feature),
                ("release", a.release),
                ("flag", a.flag),
                ("from", a.from),
                ("to", a.to),
                ("base_from", a.base_from),
                ("base_to", a.base_to),
                ("effect", number(a.effect)),
                ("false_alarm", number(a.false_alarm)),
                ("env", a.env),
            ],
        ),
    }
}
