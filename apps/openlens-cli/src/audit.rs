//! `openlens-cli audit` (#1414): the audit log (`audit.list`, admin token).

use crate::{Client, out, query_value};

/// Which entries to show.
#[derive(clap::Args)]
pub(crate) struct AuditArgs {
    /// In the code, the detail, the project or who did it.
    #[arg(long)]
    text: Option<String>,
    /// One project id. Default: the whole instance.
    #[arg(long)]
    project: Option<String>,
    /// A part of a name, an email or a token's label.
    #[arg(long)]
    actor: Option<String>,
    /// The entries older than this id: `before` of the last answer.
    #[arg(long)]
    before: Option<i64>,
    /// How many, 1000 at most.
    #[arg(long, default_value_t = 100)]
    limit: usize,
}

/// Print the entries as JSON, newest first: true when the server agreed.
pub(crate) fn run(c: &Client, a: &AuditArgs) -> Result<bool, String> {
    let mut path = format!("/api/audit?limit={}", a.limit);
    for (key, value) in [
        ("text", &a.text),
        ("project", &a.project),
        ("actor", &a.actor),
    ] {
        if let Some(v) = value {
            path.push_str(&format!("&{key}={}", query_value(v)));
        }
    }
    if let Some(id) = a.before {
        path.push_str(&format!("&before={id}"));
    }
    let (status, v) = c.call("GET", &path, None)?;
    out(&v);
    Ok((200..300).contains(&status))
}
