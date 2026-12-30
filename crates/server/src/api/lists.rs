//! The lists of UI v4 through the API: each route runs its engine command.

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::get;
use openlens_engine::commands::{Caller, Command, events, explore, flags, pages, replays};
use serde::Deserialize;

use super::actions::{answer, open};
use super::{FilterQuery, err};
use crate::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{project}/events/summary", get(event_numbers))
        .route("/api/projects/{project}/forms", get(forms))
        .route("/api/projects/{project}/pages", get(pages_list))
        .route("/api/projects/{project}/recordings", get(recordings))
        .route("/api/projects/{project}/flag-effects", get(flag_effects))
}

/// The number in `raw`, none when it is absent or empty: a query takes no
/// numbers.
fn number<T: std::str::FromStr>(raw: Option<&str>, name: &str) -> Result<Option<T>, Box<Response>> {
    raw.map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| {
            v.parse().map_err(|_| {
                Box::new(err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    &format!("{name} must be a whole number"),
                ))
            })
        })
        .transpose()
}

#[derive(Deserialize)]
struct EventsQuery {
    #[serde(flatten)]
    f: FilterQuery,
    family: Option<String>,
    person: Option<String>,
    path: Option<String>,
    browser: Option<String>,
    search: Option<String>,
    days: Option<String>,
}

/// `GET /api/projects/{id}/events/summary`: `events.summary` (#1402).
async fn event_numbers(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<EventsQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let days = match number(q.days.as_deref(), "days") {
        Ok(d) => d,
        Err(r) => return *r,
    };
    let input = events::SummaryInput {
        project: p.id,
        filters: q.f.filters("UTC"),
        days,
        event: q.f.event,
        family: q.family,
        person: q.person,
        path: q.path,
        browser: q.browser,
        search: q.search,
    };
    answer(events::Summary::run(&state, &Caller::default(), input).await)
}

#[derive(Deserialize)]
struct FormsQuery {
    #[serde(flatten)]
    f: FilterQuery,
    days: Option<String>,
}

/// `GET /api/projects/{id}/forms`: `explore.forms`.
async fn forms(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<FormsQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let days = match number(q.days.as_deref(), "days") {
        Ok(d) => d,
        Err(r) => return *r,
    };
    let input = explore::FormsInput {
        project: p.id,
        filters: q.f.filters("UTC"),
        days,
    };
    let forms = explore::Forms::run(&state, &Caller::default(), input).await;
    answer(forms.map(|forms| serde_json::json!({ "forms": forms })))
}

#[derive(Deserialize)]
struct PagesQuery {
    #[serde(flatten)]
    f: FilterQuery,
    viewport: Option<String>,
    days: Option<String>,
    search: Option<String>,
    sort: Option<String>,
    limit: Option<String>,
}

/// `GET /api/projects/{id}/pages`: `pages.list` (#961, #1391).
async fn pages_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<PagesQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let (days, limit) = match (
        number(q.days.as_deref(), "days"),
        number(q.limit.as_deref(), "limit"),
    ) {
        (Ok(d), Ok(l)) => (d, l),
        (Err(r), _) | (_, Err(r)) => return *r,
    };
    let input = pages::ListInput {
        filters: q.f.filters("UTC"),
        project: p.id,
        viewport: q.viewport,
        days,
        search: q.search,
        sort: q.sort,
        limit,
    };
    answer(pages::List::run(&state, &Caller::default(), input).await)
}

#[derive(Deserialize)]
struct RecordingsQuery {
    days: Option<String>,
    show: Option<String>,
    search: Option<String>,
    env: Option<String>,
    limit: Option<String>,
    cursor: Option<String>,
}

/// `GET /api/projects/{id}/recordings`: `replays.list` (#1388).
async fn recordings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<RecordingsQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let (days, limit) = match (
        number(q.days.as_deref(), "days"),
        number(q.limit.as_deref(), "limit"),
    ) {
        (Ok(d), Ok(l)) => (d, l),
        (Err(r), _) | (_, Err(r)) => return *r,
    };
    let input = replays::ListInput {
        project: p.id,
        days,
        show: q.show,
        search: q.search,
        environment: q.env,
        limit,
        cursor: q.cursor,
    };
    answer(replays::List::run(&state, &Caller::default(), input).await)
}

#[derive(Deserialize)]
struct EffectsQuery {
    days: Option<String>,
    env: Option<String>,
}

/// `GET /api/projects/{id}/flag-effects`: `flags.effects` (#1395). Not under
/// `/flags/`, where any name is a flag's key.
async fn flag_effects(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<EffectsQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let days = match number(q.days.as_deref(), "days") {
        Ok(d) => d,
        Err(r) => return *r,
    };
    let input = flags::EffectsInput {
        project: p.id,
        days,
        environment: q.env,
    };
    answer(flags::GetEffects::run(&state, &Caller::default(), input).await)
}
