//! Recurring revenue (#1102, D-251). `POST /api/projects/{id}/subscriptions`
//! records what a subscription became (`subscriptions.record`), from the
//! app's server with an API token: the project's capture key, which every
//! browser holds, is refused. `GET /api/projects/{id}/recurring-revenue`
//! is `subscriptions.report`, which People › Revenue shows too.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use openlens_engine::commands::subscriptions::{Record, RecordInput, Report, ReportInput};
use openlens_engine::commands::{Caller, Command, Error};
use openlens_engine::recurring::Recurring;
use serde::Deserialize;

use crate::{AppState, auth};

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{project}/subscriptions", post(record))
        .route("/api/projects/{project}/recurring-revenue", get(report))
}

/// `POST /api/projects/{id}/subscriptions` (bearer, write). The audit log
/// says that one was recorded, never whose.
pub(crate) async fn record(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(mut input): Json<RecordInput>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    input.project = id.clone();
    match Record::run(&state, &Caller::default(), input).await {
        Ok(r) => {
            if r.recorded {
                crate::privacy::audit(
                    &state,
                    &headers,
                    Some(&id),
                    "subscriptions.record",
                    &r.environment,
                );
            }
            Json(r).into_response()
        }
        Err(Error::NotFound) => crate::apierr::json(StatusCode::NOT_FOUND, "unknown project"),
        Err(Error::Invalid(m)) => crate::apierr::json(StatusCode::UNPROCESSABLE_ENTITY, m),
        Err(e) => crate::apierr::json(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

#[derive(Deserialize, Default)]
pub(crate) struct ReportQuery {
    /// Environment (production when absent).
    #[serde(default)]
    env: Option<String>,
    /// Accounts named per currency (1 to 500, default 50).
    #[serde(default)]
    limit: Option<usize>,
}

/// `GET /api/projects/{id}/recurring-revenue[?env=][&limit=]` (bearer).
pub(crate) async fn report(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<ReportQuery>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let input = ReportInput {
        project: id,
        environment: q.env,
        limit: q.limit,
    };
    match Report::run(&state, &Caller::default(), input).await {
        Ok(d) => Json(d).into_response(),
        Err(Error::NotFound) => crate::apierr::json(StatusCode::NOT_FOUND, "unknown project"),
        Err(Error::Invalid(m)) => crate::apierr::json(StatusCode::BAD_REQUEST, m),
        Err(e) => crate::apierr::json(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

/// The report of `env` for People › Revenue; none when no subscription
/// ever paid.
///
/// # Errors
/// When it cannot be read: the page says so.
pub(crate) async fn of_project(
    state: &AppState,
    project: &str,
    env: &str,
) -> Result<Option<Recurring>, Error> {
    let input = ReportInput {
        project: project.to_owned(),
        environment: Some(env.to_owned()),
        ..ReportInput::default()
    };
    let report = Report::run(state, &Caller::default(), input).await?;
    Ok(Some(report).filter(|r| !r.currencies.is_empty()))
}
