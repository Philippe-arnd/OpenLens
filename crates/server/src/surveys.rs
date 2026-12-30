//! Micro-surveys (D-016).
//!
//! - Admin (bearer): `GET /api/projects/{id}/surveys` (`surveys.list`:
//!   definitions and results), `PUT|DELETE /api/projects/{id}/surveys/{key}`.
//! - Public: eligible surveys ride along with `GET /flags` (see `flags.rs`).
//! - Dashboard: `/p/{id}/surveys` (results), `POST /p/{id}/surveys/{key}`
//!   (admins: switch on/off, sample).
//! - A survey with a target, a follow-up question (#1131, D-186), is
//!   switched on by an admin signed in, on the Surveys page only: a token
//!   or an edit never switches it on, and changing its question or target
//!   switches it off ([`Survey::held_off`]).

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use openlens_engine::commands::surveys::{self, UNREAD};
use openlens_engine::commands::{Caller, Command, Error};
use openlens_engine::surveys::SurveyResults;
use openlens_flags::survey::Survey;
use serde::Deserialize;
use serde_json::json;

use crate::{AppState, auth};

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{project}/surveys", get(admin_list))
        .route(
            "/api/projects/{project}/surveys/{key}",
            put(admin_put).delete(admin_delete),
        )
        .route("/p/{project}/surveys", get(page))
        .route("/p/{project}/surveys/{key}", post(page_update))
}

fn err(status: StatusCode, msg: &str) -> Response {
    crate::apierr::json(status, msg)
}

/// All surveys of a project (invalid stored rows are skipped), or why they
/// cannot be read.
pub(crate) async fn read(state: &AppState, project: &str) -> Result<Vec<Survey>, String> {
    let meta = state.meta.clone();
    let p = project.to_owned();
    let rows = tokio::task::spawn_blocking(move || meta.surveys(&p))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    Ok(rows
        .iter()
        .filter_map(|j| serde_json::from_str(j).ok())
        .collect())
}

/// The page, when they cannot be read.
pub(crate) fn unread(err: &str) -> Response {
    crate::web::html_page(
        StatusCode::SERVICE_UNAVAILABLE,
        openlens_ui::message(UNREAD, err),
    )
}

/// [`read`], for what has no way to say that they could not be read: none
/// then.
pub(crate) async fn load(state: &AppState, project: &str) -> Vec<Survey> {
    read(state, project).await.unwrap_or_default()
}

pub(crate) async fn save(state: &AppState, project: &str, s: &Survey) -> Result<(), String> {
    s.validate()?;
    let json = serde_json::to_string(s).map_err(|e| e.to_string())?;
    let meta = state.meta.clone();
    let (p, k) = (project.to_owned(), s.key.clone());
    tokio::task::spawn_blocking(move || meta.save_survey(&p, &k, &json))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

async fn project(state: &AppState, id: &str) -> Option<openlens_meta::Project> {
    let meta = state.meta.clone();
    let id = id.to_owned();
    tokio::task::spawn_blocking(move || meta.project(&id))
        .await
        .ok()?
        .ok()?
}

/// The answers to `surveys` over 30 days, or why they cannot be read, in words
/// for anyone who may open the page: the error itself is for the server's log.
/// The free answers come with them when `texts`: for an admin only, as those
/// of the feedback (D-116).
pub(crate) async fn results(
    state: &AppState,
    project: &str,
    surveys: &[Survey],
    texts: bool,
) -> Result<Vec<SurveyResults>, String> {
    let f = openlens_engine::Filters::default();
    let read = async {
        let period = f.period(&state.query, project, 30).await?;
        surveys::results(state, project, surveys, (&f, &period), texts).await
    };
    read.await.map_err(|err| {
        tracing::warn!(project, %err, "the answers of the surveys could not be read");
        openlens_engine::UnreadReason::of(&err).words().to_owned()
    })
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(flatten)]
    f: crate::api::FilterQuery,
    /// Days read (a string: a flattened query takes no numbers).
    days: Option<String>,
}

/// `GET /api/projects/{id}/surveys` (bearer): `surveys.list`, the free answers
/// included.
async fn admin_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<ListQuery>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return err(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let days = q.days.as_deref().map(str::trim).filter(|d| !d.is_empty());
    let days = match days.map(str::parse).transpose() {
        Ok(d) => d,
        Err(_) => {
            return err(
                StatusCode::UNPROCESSABLE_ENTITY,
                "days must be a whole number",
            );
        }
    };
    let input = surveys::ListInput {
        project: id,
        filters: q.f.filters("UTC"),
        days,
    };
    let caller = Caller {
        detail: true,
        ..Caller::default()
    };
    match surveys::List::run(&state, &caller, input).await {
        Ok(v) => Json(v).into_response(),
        Err(Error::NotFound) => err(StatusCode::NOT_FOUND, "unknown project"),
        Err(Error::Invalid(m)) => err(StatusCode::UNPROCESSABLE_ENTITY, &m),
        Err(e) => err(StatusCode::SERVICE_UNAVAILABLE, &e.to_string()),
    }
}

