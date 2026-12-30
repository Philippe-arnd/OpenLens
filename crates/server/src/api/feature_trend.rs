//! `features.trend` over the REST API (#1362): one feature day by day, for
//! the CLI and the MCP tool. It needs the `read` scope and answers numbers.

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use openlens_engine::commands::features::{Trend, TrendInput};
use openlens_engine::commands::{Command, Error};
use serde::Deserialize;

use super::{err, guard, known_project};
use crate::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/projects/{project}/features/{key}/trend",
        get(feature_trend),
    )
}

#[derive(Debug, Deserialize)]
struct TrendQuery {
    env: Option<String>,
    role: Option<String>,
    release: Option<String>,
    from: Option<String>,
    to: Option<String>,
}

/// `GET /api/projects/{id}/features/{key}/trend[?from=&to=&env=&role=&release=]`:
/// `features.trend` (#1362).
async fn feature_trend(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, key)): Path<(String, String)>,
    Query(q): Query<TrendQuery>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    let p = match known_project(&state, &project).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = TrendInput {
        project: p.id,
        key,
        environment: q.env,
        role: q.role,
        release: q.release,
        from: q.from,
        to: q.to,
    };
    let caller = crate::commands::caller(&state, &headers);
    match Trend::run(&state, &caller, input).await {
        Ok(v) => axum::Json(v).into_response(),
        Err(Error::NotFound) => err(StatusCode::NOT_FOUND, "unknown project"),
        Err(Error::Invalid(m)) => err(StatusCode::UNPROCESSABLE_ENTITY, &m),
        Err(Error::Unavailable(m)) => err(StatusCode::BAD_REQUEST, &m),
        Err(Error::Storage(m)) => err(StatusCode::INTERNAL_SERVER_ERROR, &m),
    }
}
