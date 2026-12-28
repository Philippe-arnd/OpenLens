//! `openlens-cli status-page` (#561, D-079): show or change the public
//! status page's settings (`status_page.get`, `status_page.set`), and read
//! the page itself as JSON; and the same for the instance status page
//! (#803, `instance_status_page.*`, admin token).

use clap::Subcommand;
use serde_json::{Value, json};

use openlens_agentkit::slug_path;

use crate::{Body, Client, out, query_value};

#[derive(Subcommand)]
pub(crate) enum StatusPageCmd {
    /// The settings: on or off, the address, the components and the
    /// environments that can be shown.
    Show {
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// Change the settings: only what is given changes.
    Set {
        /// Serve the page.
        #[arg(long, conflicts_with = "off")]
        on: bool,
        /// Stop serving it (the address is kept).
        #[arg(long)]
        off: bool,
        /// The address, `/status/<slug>`: 3 to 40 of a-z, 0-9 and -.
        #[arg(long)]
        slug: Option<String>,
        /// A component as `environment=Public name` (production is always
        /// first); repeat for several. Given once, the list replaces the
        /// current one.
        #[arg(long = "component")]
        components: Vec<String>,
        /// Show this component's response time; repeat for several.
        #[arg(long = "response-time")]
        response_time: Vec<String>,
        /// Link the page's icon and name to the app address (public; off
        /// by default).
        #[arg(long, conflicts_with = "no_link")]
        link: bool,
        /// Remove that link.
        #[arg(long)]
        no_link: bool,
        /// Project id.
        #[arg(long, default_value = "default")]
        project: String,
    },
    /// The public page as JSON, what anyone reads at `/status/<slug>.json`.
    Public {
        /// The page's slug.
        slug: String,
    },
    /// The instance status page's settings (admin token): on or off, the
    /// title, the projects shown and those that may be.
    InstanceShow,
    /// Change the instance status page: only what is given changes.
    InstanceSet {
        /// Serve `/status`.
        #[arg(long, conflicts_with = "off")]
        on: bool,
        /// Stop serving it.
        #[arg(long)]
        off: bool,
        /// The page's title.
        #[arg(long)]
        title: Option<String>,
        /// A project shown, as `project-id` or `project-id=Public name`, in
        /// the page's order; repeat for several. Given once, the list
        /// replaces the current one.
        #[arg(long = "project")]
        projects: Vec<String>,
        /// Link this project's icon and name to its app address (public;
        /// off by default); repeat for several. Read with `--project`.
        #[arg(long = "link")]
        links: Vec<String>,
    },
    /// The instance status page as JSON, what anyone reads at
    /// `/status.json`.
    InstancePublic,
}

/// The body of `PUT /api/status-page`.
pub(crate) fn instance_body(
    on: bool,
    off: bool,
    title: Option<&str>,
    projects: &[String],
    links: &[String],
) -> Result<Value, String> {
    let mut body = serde_json::Map::new();
    if on || off {
        body.insert("enabled".into(), json!(on));
    }
    if let Some(t) = title {
        body.insert("title".into(), json!(t));
    }
    if !projects.is_empty() {
        let list = projects
            .iter()
            .map(|raw| {
                let (id, name) = raw.split_once('=').unwrap_or((raw, ""));
                let id = id.trim();
                if id.is_empty() {
                    return Err(format!("--project {raw:?}: project-id=Public name"));
                }
                let link = links.iter().any(|l| l.trim() == id);
                Ok(json!({ "project": id, "name": name.trim(), "link": link }))
            })
            .collect::<Result<Vec<_>, _>>()?;
        body.insert("projects".into(), Value::Array(list));
    }
    Ok(Value::Object(body))
}

/// `environment=Public name` as a component.
fn component(raw: &str, response_time: &[String]) -> Result<Value, String> {
    let (env, name) = raw.split_once('=').unwrap_or((raw, ""));
    let env = env.trim();
    if env.is_empty() {
        return Err(format!("--component {raw:?}: environment=Public name"));
    }
    Ok(json!({
        "environment": env,
        "name": name.trim(),
        "response_time": response_time.iter().any(|r| r.trim() == env),
    }))
}

/// The body of `PUT /api/projects/{id}/status-page`.
pub(crate) fn set_body(
    on: bool,
    off: bool,
    slug: Option<&str>,
    components: &[String],
    response_time: &[String],
    link: Option<bool>,
) -> Result<Value, String> {
    let mut body = serde_json::Map::new();
    if on || off {
        body.insert("enabled".into(), json!(on));
    }
    if let Some(l) = link {
        body.insert("link".into(), json!(l));
    }
    if let Some(s) = slug {
        body.insert("slug".into(), json!(s));
    }
    if !components.is_empty() {
        let list = components
            .iter()
            .map(|c| component(c, response_time))
            .collect::<Result<Vec<_>, _>>()?;
        body.insert("components".into(), Value::Array(list));
    }
    Ok(Value::Object(body))
}

/// Run one `status-page` subcommand: true when the server agreed.
pub(crate) fn run(c: &Client, cmd: &StatusPageCmd) -> Result<bool, String> {
    let at = |project: &str| format!("/api/projects/{}/status-page", query_value(project));
    let (status, v): (u16, Value) = match cmd {
        StatusPageCmd::Show { project } => c.call("GET", &at(project), None)?,
        StatusPageCmd::Set {
            on,
            off,
            slug,
            components,
            response_time,
            link,
            no_link,
            project,
        } => {
            let link = (*link || *no_link).then_some(*link);
            let body = set_body(*on, *off, slug.as_deref(), components, response_time, link)?;
            c.call("PUT", &at(project), Some(Body::Json(body)))?
        }
        StatusPageCmd::Public { slug } => c.call("GET", &slug_path(slug)?, None)?,
        StatusPageCmd::InstanceShow => c.call("GET", "/api/status-page", None)?,
        StatusPageCmd::InstanceSet {
            on,
            off,
            title,
            projects,
            links,
        } => {
            let body = instance_body(*on, *off, title.as_deref(), projects, links)?;
            c.call("PUT", "/api/status-page", Some(Body::Json(body)))?
        }
        StatusPageCmd::InstancePublic => c.call("GET", "/status.json", None)?,
    };
    out(&v);
    Ok((200..300).contains(&status))
}
