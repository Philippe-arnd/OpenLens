//! *Connect an app* (#841, step 3 of *Get started*): the person names the
//! app and gives its addresses with their environment; the project is
//! created with them (the production address becomes the app address,
//! the others host rules), then the prompt for that project is shown with
//! "I sent it to my agent", which records the hand-over on *Setup
//! progress* (`setup.handed`, an audit entry the timeline shows).

use std::collections::HashMap;

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use openlens_engine::environments as env;
use openlens_ui::{APP_ENVIRONMENTS, FIRST_ROWS, MAX_ROWS};
use serde::Deserialize;

use crate::AppState;
use crate::web::html_page;

/// The zone a new project starts in: the person's, else UTC (#799).
fn zone_of(viewer: &crate::auth::Viewer) -> String {
    viewer
        .tz
        .as_deref()
        .filter(|t| t.parse::<chrono_tz::Tz>().is_ok())
        .unwrap_or("UTC")
        .to_owned()
}

#[derive(Deserialize, Default)]
pub(crate) struct RowsQuery {
    #[serde(default)]
    rows: Option<usize>,
}

/// Who may connect an app: an admin, or an App maintainer, whose new
/// project then joins their projects (#841, #844, D-134).
fn may_connect(viewer: &crate::auth::Viewer) -> Option<Response> {
    (!viewer.admin && !viewer.maintainer).then(|| {
        html_page(
            StatusCode::FORBIDDEN,
            openlens_ui::message(
                "Read-only",
                "Your role can look but not change things. Ask an admin to make you an App maintainer.",
            ),
        )
    })
}

/// `GET /setup/app`.
pub(crate) async fn page(
    crate::access::Signed(viewer): crate::access::Signed,
    Query(q): Query<RowsQuery>,
) -> Response {
    if let Some(r) = may_connect(&viewer) {
        return r;
    }
    let zone = zone_of(&viewer);
    let v = openlens_ui::ConnectApp {
        rows: q.rows.unwrap_or(FIRST_ROWS),
        zone: &zone,
        ..openlens_ui::ConnectApp::default()
    };
    html_page(StatusCode::OK, openlens_ui::connect_app_page(&v))
}

/// What the form sent, checked: the name, the zone, and each address's
/// origin with its environment, in the order typed.
struct Sent {
    name: String,
    zone: String,
    hosts: Vec<(String, String)>,
}

/// Reads the form. `Err`: the message for the person.
fn read(f: &HashMap<String, String>, zone: &str) -> (Vec<(String, String)>, Result<Sent, String>) {
    let field = |k: &str| f.get(k).map_or("", |v| v.trim());
    let mut typed = Vec::new();
    let mut error = None;
    for i in 0..MAX_ROWS {
        let raw = field(&format!("url{i}"));
        let e = field(&format!("env{i}"));
        let e = if APP_ENVIRONMENTS.contains(&e) {
            e
        } else {
            "production"
        };
        if raw.is_empty() {
            continue;
        }
        match crate::icon::origin(raw) {
            Some(o) => typed.push((o, e.to_owned())),
            None => {
                typed.push((raw.chars().take(300).collect(), e.to_owned()));
                error.get_or_insert_with(|| {
                    format!("Address {} must start with https:// (or http://).", i + 1)
                });
            }
        }
    }
    let name = field("name").to_owned();
    if name.is_empty() || name.chars().count() > 80 {
        error.get_or_insert_with(|| "The name must be 1-80 characters.".to_owned());
    }
    if !typed.iter().any(|(_, e)| e == "production") {
        error.get_or_insert_with(|| {
            "Give the production address: where your users open the app.".to_owned()
        });
    }
    let zone = match field("timezone") {
        "" => Ok(zone.to_owned()),
        t => crate::api::check_timezone(t).map_err(str::to_owned),
    };
    let sent = match (error, zone) {
        (Some(e), _) | (None, Err(e)) => Err(e),
        (None, Ok(zone)) => Ok(Sent {
            name,
            zone,
            hosts: typed.clone(),
        }),
    };
    (typed, sent)
}

