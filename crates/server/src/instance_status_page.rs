//! The instance status page (#803, D-129): `/status` (HTML),
//! `/status.json`, `/status/badge.svg`, `/status/feed.atom` and
//! `/status/app.icon?n=<place>` (a section's app icon), for anyone; and
//! its settings, on Administration → Status page and
//! through the API.
//!
//! The same bounds as a project's page (D-079): a token from the
//! address's status bucket first, then one cached result
//! ([`crate::status_page::TTL`]), cleared when these settings or any
//! project's page settings change. Off, or with no project left to show,
//! every route answers 404 with no body.
//!
//! The routes cannot meet a project's page: `/status` and `/status.json`
//! have no slug segment, and `badge.svg`, `feed.atom` and `app.icon` hold
//! a dot, which
//! no slug may (`a-z`, `0-9` and `-`); the router also prefers these fixed
//! paths to `/status/{slug}`.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Form, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::{Json, Router};
use openlens_engine::commands::instance_status_page::{
    self as cmd, Entry, Get, GetInput, GetPublic, InstancePublic, PublicInput, SetInput, View,
};
use openlens_engine::commands::status_page::PublicAnnouncement;
use openlens_engine::commands::{Caller, Command, Error};
use serde::Deserialize;

use crate::AppState;
use crate::capture::Peer;
use crate::status_page::{
    absent, atom_of, badge_svg, limited, public_headers, state_badge, too_many,
};
use crate::web::html_page;

pub(crate) fn routes() -> Router<AppState> {
    let public = Router::new()
        .route("/status", get(page))
        .route("/status.json", get(json))
        .route("/status/badge.svg", get(badge))
        .route("/status/feed.atom", get(feed))
        .route(cmd::ICON_PATH, get(icon))
        .layer(tower_http::timeout::TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(10),
        ));
    Router::new()
        .merge(public)
        .route(
            "/settings/status-page",
            get(settings_page).post(settings_save),
        )
        .route("/api/status-page", get(api_get).put(api_set))
}

/// The page: from the cache, else `instance_status_page.public`. `Err`
/// is the status to answer with no body.
async fn load(state: &AppState) -> Result<Arc<InstancePublic>, StatusCode> {
    if let Some(v) = state.caches.instance_status.get(&()) {
        return Ok(v);
    }
    match GetPublic::run(state, &Caller::default(), PublicInput {}).await {
        Ok(v) => {
            let v = Arc::new(v);
            state.caches.instance_status.insert((), v.clone());
            Ok(v)
        }
        Err(Error::NotFound) => Err(StatusCode::NOT_FOUND),
        Err(e) => {
            tracing::warn!(error = %e, "instance status page could not be computed");
            Err(StatusCode::SERVICE_UNAVAILABLE)
        }
    }
}

/// The bucket, then the page; `Err` is the status to answer with (see
/// [`refused`]).
async fn gate(
    state: &AppState,
    peer: &Peer,
    headers: &HeaderMap,
) -> Result<Arc<InstancePublic>, StatusCode> {
    if limited(state, peer, headers) {
        return Err(StatusCode::TOO_MANY_REQUESTS);
    }
    load(state).await
}

/// The answer for a status [`gate`] refused with: 429 with its
/// `Retry-After`, 404 with no body, or the status alone.
fn refused(s: StatusCode) -> Response {
    match s {
        StatusCode::TOO_MANY_REQUESTS => too_many(),
        StatusCode::NOT_FOUND => absent(),
        s => s.into_response(),
    }
}

/// `GET /status[?app=<place>]`: with many apps, the one at that place is
/// open (#1156); any other value opens nothing.
async fn page(
    State(state): State<AppState>,
    peer: Peer,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let v = match gate(&state, &peer, &headers).await {
        Ok(v) => v,
        Err(s) => return refused(s),
    };
    let open = q.get("app").and_then(|n| n.parse().ok());
    let mut r = (
        StatusCode::OK,
        axum::response::Html(openlens_ui::instance_status_page(&v, open).into_string()),
    )
        .into_response();
    public_headers(&mut r, "public, max-age=30");
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; style-src 'self'; img-src 'self' data:; form-action 'none'; frame-ancestors 'none'; base-uri 'none'",
        ),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    r
}

/// `GET /status.json`.
async fn json(State(state): State<AppState>, peer: Peer, headers: HeaderMap) -> Response {
    let v = match gate(&state, &peer, &headers).await {
        Ok(v) => v,
        Err(s) => return refused(s),
    };
    let mut r = Json(&*v).into_response();
    public_headers(&mut r, "public, max-age=30");
    r.headers_mut().insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    r
}

