//! What the data allow to say, over the REST API (#1095, D-243): the reads
//! of [`openlens_engine::commands::evidence`], for the CLI and the MCP
//! tools (D-020). All need the `read` scope and answer numbers only.

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use openlens_engine::commands::evidence::{
    Budget, BudgetInput, Chart, ChartInput, Compare, CompareInput,
};
use openlens_engine::commands::{Command, Error};
use serde::Deserialize;

use super::{err, guard, known_project};
use crate::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{project}/evidence/compare", get(compare))
        .route("/api/projects/{project}/evidence/chart", get(chart))
        .route("/api/projects/{project}/evidence/budget", get(budget))
}

/// Check the token, then run `C` on `input`, given the project's id.
async fn run<C: Command>(
    state: &AppState,
    headers: &HeaderMap,
    project: &str,
    input: impl FnOnce(String) -> C::Input,
) -> Response {
    if let Some(r) = guard(state, headers) {
        return r;
    }
    let p = match known_project(state, project).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let caller = crate::commands::caller(state, headers);
    match C::run(state, &caller, input(p.id)).await {
        Ok(v) => axum::Json(v).into_response(),
        Err(Error::NotFound) => err(StatusCode::NOT_FOUND, "unknown project"),
        Err(Error::Invalid(m)) => err(StatusCode::UNPROCESSABLE_ENTITY, &m),
        Err(Error::Unavailable(m)) => err(StatusCode::BAD_REQUEST, &m),
        Err(Error::Storage(m)) => err(StatusCode::INTERNAL_SERVER_ERROR, &m),
    }
}

/// The query of `GET …/evidence/compare`.
#[derive(Debug, Deserialize)]
struct CompareQuery {
    measure: String,
    feature: Option<String>,
    release: Option<String>,
    flag: Option<String>,
    from: Option<String>,
    to: Option<String>,
    base_from: Option<String>,
    base_to: Option<String>,
    effect: Option<f64>,
    false_alarm: Option<f64>,
    env: Option<String>,
}

/// `GET /api/projects/{id}/evidence/compare`: `evidence.compare` (#1095,
/// D-243).
async fn compare(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<CompareQuery>,
) -> Response {
    run::<Compare>(&state, &headers, &id, |project| CompareInput {
        project,
        measure: q.measure,
        feature: q.feature,
        release: q.release,
        flag: q.flag,
        from: q.from,
        to: q.to,
        base_from: q.base_from,
        base_to: q.base_to,
        effect: q.effect,
        false_alarm: q.false_alarm,
        environment: q.env,
    })
    .await
}

/// The query of `GET …/evidence/chart`.
#[derive(Debug, Deserialize)]
struct ChartQuery {
    measure: String,
    feature: Option<String>,
    period_days: Option<i64>,
    from: Option<String>,
    to: Option<String>,
    baseline: Option<i64>,
    sigmas: Option<f64>,
    run: Option<i64>,
    trend: Option<i64>,
    env: Option<String>,
}

/// `GET /api/projects/{id}/evidence/chart`: `evidence.chart` (#1096,
/// D-244).
async fn chart(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<ChartQuery>,
) -> Response {
    run::<Chart>(&state, &headers, &id, |project| ChartInput {
        project,
        measure: q.measure,
        feature: q.feature,
        period_days: q.period_days,
        from: q.from,
        to: q.to,
        baseline: q.baseline,
        sigmas: q.sigmas,
        run: q.run,
        trend: q.trend,
        environment: q.env,
    })
    .await
}

/// The query of `GET …/evidence/budget`.
#[derive(Debug, Deserialize)]
struct BudgetQuery {
    measure: String,
    feature: Option<String>,
    effect: Option<f64>,
    days: Option<i64>,
    false_alarm: Option<f64>,
    power: Option<f64>,
    rollout: Option<f64>,
    env: Option<String>,
}

/// `GET /api/projects/{id}/evidence/budget`: `evidence.budget` (#1100,
/// D-245).
async fn budget(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<BudgetQuery>,
) -> Response {
    run::<Budget>(&state, &headers, &id, |project| BudgetInput {
        project,
        measure: q.measure,
        feature: q.feature,
        effect: q.effect,
        days: q.days,
        false_alarm: q.false_alarm,
        power: q.power,
        rollout: q.rollout,
        environment: q.env,
    })
    .await
}
