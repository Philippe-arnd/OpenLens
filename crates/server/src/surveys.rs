//! Micro-surveys (D-016).
//!
//! - Admin (bearer): `GET /api/projects/{id}/surveys` (definitions and
//!   results), `PUT|DELETE /api/projects/{id}/surveys/{key}`.
//! - Public: eligible surveys ride along with `GET /flags` (see `flags.rs`).
//! - Dashboard: `/p/{id}/surveys` (results), `POST /p/{id}/surveys/{key}`
//!   (admins: switch on/off, sample).
//! - A survey with a target, a follow-up question (#1131, D-186), is
//!   switched on by an admin signed in, on the Surveys page only: a token
//!   or an edit never switches it on, and changing its question or target
//!   switches it off ([`Survey::held_off`]).

use axum::extract::{Form, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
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

/// What says that the surveys are not known: it does not look like a
/// project without any (#1277).
const UNREAD: &str = "The surveys could not be read now";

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

/// The answers of every survey, or why they cannot be read, in words for
/// anyone who may open the page: the error itself is for the server's log.
/// What somebody wrote comes with them when `texts`, as in the feedback
/// (D-116); else only how many wrote.
pub(crate) async fn results(
    state: &AppState,
    project: &str,
    surveys: &[Survey],
    texts: bool,
) -> Result<Vec<openlens_engine::SurveyResults>, String> {
    let map = crate::load_map(state, project).await;
    let src = openlens_engine::source(map.as_ref().map(|(m, _)| m));
    openlens_engine::survey_results(
        &state.query,
        project,
        &src,
        &openlens_engine::Filters::default(),
    )
    .await
    .map(|mut all| {
        for r in all.iter_mut().filter(|_| !texts) {
            let asked = surveys.iter().find(|s| s.key == r.key);
            without_texts(r, asked);
        }
        all
    })
    .map_err(|err| {
        tracing::warn!(project, %err, "the answers of the surveys could not be read");
        openlens_engine::UnreadReason::of(&err).words().to_owned()
    })
}

/// What stands for the answers in words that the reader is not given.
const IN_WORDS: &str = "In words (only admins read them)";

/// Keep of `r` the answers that the question `asked` offers, and the count
/// of the others.
fn without_texts(r: &mut openlens_engine::SurveyResults, asked: Option<&Survey>) {
    let offered = |a: &str| {
        asked.is_some_and(|s| match s.kind.as_str() {
            "rating" => matches!(a, "1" | "2" | "3" | "4" | "5"),
            "yes_no" => matches!(a, "yes" | "no"),
            "choice" => s.choices.iter().any(|c| c == a),
            _ => false,
        })
    };
    let before: i64 = r.answers.iter().map(|a| a.1).sum();
    r.answers.retain(|(a, _)| offered(a));
    let written = before - r.answers.iter().map(|a| a.1).sum::<i64>();
    if written > 0 {
        r.answers.push((IN_WORDS.to_owned(), written));
    }
    r.latest_text.retain(|a| offered(a));
}

async fn admin_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return err(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let surveys = match read(&state, &id).await {
        Ok(s) => s,
        Err(e) => return err(StatusCode::SERVICE_UNAVAILABLE, &format!("{UNREAD}: {e}")),
    };
    // The surveys are known without their answers: `results` is then left
    // out, never an empty list.
    let body = match results(&state, &id, &surveys, true).await {
        Ok(r) => json!({ "surveys": surveys, "results": r }),
        Err(e) => json!({ "surveys": surveys, "results_unread": e }),
    };
    Json(body).into_response()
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
    let surveys = match read(&state, &p.id).await {
        Ok(s) => s,
        Err(e) => return unread(&e),
    };
    let viewer = auth::viewer(&state, &headers);
    let admin = viewer.as_ref().is_some_and(|v| v.admin);
    let res = results(&state, &p.id, &surveys, admin).await;
    let res = res.as_deref().map_err(String::as_str);
    let sizes = crate::cohorts::sizes(&state, &p.id, &surveys).await;
    let may_change = viewer.is_some_and(|v| v.can_wire());
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    crate::web::html_page(
        StatusCode::OK,
        openlens_ui::surveys(&info, &surveys, res, &sizes, admin, may_change),
    )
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
