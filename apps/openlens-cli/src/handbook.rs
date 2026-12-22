//! `openlens-cli handbook` (#1081, D-174): the product handbook
//! (`features.handbook`), through the REST API, as the MCP `handbook`
//! tool reads it; `--markdown` prints its Markdown alone, to keep in the
//! app's repository.

use openlens_agentkit::query_value;

use crate::{Client, out};

/// The arguments of `openlens-cli handbook`.
#[derive(clap::Args, Debug)]
pub(crate) struct HandbookArgs {
    /// Project id.
    #[arg(long, default_value = "default")]
    project: String,
    /// The environment the health is read in (production when absent).
    #[arg(long)]
    env: Option<String>,
    /// Print the Markdown alone, not the JSON.
    #[arg(long)]
    markdown: bool,
}

/// `GET /api/projects/{project}/handbook`, printed.
pub(crate) fn run(c: &Client, a: &HandbookArgs) -> Result<bool, String> {
    let mut path = format!("/api/projects/{}/handbook", query_value(&a.project));
    if let Some(env) = &a.env {
        path.push_str(&format!("?env={}", query_value(env)));
    }
    let (status, v) = c.call("GET", &path, None)?;
    match v["markdown"].as_str() {
        Some(md) if a.markdown && status == 200 => print!("{md}"),
        _ => out(&v),
    }
    Ok(status == 200)
}
