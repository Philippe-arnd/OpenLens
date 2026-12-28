//! What an app tells OpenLens on top of the captured events: searches with
//! no result and help asked for (#1104), and what becomes of the AI
//! features' answers (#1101), as JSON.

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use openlens_engine::commands::{Command, Error, ai_outcomes, searches};
use serde::Deserialize;

use super::{err, guard, known_project};
use crate::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{project}/searches", get(searches_list))
        .route("/api/projects/{project}/ai-outcomes", get(ai_outcomes_list))
}

/// A command's answer, or its error.
fn answer<T: serde::Serialize>(r: Result<T, Error>) -> Response {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    match r {
        Ok(v) => Json(v).into_response(),
        Err(Error::NotFound) => err(StatusCode::NOT_FOUND, "unknown project"),
        Err(Error::Invalid(m)) => err(StatusCode::UNPROCESSABLE_ENTITY, &m),
        Err(Error::Unavailable(m)) => err(StatusCode::BAD_REQUEST, &m),
        Err(Error::Storage(m)) => err(StatusCode::INTERNAL_SERVER_ERROR, &m),
    }
}

#[derive(Deserialize)]
struct SearchesQuery {
    feature: Option<String>,
    days: Option<i64>,
    env: Option<String>,
    limit: Option<i64>,
}

/// `GET /api/projects/{id}/searches[?feature=][&days=][&env=][&limit=]`:
/// `searches.list` (#1104, D-220), the texts included: the caller holds an
/// automation token.
async fn searches_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<SearchesQuery>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    let p = match known_project(&state, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = searches::ListInput {
        project: p.id,
        feature: q.feature,
        days: q.days,
        environment: q.env,
        limit: q.limit,
    };
    let caller = openlens_engine::commands::Caller {
        detail: true,
        ..Default::default()
    };
    answer(searches::List::run(&state, &caller, input).await)
}

#[derive(Deserialize)]
struct AiQuery {
    feature: Option<String>,
    days: Option<i64>,
    env: Option<String>,
}

/// `GET /api/projects/{id}/ai-outcomes[?feature=][&days=][&env=]`:
/// `ai.outcomes` (#1101, D-221), counts and shares only.
async fn ai_outcomes_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<AiQuery>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    let p = match known_project(&state, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = ai_outcomes::OutcomesInput {
        project: p.id,
        feature: q.feature,
        days: q.days,
        environment: q.env,
    };
    let caller = crate::commands::caller(&state, &headers);
    answer(ai_outcomes::Outcomes::run(&state, &caller, input).await)
}

/// The searches with no result and the help asked for in `env`, for a page
/// of the dashboard: of one feature, or everywhere. The texts only when the
/// request is an admin's; none when they cannot be read.
pub(crate) async fn searches_for(
    state: &AppState,
    headers: &HeaderMap,
    project: &str,
    feature: Option<&str>,
    env: &str,
) -> Option<openlens_engine::searches::Searches> {
    let input = searches::ListInput {
        project: project.to_owned(),
        feature: feature.map(str::to_owned),
        environment: Some(env.to_owned()),
        ..searches::ListInput::default()
    };
    searches::List::run(state, &crate::commands::caller(state, headers), input)
        .await
        .ok()
}
