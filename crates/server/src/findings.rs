//! Findings (#1144, D-209): the REST routes the CLI and the MCP tools use
//! (D-020). The vocabulary, the checks, the numbers and the storage live
//! in `openlens_engine::commands::findings`.
//!
//! Listing needs a `read` token; recording, revising and closing a
//! `write` one (the scope of a POST, `crate::scopes`). The author is the
//! caller as this module names them, never what the body says. Every
//! change is written to the audit log.

use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use openlens_engine::commands::findings::{
    self as cmd, CloseInput, ListInput, RecordInput, ReviseInput, Words,
};
use openlens_engine::commands::{Command, Error};
use openlens_engine::findings::Finding;
use serde::Deserialize;

use crate::AppState;

/// Largest body taken: a finding is a few hundred words.
const MAX_BODY: usize = 32 * 1024;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/projects/{project}/findings",
            get(api_list).post(api_record),
        )
        .route(
            "/api/projects/{project}/findings/{finding}/revise",
            post(api_revise),
        )
        .route(
            "/api/projects/{project}/findings/{finding}/close",
            post(api_close),
        )
        .layer(DefaultBodyLimit::max(MAX_BODY))
}

/// A command's error as an API answer.
fn failed(e: Error) -> Response {
    let status = match e {
        Error::NotFound => StatusCode::NOT_FOUND,
        Error::Invalid(_) => StatusCode::UNPROCESSABLE_ENTITY,
        Error::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
        Error::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    crate::apierr::json(status, e)
}

/// The author a finding keeps: a token by its label, a member by their
/// name. Never an address or a user id: everyone who sees the project
/// reads it.
pub(crate) fn author(state: &AppState, headers: &HeaderMap) -> String {
    if let Some(id) = crate::scopes::token_id(state, headers) {
        let label = state
            .meta
            .api_tokens()
            .ok()
            .and_then(|all| all.into_iter().find(|t| t.id == id))
            .map(|t| t.label)
            .filter(|l| !l.trim().is_empty());
        return label.map_or_else(|| "an API token".to_owned(), |l| format!("agent \"{l}\""));
    }
    match crate::auth::viewer(state, headers) {
        Some(v) if v.id == crate::auth::OWNER => "the owner".to_owned(),
        Some(v) => state
            .meta
            .user(&v.id)
            .ok()
            .flatten()
            .and_then(|u| u.name)
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| "a team member".to_owned()),
        // The admin token: what is left once a bearer was checked.
        None => "the admin token".to_owned(),
    }
}

fn audit(state: &AppState, headers: &HeaderMap, project: &str, action: &str, f: &Finding) {
    crate::privacy::audit(
        state,
        headers,
        Some(project),
        action,
        &format!("{} (finding {})", f.headline(), f.id),
    );
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default)]
    id: Option<i64>,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    subject: Option<String>,
    #[serde(default)]
    closed: bool,
    #[serde(default)]
    limit: Option<usize>,
}

/// `GET /api/projects/{id}/findings`: `findings.list`.
async fn api_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    Query(q): Query<ListQuery>,
) -> Response {
    if let Some(r) = crate::api::guard(&state, &headers) {
        return r;
    }
    let caller = crate::commands::caller(&state, &headers);
    let input = ListInput {
        project,
        id: q.id,
        kind: q.kind,
        subject: q.subject,
        closed: q.closed,
        limit: q.limit,
    };
    match cmd::List::run(&state, &caller, input).await {
        Ok(out) => Json(out).into_response(),
        Err(e) => failed(e),
    }
}

#[derive(Deserialize)]
struct RecordBody {
    kind: String,
    #[serde(default)]
    subject: Option<String>,
    #[serde(default)]
    environment: Option<String>,
    #[serde(flatten)]
    words: Words,
}

/// `POST /api/projects/{id}/findings`: `findings.record`.
async fn api_record(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    Json(b): Json<RecordBody>,
) -> Response {
    if let Some(r) = crate::api::guard(&state, &headers) {
        return r;
    }
    let caller = crate::commands::caller(&state, &headers);
    let input = RecordInput {
        project: project.clone(),
        kind: b.kind,
        subject: b.subject,
        environment: b.environment,
        words: b.words,
        by: author(&state, &headers),
    };
    match cmd::Record::run(&state, &caller, input).await {
        Ok(f) => {
            audit(&state, &headers, &project, "finding.record", &f);
            Json(f).into_response()
        }
        Err(e) => failed(e),
    }
}

/// `POST /api/projects/{id}/findings/{finding}/revise`:
/// `findings.revise`.
async fn api_revise(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, id)): Path<(String, i64)>,
    Json(words): Json<Words>,
) -> Response {
    if let Some(r) = crate::api::guard(&state, &headers) {
        return r;
    }
    let caller = crate::commands::caller(&state, &headers);
    let input = ReviseInput {
        project: project.clone(),
        id,
        words,
        by: author(&state, &headers),
    };
    match cmd::Revise::run(&state, &caller, input).await {
        Ok(f) => {
            audit(&state, &headers, &project, "finding.revise", &f);
            Json(f).into_response()
        }
        Err(e) => failed(e),
    }
}

#[derive(Deserialize)]
struct CloseBody {
    reason: String,
}

/// `POST /api/projects/{id}/findings/{finding}/close`: `findings.close`.
async fn api_close(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, id)): Path<(String, i64)>,
    Json(b): Json<CloseBody>,
) -> Response {
    if let Some(r) = crate::api::guard(&state, &headers) {
        return r;
    }
    let caller = crate::commands::caller(&state, &headers);
    let input = CloseInput {
        project: project.clone(),
        id,
        reason: b.reason,
        by: author(&state, &headers),
    };
    match cmd::Close::run(&state, &caller, input).await {
        Ok(f) => {
            audit(&state, &headers, &project, "finding.close", &f);
            Json(f).into_response()
        }
        Err(e) => failed(e),
    }
}
