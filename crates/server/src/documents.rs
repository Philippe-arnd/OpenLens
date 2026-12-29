//! What a project stores and cannot read any more (#1227, D-327): the two
//! routes that list such documents and start one again from an empty one.
//! The logic is the engine's `documents.*` commands. Both are for an admin
//! of every project.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use openlens_engine::commands::alerts::ProjectInput;
use openlens_engine::commands::documents::{self as cmd, ResetInput};
use openlens_engine::commands::{Caller, Command, Error};
use serde::Deserialize;

use crate::AppState;
use crate::alert_rules::answer;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{project}/unreadable", get(api_list))
        .route(
            "/api/projects/{project}/unreadable/{document}/reset",
            post(api_reset),
        )
}

/// The caller, unless they may not: a content is given as it is stored, so
/// it takes an admin token for every project.
fn allowed(state: &AppState, headers: &HeaderMap) -> Result<Caller, Box<Response>> {
    if let Some(r) = crate::api::guard(state, headers) {
        return Err(Box::new(r));
    }
    let caller = crate::commands::caller(state, headers);
    if caller.projects.is_some() {
        return Err(Box::new(crate::apierr::json(
            StatusCode::FORBIDDEN,
            "only an instance admin starts again what cannot be read: use an admin token for every project",
        )));
    }
    Ok(caller)
}

/// Every hour: delete what was set aside and is past its time.
pub(crate) fn hourly(state: &AppState, project: &str) {
    if let Err(err) = cmd::clean(&state.meta, project, chrono::Utc::now().timestamp()) {
        tracing::warn!(project, %err, "contents set aside not cleaned; will retry");
    }
}

/// `GET /api/projects/{id}/unreadable`: `documents.unreadable`.
async fn api_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
) -> Response {
    match allowed(&state, &headers) {
        Ok(caller) => answer(cmd::List::run(&state, &caller, ProjectInput { project }).await),
        Err(r) => *r,
    }
}

/// The body of a reset.
#[derive(Deserialize)]
struct Seen {
    /// The mark the list gave.
    #[serde(default)]
    mark: String,
}

/// `POST /api/projects/{id}/unreadable/{document}/reset`:
/// `documents.reset`. The audit log names the document, never its content.
async fn api_reset(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, document)): Path<(String, String)>,
    Json(b): Json<Seen>,
) -> Response {
    let caller = match allowed(&state, &headers) {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let input = ResetInput {
        project: project.clone(),
        document,
        mark: b.mark,
    };
    let done = cmd::Reset::run(&state, &caller, input).await;
    if let Ok(old) = &done {
        let name = old.document.as_str();
        crate::privacy::audit(&state, &headers, Some(&project), "document.reset", name);
    }
    answer(done)
}