async fn admin_put(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, key)): Path<(String, String)>,
    Json(mut s): Json<Survey>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return err(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    if project(&state, &id).await.is_none() {
        return err(StatusCode::NOT_FOUND, "unknown project");
    }
    s.key = key;
    // Unread, it could not say what keeps a follow-up question off.
    let old = match read(&state, &id).await {
        Ok(all) => all.into_iter().find(|x| x.key == s.key),
        Err(e) => return err(StatusCode::SERVICE_UNAVAILABLE, &format!("{UNREAD}: {e}")),
    };
    let s = s.held_off(old.as_ref());
    match save(&state, &id, &s).await {
        Ok(()) => {
            crate::privacy::audit(&state, &headers, Some(&id), "survey.save", &s.key);
            Json(json!({ "survey": s })).into_response()
        }
        Err(e) => err(StatusCode::BAD_REQUEST, &e),
    }
}

async fn admin_delete(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, key)): Path<(String, String)>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return err(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let meta = state.meta.clone();
    let (p, k) = (id.clone(), key.clone());
    match tokio::task::spawn_blocking(move || meta.delete_survey(&p, &k)).await {
        Ok(Ok(true)) => {
            crate::privacy::audit(&state, &headers, Some(&id), "survey.delete", &key);
            Json(json!({ "deleted": true })).into_response()
        }
        Ok(Ok(false)) => err(StatusCode::NOT_FOUND, "no such survey"),
        _ => err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "metadata store unavailable",
        ),
    }
}

async fn page(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return crate::web::html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let caller = crate::commands::caller(&state, &headers);
    let input = surveys::ListInput {
        project: p.id.clone(),
        ..surveys::ListInput::default()
    };
    let read = match surveys::List::run(&state, &caller, input).await {
        Ok(r) => r,
        Err(e) => return unread(&e.to_string()),
    };
    if let Some(why) = &read.results_unread {
        tracing::warn!(project = %p.id, why, "the answers of the surveys could not be read");
    }
    let asked: Vec<Survey> = read.surveys.iter().map(|x| x.survey.clone()).collect();
    let (sizes, map) = tokio::join!(
        crate::cohorts::sizes(&state, &p.id, &asked),
        crate::load_map(&state, &p.id)
    );
    let viewer = auth::viewer(&state, &headers);
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let unknown = read.results_unread.as_deref().unwrap_or(UNREAD);
    let view = openlens_ui::SurveysView {
        surveys: &read.surveys,
        results: read.results.as_deref().ok_or(unknown),
        days: &(&read.period).into(),
        texts: read.texts,
        map: map.as_ref().map(|(m, _)| m),
        sizes: &sizes,
        admin: viewer.as_ref().is_some_and(|v| v.admin),
        may_change: viewer.is_some_and(|v| v.can_wire()),
    };
    crate::web::html_page(StatusCode::OK, openlens_ui::surveys(&info, &view))
}

#[derive(Deserialize)]
struct SurveyForm {
    enabled: Option<String>,
    sample: Option<u8>,
}

async fn page_update(
    _: crate::access::Session,
    _: crate::access::ProjectWire,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, key)): Path<(String, String)>,
    Form(form): Form<SurveyForm>,
) -> Response {
    let all = match read(&state, &id).await {
        Ok(s) => s,
        Err(e) => return unread(&e),
    };
    let Some(old) = all.into_iter().find(|s| s.key == key) else {
        return err(StatusCode::NOT_FOUND, "no such survey");
    };
    let mut s = old.clone();
    s.enabled = form.enabled.as_deref() == Some("on");
    if let Some(n) = form.sample {
        s.sample = n.min(100);
    }
    // A follow-up question is switched on by an admin (#1131, D-186).
    let admin = auth::viewer(&state, &headers).is_some_and(|v| v.admin);
    if s.target.is_some() && s.enabled && !old.enabled && !admin {
        return err(
            StatusCode::FORBIDDEN,
            "only an admin can switch a follow-up question on",
        );
    }
    match save(&state, &id, &s).await {
        Ok(()) => {
            crate::privacy::audit(&state, &headers, Some(&id), "survey.save", &s.key);
            // Its cohort is read at once, not at the next pass.
            if s.target.is_some() {
                crate::cohorts::refresh(&state, &id).await;
            }
            Redirect::to(&format!("/p/{id}/surveys")).into_response()
        }
        Err(e) => err(StatusCode::BAD_REQUEST, &e),
    }
}
