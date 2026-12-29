//! The board over the API: `GET /api/projects/{id}/board`, and the views
//! of it the agent tools read (#690), `board.insights` and
//! `board.kpi_report`, with the board's parameters and checks.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use openlens_engine::Filters;
use serde::Deserialize;
use serde_json::Value;

use super::{err, guard, known_project};
use crate::AppState;
use crate::board_query::BoardQuery;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{project}/board", get(board))
        // The trimmed reads of the agent tools (#690).
        .route("/api/projects/{project}/insights", get(insights))
        .route("/api/projects/{project}/kpi-report", get(kpi_report))
}

async fn board(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    axum::extract::Query(q): axum::extract::Query<BoardQuery>,
) -> Response {
    let (p, f, map) = match board_checks(&state, &headers, &project, &q).await {
        Ok(x) => x,
        Err(r) => return *r,
    };
    let map = map.as_ref().map(|(m, v)| (m, *v));
    match crate::boards::full(&state, &p.id, &f, map).await {
        Ok(b) if b.unread.is_empty() => Json(b).into_response(),
        // It lacks a block, which it names (D-269).
        Ok(b) => Json(b.json()).into_response(),
        Err(e) => err(StatusCode::BAD_REQUEST, &e.to_string()),
    }
}

/// The board's checks for `q` in `project`: the bearer, the project, the
/// filters and, for a long window, its confirmation (D-061). The project,
/// the filters and the map in force, else the answer to send.
async fn board_checks(
    state: &AppState,
    headers: &HeaderMap,
    project: &str,
    q: &BoardQuery,
) -> Result<
    (
        openlens_meta::Project,
        Filters,
        Option<(openlens_featuremap::FeatureMap, i64)>,
    ),
    Box<Response>,
> {
    if let Some(r) = guard(state, headers) {
        return Err(Box::new(r));
    }
    let p = known_project(state, project).await?;
    let f = q
        .filters("UTC")
        .map_err(|e| Box::new(err(StatusCode::BAD_REQUEST, &e.to_string())))?;
    let map = crate::load_map(state, &p.id).await;
    // A long date range or past release runs once confirmed (D-061).
    let kept = map.as_ref().map(|(m, v)| (m, *v));
    match crate::board_query::unconfirmed(state, &p.id, q, &f, kept).await {
        Ok(None) => Ok((p, f, map)),
        Ok(Some(e)) => Err(Box::new(crate::board_query::conflict(&e))),
        Err(e) => Err(Box::new(err(StatusCode::BAD_REQUEST, &e))),
    }
}

/// A view command's answer (#690): its JSON, else 404 for an unknown
/// project and 400 with the reason, as the board and breakdown answer.
fn view_answer(r: Result<Value, openlens_engine::commands::Error>) -> Response {
    match r {
        Ok(v) => Json(v).into_response(),
        Err(openlens_engine::commands::Error::NotFound) => {
            err(StatusCode::NOT_FOUND, "unknown project")
        }
        Err(e) => err(StatusCode::BAD_REQUEST, &e.to_string()),
    }
}

/// `GET /api/projects/{id}/insights`: `board.insights`, with the board's
/// parameters (#690) and the caller's limits (#1149).
async fn insights(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    axum::extract::Query(q): axum::extract::Query<BoardQuery>,
    axum::extract::Query(limits): axum::extract::Query<super::limits::LimitsQuery>,
) -> Response {
    use openlens_engine::commands::{Caller, Command, views};
    let (p, filters, _) = match board_checks(&state, &headers, &project, &q).await {
        Ok(x) => x,
        Err(r) => return *r,
    };
    let pick = match limits.candidates() {
        Ok(pick) => pick,
        Err(e) => return err(StatusCode::BAD_REQUEST, &e),
    };
    let input = views::InsightsInput {
        project: p.id,
        filters,
        pick,
    };
    view_answer(views::Insights::run(&state, &Caller::default(), input).await)
}

#[derive(Deserialize, Default)]
struct KpiQuery {
    /// Also the breakdown by this dimension.
    by: Option<String>,
}

/// `GET /api/projects/{id}/kpi-report[?by=]`: `board.kpi_report`, with
/// the board's parameters (#690).
async fn kpi_report(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    axum::extract::Query(q): axum::extract::Query<BoardQuery>,
    axum::extract::Query(k): axum::extract::Query<KpiQuery>,
) -> Response {
    use openlens_engine::commands::{Caller, Command, views};
    let (p, filters, _) = match board_checks(&state, &headers, &project, &q).await {
        Ok(x) => x,
        Err(r) => return *r,
    };
    let input = views::KpiInput {
        project: p.id,
        filters,
        by: k.by,
    };
    view_answer(views::KpiReport::run(&state, &Caller::default(), input).await)
}