#[derive(Deserialize, Default)]
pub(crate) struct BadgeQuery {
    #[serde(default)]
    window: Option<String>,
}

/// `GET /status/badge.svg[?window=state]`: the overall state. The
/// availability windows are a project's (its page's badge): sections have
/// no common availability.
async fn badge(
    State(state): State<AppState>,
    peer: Peer,
    headers: HeaderMap,
    Query(q): Query<BadgeQuery>,
) -> Response {
    let v = match gate(&state, &peer, &headers).await {
        Ok(v) => v,
        Err(s) => return refused(s),
    };
    if q.window.as_deref().is_some_and(|w| w != "state") {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let (label, value, colour) = state_badge(v.state);
    let mut r = badge_svg(&label, &value, colour).into_response();
    public_headers(&mut r, "public, max-age=60");
    let h = r.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("image/svg+xml"),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; sandbox"),
    );
    r
}

/// The Atom feed of the page's announcements, each titled with its
/// section's public name.
pub(crate) fn atom(v: &InstancePublic, page_url: &str) -> String {
    let items: Vec<(Option<&str>, &PublicAnnouncement)> = v
        .announcements
        .iter()
        .map(|a| (Some(a.project.as_str()), &a.item))
        .collect();
    atom_of(&v.name, &items, v.generated_at, page_url)
}

/// `GET /status/feed.atom`.
async fn feed(State(state): State<AppState>, peer: Peer, headers: HeaderMap) -> Response {
    let v = match gate(&state, &peer, &headers).await {
        Ok(v) => v,
        Err(s) => return refused(s),
    };
    let url = format!("{}{}", crate::public_url(&headers), cmd::PATH);
    let mut r = atom(&v, &url).into_response();
    public_headers(&mut r, "public, max-age=60");
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/atom+xml; charset=utf-8"),
    );
    r
}

#[derive(Deserialize, Default)]
pub(crate) struct IconQuery {
    #[serde(default)]
    n: Option<String>,
}

/// `GET /status/app.icon?n=<place>`: the app icon of the page's section
/// at that place (from 1), stored or its initial; never fetched. Only
/// sections the page shows answer: an id, a hidden project or a place
/// past the last section is a 404 with no body.
async fn icon(
    State(state): State<AppState>,
    peer: Peer,
    headers: HeaderMap,
    Query(q): Query<IconQuery>,
) -> Response {
    let v = match gate(&state, &peer, &headers).await {
        Ok(v) => v,
        Err(s) => return refused(s),
    };
    let section =
        q.n.as_deref()
            .and_then(|n| n.parse::<usize>().ok())
            .and_then(|n| n.checked_sub(1))
            .and_then(|k| v.sections.get(k));
    match section {
        Some(s) => crate::icon::stored_or_initial(&state, &s.project, &s.name),
        None => absent(),
    }
}

// Settings: the page's form and the API.

fn detail(v: &View) -> String {
    format!(
        "{} ({} projects, {} linked)",
        if v.settings.enabled { "on" } else { "off" },
        v.settings.projects.len(),
        v.settings.projects.iter().filter(|e| e.link).count()
    )
}

/// Saved: the old page goes at once.
fn saved(state: &AppState, headers: &HeaderMap, v: &View) {
    state.caches.instance_status.clear();
    crate::privacy::audit(state, headers, None, "instance_status_page.set", &detail(v));
}

/// The settings form as `instance_status_page.set`'s input: `enabled`,
/// `title`, and per listed project `show:<id>`, `name:<id>`, `link:<id>`
/// and `order:<id>`. Only the projects the form offers (`offered`) are read,
/// so the form's size bounds nothing but itself.
fn form_input(offered: &[String], f: &HashMap<String, String>) -> SetInput {
    let field = |k: String| f.get(&k).map(|v| v.trim().to_owned()).unwrap_or_default();
    let mut picked: Vec<(i64, usize, Entry)> = offered
        .iter()
        .enumerate()
        .filter(|(_, id)| f.contains_key(&format!("show:{id}")))
        .map(|(k, id)| {
            let order = field(format!("order:{id}")).parse().unwrap_or(i64::MAX);
            let entry = Entry {
                project: id.clone(),
                name: field(format!("name:{id}")),
                link: f.contains_key(&format!("link:{id}")),
            };
            (order, k, entry)
        })
        .collect();
    picked.sort_by_key(|(order, k, _)| (*order, *k));
    SetInput {
        enabled: Some(f.contains_key("enabled")),
        title: Some(field("title".into())),
        projects: Some(picked.into_iter().map(|(_, _, e)| e).collect()),
    }
}