/// `POST /setup/app`: "Add an address" (`more`) shows the form again with
/// one more row; otherwise the project is created with its addresses.
pub(crate) async fn create(
    crate::access::Signed(viewer): crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    if let Some(r) = may_connect(&viewer) {
        return r;
    }
    let zone = zone_of(&viewer);
    let rows: usize = f
        .get("rows")
        .and_then(|r| r.parse().ok())
        .unwrap_or(FIRST_ROWS);
    let (typed, sent) = read(&f, &zone);
    let name = f.get("name").map_or("", |n| n.trim());
    let again = |rows: usize, error: Option<&str>, status: StatusCode| {
        let v = openlens_ui::ConnectApp {
            rows,
            name,
            hosts: &typed,
            zone: &zone,
            error,
        };
        html_page(status, openlens_ui::connect_app_page(&v))
    };
    if f.contains_key("more") {
        return again((rows + 1).min(MAX_ROWS), None, StatusCode::OK);
    }
    let s = match sent {
        Ok(s) => s,
        Err(e) => return again(rows, Some(&e), StatusCode::UNPROCESSABLE_ENTITY),
    };
    let app_url = s
        .hosts
        .iter()
        .find(|(_, e)| e == "production")
        .map(|(o, _)| o.clone())
        .unwrap_or_default();
    let (meta, n, z, u) = (
        state.meta.clone(),
        s.name.clone(),
        s.zone.clone(),
        app_url.clone(),
    );
    let maintainer = viewer.maintainer.then(|| viewer.id.clone());
    let made = tokio::task::spawn_blocking(move || {
        let p = meta.create_project(&n, None)?;
        meta.set_project_timezone(&p.id, &z)?;
        meta.set_project_setting(&p.id, "app_url", &u)?;
        if let Some(m) = maintainer {
            meta.grant_project_to_user(&m, &p.id)?;
        }
        Ok::<_, openlens_meta::MetaError>(p.id)
    })
    .await;
    let id = match made {
        Ok(Ok(id)) => id,
        Ok(Err(_)) => {
            return again(
                rows,
                Some("A project with that name already exists."),
                StatusCode::CONFLICT,
            );
        }
        Err(_) => return again(rows, Some("Try again."), StatusCode::INTERNAL_SERVER_ERROR),
    };
    crate::privacy::audit(
        &state,
        &headers,
        Some(&id),
        "project.create",
        "connect an app",
    );
    // The address's host is production; every other address gets its
    // environment's rule. A new project has no events to re-label.
    let (st, pid, hosts) = (state.clone(), id.clone(), s.hosts);
    let rules = tokio::task::spawn_blocking(move || {
        let _ = crate::environments::classify_app_host(&st, &pid, &app_url);
        for (origin, e) in hosts.iter().filter(|(o, _)| *o != app_url) {
            let Some(host) = openlens_event::host_of(origin) else {
                continue;
            };
            let c = crate::environments::RuleChange {
                environment_rule: Some(env::Rule {
                    host,
                    env: e.clone(),
                }),
                relabel: Some(false),
                ..Default::default()
            };
            if let Err((_, err)) = crate::environments::change(&st, &pid, &c) {
                tracing::warn!(project = %pid, %err, "connect an app: host rule not saved");
            }
        }
    })
    .await;
    if rules.is_err() {
        tracing::warn!(project = %id, "connect an app: host rules not saved");
    }
    Redirect::to(&format!("/p/{id}/setup/prompt")).into_response()
}

/// The project's addresses with their environment, for its prompt: the
/// app address, then the host rules.
fn hosts_of(state: &AppState, id: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(Some(u)) = state.meta.project_setting(id, "app_url")
        && !u.is_empty()
    {
        out.push((u, "production".to_owned()));
    }
    let app = out.first().and_then(|(u, _)| openlens_event::host_of(u));
    for r in &crate::environments::current(state, id).rules.rules {
        if r.env != env::IGNORE && app.as_deref() != Some(r.host.as_str()) {
            out.push((r.host.clone(), r.env.clone()));
        }
    }
    out
}

/// `GET /p/{project}/setup/prompt`: the prompt for the project.
pub(crate) async fn prompt(
    _: crate::access::ProjectWire,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
) -> Response {
    let meta = state.meta.clone();
    let id = project.clone();
    let Ok(Ok(Some(p))) = tokio::task::spawn_blocking(move || meta.project(&id)).await else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let url = crate::public_url(&headers);
    let hosts = hosts_of(&state, &p.id);
    let text = openlens_ui::project_prompt(&url, &p.id, &p.name, &hosts);
    html_page(
        StatusCode::OK,
        openlens_ui::app_prompt_page(&openlens_ui::AppPrompt {
            id: &p.id,
            name: &p.name,
            key: &p.api_key,
            prompt: &text,
        }),
    )
}

/// `POST /p/{project}/setup/handed`: "I sent it to my agent", shown on
/// the project's *Setup progress* timeline.
pub(crate) async fn handed(
    _: crate::access::ProjectWire,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
) -> Response {
    crate::privacy::audit(&state, &headers, Some(&project), "setup.handed", "");
    Redirect::to(&format!("/p/{project}/setup?done=handed")).into_response()
}
