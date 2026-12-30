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
    self as cmd, Get, GetInput, GetPublic, InstancePublic, OneProject, PublicInput, SetInput, View,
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

/// What a line of the settings page posts: the page's switch, its title, or
/// one project (its switch, or its form).
#[derive(Deserialize, Default)]
struct SettingsForm {
    #[serde(default)]
    enabled: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    project: Option<String>,
    /// `on` or `off`: the switch of a project.
    #[serde(default)]
    show: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    link: Option<String>,
    #[serde(default)]
    place: Option<String>,
}

impl SettingsForm {
    /// The line it comes from, to open it again when it is refused; none
    /// for a switch.
    fn line(&self) -> Option<String> {
        if self.title.is_some() {
            return Some("title".into());
        }
        let form = self.name.is_some();
        self.project
            .as_ref()
            .filter(|_| form)
            .map(|p| format!("p-{p}"))
    }

    fn input(self) -> SetInput {
        let form = self.name.is_some();
        let place = self.place.and_then(|n| n.trim().parse().ok());
        SetInput {
            enabled: self.enabled.map(|v| v == "on"),
            title: self.title,
            projects: None,
            show: self.project.map(|project| OneProject {
                project,
                on: self.show.map(|v| v == "on"),
                name: self.name,
                // A box that is not ticked sends nothing.
                link: form.then(|| self.link.is_some()),
                place,
            }),
        }
    }
}

/// The projects chosen in order, then those whose own page is on, then the
/// others.
fn rows(v: &View, all: Vec<openlens_meta::Project>) -> Vec<openlens_ui::InstanceStatusRow> {
    let chosen = &v.settings.projects;
    let mut rows: Vec<openlens_ui::InstanceStatusRow> = all
        .into_iter()
        .map(|p| {
            let place = chosen.iter().position(|e| e.project == p.id);
            let entry = place.and_then(|k| chosen.get(k));
            let candidate = v.candidates.iter().find(|c| c.project == p.id);
            openlens_ui::InstanceStatusRow {
                public_name: entry.map(|e| e.name.clone()).unwrap_or_default(),
                link: entry.is_some_and(|e| e.link),
                environments: candidate.map(|c| c.environments.clone()),
                address: candidate.and_then(|c| c.address.clone()),
                place: place.map(|k| k + 1),
                name: p.name,
                project: p.id,
            }
        })
        .collect();
    rows.sort_by_key(|r| (r.place.unwrap_or(usize::MAX), r.environments.is_none()));
    rows
}

#[derive(Deserialize, Default)]
pub(crate) struct Done {
    #[serde(default)]
    done: Option<String>,
    /// The line to open.
    #[serde(default)]
    edit: Option<String>,
}

/// The settings page, read again: with `errors` it answers 400.
async fn settings_view(
    state: &AppState,
    headers: &HeaderMap,
    open: Option<&str>,
    notice: Option<&str>,
    errors: openlens_ui::FormErrors,
) -> Response {
    let unread = |why: &str| {
        html_page(
            StatusCode::SERVICE_UNAVAILABLE,
            openlens_ui::message("Can't do that", why),
        )
    };
    let v = match Get::run(state, &Caller::default(), GetInput {}).await {
        Ok(v) => v,
        Err(e) => return unread(&e.to_string()),
    };
    let all = match state.meta.projects() {
        Ok(all) => all,
        Err(err) => {
            tracing::error!(%err, "the projects of the status page were not read");
            return unread("The projects could not be read now. Try again.");
        }
    };
    let status = if errors.is_empty() {
        StatusCode::OK
    } else {
        StatusCode::BAD_REQUEST
    };
    let host = crate::public_url(headers);
    let page = openlens_ui::instance_status_settings(&openlens_ui::InstanceStatusSettings {
        enabled: v.settings.enabled,
        title: v.settings.title.clone(),
        url: format!("{host}{}", cmd::PATH),
        rows: rows(&v, all),
        max: cmd::MAX_PROJECTS,
        open,
        notice,
        errors,
    });
    html_page(status, page)
}

/// `GET /settings/status-page[?edit=<line>]`.
async fn settings_page(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<Done>,
) -> Response {
    let none = openlens_ui::FormErrors::new();
    let said = q.done.is_some().then_some("Saved.");
    settings_view(&state, &headers, q.edit.as_deref(), said, none).await
}

/// `POST /settings/status-page`: `instance_status_page.set`.
async fn settings_save(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(f): Form<SettingsForm>,
) -> Response {
    let line = f.line();
    let (title, name) = (f.title.clone(), f.name.clone());
    let project = f.project.as_ref().map(|p| p.trim().to_owned());
    match cmd::Set::run(&state, &Caller::default(), f.input()).await {
        Ok(v) => {
            saved(&state, &headers, &v);
            // Back to the line changed: only the id of a project that exists
            // goes in the address.
            let at = v
                .candidates
                .iter()
                .find(|c| Some(&c.project) == project.as_ref());
            let at = at.map(|c| format!("#line-p-{}", c.project));
            let to = format!("/settings/status-page?done=1{}", at.unwrap_or_default());
            Redirect::to(&to).into_response()
        }
        Err(e) => {
            let mut errors = openlens_ui::FormErrors::form(&e.to_string());
            if let Some(t) = &title {
                errors = errors.keep("title", t);
            }
            if let Some(n) = &name {
                errors = errors.keep("name", n);
            }
            settings_view(&state, &headers, line.as_deref(), None, errors).await
        }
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
