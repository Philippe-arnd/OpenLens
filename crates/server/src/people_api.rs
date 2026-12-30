//! `GET /api/projects/{id}/people`: the engine's `people.list` as JSON.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use openlens_engine::commands::people::{List, ListInput};
use openlens_engine::commands::{Caller, Command, Error};
use serde::Deserialize;

use crate::api::FilterQuery;
use crate::{AppState, auth};

pub(crate) fn routes() -> Router<AppState> {
    Router::new().route("/api/projects/{project}/people", get(list))
}

#[derive(Deserialize)]
struct Asked {
    /// `week`, `month` (default) or `quarter`.
    period: Option<String>,
    /// `all` (default), `new`, `back` or `left`.
    state: Option<String>,
    /// The start of an id or of a named account.
    q: Option<String>,
    /// From 1.
    page: Option<usize>,
}

/// `GET /api/projects/{id}/people[?period=][&state=][&q=][&page=]` (bearer):
/// `people.list`.
async fn list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(f): Query<FilterQuery>,
    Query(a): Query<Asked>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let input = ListInput {
        project: id,
        filters: f.filters("UTC"),
        period: a.period,
        state: a.state,
        search: a.q,
        page: a.page,
    };
    match List::run(&state, &Caller::default(), input).await {
        Ok(d) => Json(d).into_response(),
        Err(Error::NotFound) => crate::apierr::json(StatusCode::NOT_FOUND, "unknown project"),
        Err(Error::Invalid(m)) => crate::apierr::json(StatusCode::UNPROCESSABLE_ENTITY, m),
        Err(e) => crate::apierr::json(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}