/// The projects the form offers: those selected (in order), then the
/// other projects whose own page is on.
fn offered(v: &View) -> Vec<String> {
    let mut out: Vec<String> = v
        .settings
        .projects
        .iter()
        .map(|e| e.project.clone())
        .collect();
    for c in &v.candidates {
        if !out.contains(&c.project) {
            out.push(c.project.clone());
        }
    }
    out
}

fn rows(v: &View) -> Vec<openlens_ui::InstanceStatusRow> {
    offered(v)
        .into_iter()
        .map(|id| {
            let selected = v.settings.projects.iter().position(|e| e.project == id);
            let candidate = v.candidates.iter().find(|c| c.project == id);
            openlens_ui::InstanceStatusRow {
                name: candidate.map_or_else(|| id.clone(), |c| c.name.clone()),
                public_name: selected
                    .and_then(|k| v.settings.projects.get(k))
                    .map(|e| e.name.clone())
                    .unwrap_or_default(),
                slug: candidate.map(|c| c.slug.clone()),
                address: candidate.and_then(|c| c.address.clone()),
                link: selected
                    .and_then(|k| v.settings.projects.get(k))
                    .is_some_and(|e| e.link),
                shown: selected.is_some(),
                order: selected.map(|k| k + 1),
                project: id,
            }
        })
        .collect()
}

#[derive(Deserialize, Default)]
pub(crate) struct Done {
    #[serde(default)]
    done: Option<String>,
}

fn settings_html(v: &View, host: &str, notice: Option<&str>, error: Option<&str>) -> maud::Markup {
    openlens_ui::instance_status_settings(&openlens_ui::InstanceStatusSettings {
        enabled: v.settings.enabled,
        title: v.settings.title.clone(),
        url: format!("{host}{}", cmd::PATH),
        rows: rows(v),
        max: cmd::MAX_PROJECTS,
        notice,
        error,
    })
}

/// `GET /settings/status-page`.
async fn settings_page(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<Done>,
) -> Response {
    match Get::run(&state, &Caller::default(), GetInput {}).await {
        Ok(v) => html_page(
            StatusCode::OK,
            settings_html(
                &v,
                &crate::public_url(&headers),
                q.done.is_some().then_some("Saved."),
                None,
            ),
        ),
        Err(e) => html_page(
            StatusCode::SERVICE_UNAVAILABLE,
            openlens_ui::message("Can't do that", &e.to_string()),
        ),
    }
}

/// `POST /settings/status-page`: `instance_status_page.set`.
async fn settings_save(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(f): Form<HashMap<String, String>>,
) -> Response {
    let current = match Get::run(&state, &Caller::default(), GetInput {}).await {
        Ok(v) => v,
        Err(e) => {
            return html_page(
                StatusCode::SERVICE_UNAVAILABLE,
                openlens_ui::message("Can't do that", &e.to_string()),
            );
        }
    };
    let input = form_input(&offered(&current), &f);
    match cmd::Set::run(&state, &Caller::default(), input).await {
        Ok(v) => {
            saved(&state, &headers, &v);
            Redirect::to("/settings/status-page?done=1").into_response()
        }
        Err(e) => html_page(
            StatusCode::BAD_REQUEST,
            settings_html(
                &current,
                &crate::public_url(&headers),
                None,
                Some(&e.to_string()),
            ),
        ),
    }
}

fn failed(e: Error) -> Response {
    let (status, m) = match e {
        Error::NotFound => (StatusCode::NOT_FOUND, "not found".to_owned()),
        Error::Invalid(m) => (StatusCode::UNPROCESSABLE_ENTITY, m),
        Error::Unavailable(m) => (StatusCode::BAD_REQUEST, m),
        Error::Storage(m) => (StatusCode::INTERNAL_SERVER_ERROR, m),
    };
    crate::apierr::json(status, m)
}

/// `GET /api/status-page` (admin): `instance_status_page.get`.
async fn api_get(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(r) = crate::api::guard(&state, &headers) {
        return r;
    }
    match Get::run(&state, &Caller::default(), GetInput {}).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => failed(e),
    }
}

/// `PUT /api/status-page` (admin): `instance_status_page.set` (only the
/// fields given change).
async fn api_set(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(v): Json<serde_json::Value>,
) -> Response {
    if let Some(r) = crate::api::guard(&state, &headers) {
        return r;
    }
    let input: SetInput = match serde_json::from_value(v) {
        Ok(i) => i,
        Err(e) => {
            return crate::apierr::json(StatusCode::UNPROCESSABLE_ENTITY, e.to_string());
        }
    };
    match cmd::Set::run(&state, &Caller::default(), input).await {
        Ok(v) => {
            saved(&state, &headers, &v);
            Json(v).into_response()
        }
        Err(e) => failed(e),
    }
}
