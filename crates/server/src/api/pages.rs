//! `pages.list` and `pages.click_map` over the REST API (#961, #1438), for
//! the CLI and the MCP `pages` tool.

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::get;
use openlens_engine::commands::{Caller, Command, pages};
use serde::Deserialize;

use super::actions::{answer, open};
use super::err;
use crate::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{project}/pages", get(pages_list))
        .route("/api/projects/{project}/pages/map", get(pages_map))
}

#[derive(Deserialize)]
struct PagesQuery {
    #[serde(flatten)]
    board: crate::board_query::BoardQuery,
    /// The page, for `/pages/map`.
    path: Option<String>,
    /// `mobile`, `tablet` or `desktop`.
    viewport: Option<String>,
    /// Cells of the click map, 1 to 3000 (a string: flattened queries
    /// take no numbers).
    cells: Option<String>,
}

/// `GET /api/projects/{id}/pages[?viewport=]`: `pages.list` (#961).
async fn pages_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<PagesQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = pages::ListInput {
        filters: q.board.f.filters("UTC"),
        project: p.id,
        viewport: q.viewport,
    };
    answer(pages::List::run(&state, &Caller::default(), input).await)
}

/// `GET /api/projects/{id}/pages/map?path=[&viewport=][&cells=]`, with the
/// board's period: `pages.click_map` (#961, #1438).
async fn pages_map(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<PagesQuery>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let cells = match q.cells.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        None => None,
        Some(c) => match c.parse::<usize>() {
            Ok(n) => Some(n),
            Err(_) => {
                return err(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "cells must be a whole number",
                );
            }
        },
    };
    let filters = match q.board.filters("UTC") {
        Ok(f) => f,
        Err(e) => return err(StatusCode::UNPROCESSABLE_ENTITY, &e.to_string()),
    };
    let input = pages::ClickMapInput {
        filters,
        project: p.id,
        path: q.path.unwrap_or_default(),
        viewport: q.viewport,
        cells,
        no_scroll: false,
        no_dead: false,
    };
    answer(pages::GetClickMap::run(&state, &Caller::default(), input).await)
}
