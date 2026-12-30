//! `openlens-cli findings` (#1144, D-209): list the conclusions recorded
//! on a project, record or revise one, close one (`findings.*` through
//! the REST API); and `openlens-cli next-actions` (#715).

use openlens_agentkit::query_value;
use serde_json::json;

use crate::{Body, Client, out};

/// The actions of `openlens-cli findings`.
#[derive(clap::Subcommand, Debug)]
pub(crate) enum FindingsCmd {
    /// The open findings, by the priority their author gave.
    List {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// One finding, with every version.
        #[arg(long)]
        id: Option<i64>,
        /// Only findings about this kind of thing.
        #[arg(long, value_parser = ["release", "ticket", "feature", "account", "app"])]
        kind: Option<String>,
        /// Only findings about this subject.
        #[arg(long)]
        subject: Option<String>,
        /// The closed ones too.
        #[arg(long)]
        closed: bool,
    },
    /// Record a conclusion, or revise one with --id (its earlier versions
    /// stay). OpenLens reads the numbers itself.
    Record {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// The finding to revise; without it, a new one is recorded.
        #[arg(long, conflicts_with_all = ["kind", "subject", "env"])]
        id: Option<i64>,
        /// release, ticket, feature, account or app.
        #[arg(long, required_unless_present = "id")]
        kind: Option<String>,
        /// A release's name, a ticket's fp, a feature key or an account.
        #[arg(long)]
        subject: Option<String>,
        /// The release's environment (default: production).
        #[arg(long)]
        env: Option<String>,
        /// The conclusion: a word of the list of its kind.
        #[arg(long)]
        conclusion: String,
        /// Why, in one paragraph, without user ids or contact details.
        #[arg(long)]
        reason: String,
        /// high, medium or low.
        #[arg(long)]
        priority: Option<String>,
        /// What to do next.
        #[arg(long)]
        next_step: Option<String>,
        /// A read its numbers come from (repeat it, 5 at most): kpis,
        /// kpi:<key>, release_report, feature_health, error:<fingerprint>…
        #[arg(long = "read")]
        reads: Vec<String>,
    },
    /// Close a finding that no longer holds, or that was acted on.
    Close {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
        /// Its id, from `findings list`.
        #[arg(long)]
        id: i64,
        /// Why.
        #[arg(long)]
        reason: String,
    },
}

/// Run one action and print what the server answers.
pub(crate) fn run(c: &Client, a: &FindingsCmd) -> Result<bool, String> {
    let at = |p: &str, tail: &str| format!("/api/projects/{}/findings{tail}", query_value(p));
    let (status, v) = match a {
        FindingsCmd::List {
            project,
            id,
            kind,
            subject,
            closed,
        } => {
            let mut q = vec![format!("closed={closed}")];
            if let Some(i) = id {
                q.push(format!("id={i}"));
            }
            for (k, v) in [("kind", kind), ("subject", subject)] {
                if let Some(v) = v {
                    q.push(format!("{k}={}", query_value(v)));
                }
            }
            c.call("GET", &at(project, &format!("?{}", q.join("&"))), None)?
        }
        FindingsCmd::Record {
            project,
            id,
            kind,
            subject,
            env,
            conclusion,
            reason,
            priority,
            next_step,
            reads,
        } => {
            let tail = id.map_or_else(String::new, |i| format!("/{i}/revise"));
            let body = json!({
                "kind": kind,
                "subject": subject,
                "environment": env,
                "conclusion": conclusion,
                "reason": reason,
                "priority": priority,
                "next_step": next_step,
                "reads": reads,
            });
            c.call("POST", &at(project, &tail), Some(Body::Json(body)))?
        }
        FindingsCmd::Close {
            project,
            id,
            reason,
        } => {
            let body = Some(Body::Json(json!({ "reason": reason })));
            c.call("POST", &at(project, &format!("/{id}/close")), body)?
        }
    };
    out(&v);
    Ok(status == 200)
}

/// `GET /api/projects/{project}/next-actions/{action}/curve`, printed.
pub(crate) fn action_curve(c: &Client, project: &str, id: &str) -> Result<bool, String> {
    let path = format!(
        "/api/projects/{}/next-actions/{}/curve",
        query_value(project),
        query_value(id)
    );
    let (status, v) = c.call("GET", &path, None)?;
    out(&v);
    Ok(status == 200)
}

/// `GET /api/projects/{project}/next-actions/history`, printed.
pub(crate) fn action_history(
    c: &Client,
    project: &str,
    state: Option<&str>,
    page: usize,
) -> Result<bool, String> {
    let path = format!(
        "/api/projects/{}/next-actions/history?state={}&page={page}",
        query_value(project),
        query_value(state.unwrap_or("all"))
    );
    let (status, v) = c.call("GET", &path, None)?;
    out(&v);
    Ok(status == 200)
}

/// `GET /api/projects/{project}/next-actions`, printed.
pub(crate) fn next_actions(c: &Client, project: &str, state: Option<&str>) -> Result<bool, String> {
    let q = state.map_or_else(String::new, |s| format!("?state={}", query_value(s)));
    let (status, v) = c.call(
        "GET",
        &format!("/api/projects/{}/next-actions{q}", query_value(project)),
        None,
    )?;
    out(&v);
    Ok(status == 200)
}
