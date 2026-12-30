//! The Features page (#1361): the board of the period for the use of each
//! feature, and the metadata of its releases for the changes to its code. No
//! query of its own.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use chrono::{DateTime, NaiveDateTime, Utc};
use openlens_engine::subtraction::{self, Changes};
use openlens_engine::{BoardWindow, Filters};
use openlens_featuremap::FeatureMap;
use openlens_ui::{FeatureOrder, FeaturesView, ProjectInfo};
use serde::Deserialize;

use crate::AppState;
use crate::board_query::{BoardQuery, unconfirmed};
use crate::features::{UNREAD, moved, project};
use crate::web::html_page;

/// `order=changed`, and the filters and the period of the board.
#[derive(Deserialize, Default)]
pub(crate) struct ListQuery {
    #[serde(flatten)]
    board: BoardQuery,
    order: Option<String>,
}

/// `GET /p/{id}/features`: every feature with its use and its changes. An
/// older address of the map (`?v=`, `?done=`) opens the map.
pub(crate) async fn page(
    session: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<ListQuery>,
    Query(asked): Query<Vec<(String, String)>>,
) -> Response {
    if asked.iter().any(|(k, _)| k == "v" || k == "done") {
        return moved(session, Path(id), Query(asked)).await;
    }
    let refused = |why: &str| {
        html_page(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Can't show that", why),
        )
    };
    let Some(p) = project(&state, &id).await else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let f = match q.board.filters(&crate::auth::tz_for(&state, &headers)) {
        Ok(f) => f,
        Err(e) => return refused(&e.to_string()),
    };
    let info = info(&p);
    let (map, version) = match crate::maps::read_map(&state, &p.id).await {
        Ok(Some(m)) => m,
        Ok(None) => return html_page(StatusCode::OK, openlens_ui::features_without_map(&info)),
        Err(e) => {
            return html_page(
                StatusCode::SERVICE_UNAVAILABLE,
                openlens_ui::message(UNREAD, &e),
            );
        }
    };
    let order = FeatureOrder::parse(q.order.as_deref());
    // A long period says what it reads first (D-061).
    match unconfirmed(&state, &p.id, &q.board, &f, Some((&map, version))).await {
        Ok(None) => {}
        Ok(Some(e)) => {
            let to = format!("/p/{}/features", openlens_ui::url_enc(&p.id));
            let kept = serde_urlencoded::to_string(&asked).unwrap_or_default();
            let run = format!("{to}?{kept}&confirm=1");
            let page = openlens_ui::period_confirm("Features", &info, &e, &run, &to);
            return html_page(StatusCode::OK, page);
        }
        Err(e) => return refused(&e),
    }
    let own: &[(&str, &str)] = match order {
        FeatureOrder::Used => &[],
        FeatureOrder::Changed => &[("order", "changed")],
    };
    let shell = openlens_ui::waiting_shell(
        "Features",
        &info,
        "Counting the use of each feature…",
        None,
        &openlens_ui::ShellFilters {
            filters: &f,
            path: "/features",
            page: own,
            with_period: true,
        },
    );
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, content(state, p, f, (map, version), order)).await
}

fn info(p: &openlens_meta::Project) -> ProjectInfo<'_> {
    ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    }
}

async fn content(
    state: AppState,
    p: openlens_meta::Project,
    f: Filters,
    (map, version): (FeatureMap, i64),
    order: FeatureOrder,
) -> Response {
    let board = match crate::boards::board(&state, &p.id, &f, Some((&map, version))).await {
        Ok(b) => b,
        Err(e) => {
            return html_page(
                StatusCode::BAD_REQUEST,
                openlens_ui::message("Can't show that", &e.to_string()),
            );
        }
    };
    let changes = changes(&state, &p.id, &f.environment, &map, board.window.as_ref());
    html_page(
        StatusCode::OK,
        openlens_ui::features_page(&FeaturesView {
            p: &info(&p),
            f: &f,
            board: &board,
            map: &map,
            changes: &changes,
            order,
        }),
    )
}

/// What the releases changed over the days the board counts.
fn changes(
    state: &AppState,
    project: &str,
    env: &str,
    map: &FeatureMap,
    window: Option<&BoardWindow>,
) -> Changes {
    let days = window.map_or(28, |w| w.days);
    let until = window
        .and_then(|w| w.until.as_deref())
        .and_then(utc)
        .unwrap_or_else(Utc::now);
    subtraction::changes_until(state, project, env, map, until, days)
}

/// A moment as the board's window writes it.
fn utc(at: &str) -> Option<DateTime<Utc>> {
    let at = NaiveDateTime::parse_from_str(at, "%Y-%m-%d %H:%M").ok()?;
    Some(at.and_utc())
}
