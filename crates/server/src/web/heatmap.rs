//! Click maps. Moved out of web.rs as is (#307).

use super::*;

#[derive(Deserialize)]
pub(super) struct HeatmapQuery {
    /// The page; the page view opens the most viewed one without it (#592).
    path: Option<String>,
    /// The recorded visit to draw over; the overlay looks for one without
    /// it.
    session: Option<String>,
    /// The heatmap page's tab (#548): `rage` or `scroll`; clicks otherwise.
    mode: Option<String>,
    /// The filters and the period of the page it is opened from.
    #[serde(flatten)]
    board: crate::board_query::BoardQuery,
}

/// What a page shows beside the clicks.
#[derive(Clone, Copy, Default)]
pub(super) struct Beside {
    scroll: bool,
    dead: bool,
}

/// The cells a sketch draws, the busiest: the map of an agent, and the one
/// over a recording, have every one.
const SKETCHED: usize = 600;

/// The click map of `path` through `pages.click_map` (#961): the UI and
/// the MCP `pages` tool share one path. `cells` at most (every one when
/// absent), with what is asked for beside them.
pub(super) async fn click_map_for(
    state: &AppState,
    p: &openlens_meta::Project,
    path: &str,
    filters: openlens_engine::Filters,
    (cells, beside): (Option<usize>, Beside),
) -> Result<openlens_engine::commands::pages::PageMap, openlens_engine::commands::Error> {
    use openlens_engine::commands::{Caller, Command, pages};
    let input = pages::ClickMapInput {
        project: p.id.clone(),
        path: path.to_owned(),
        filters,
        viewport: None,
        cells,
        no_scroll: !beside.scroll,
        no_dead: !beside.dead,
    };
    pages::GetClickMap::run(state, &Caller::default(), input).await
}

/// The most viewed pages through `pages.list` (#961), every device.
pub(super) async fn pages_for(
    state: &AppState,
    p: &openlens_meta::Project,
    filters: openlens_engine::Filters,
) -> Result<Vec<openlens_engine::PageStats>, openlens_engine::commands::Error> {
    use openlens_engine::commands::{Caller, Command, pages};
    let input = pages::ListInput {
        project: p.id.clone(),
        filters,
        // The picker suggests them: as many as the list can give.
        limit: Some(openlens_engine::MAX_LISTED_PAGES),
        ..pages::ListInput::default()
    };
    Ok(pages::List::run(state, &Caller::default(), input)
        .await?
        .pages)
}

/// The latest sessions that viewed `path` and have a recording, newest
/// first.
async fn recorded_sessions(
    state: &AppState,
    p: &openlens_meta::Project,
    f: &openlens_engine::Filters,
    path: &str,
) -> Vec<String> {
    let loaded = crate::load_map(state, &p.id).await;
    let src = openlens_engine::source(loaded.as_ref().map(|(m, _)| m));
    let sessions = openlens_engine::sessions_on_path(&state.query, &p.id, &src, f, path).await;
    let mut sessions = sessions.unwrap_or_default();
    let ids = sessions.iter().cloned().collect();
    let recorded = crate::replay::recorded(state, &p.id, ids).await;
    sessions.retain(|s| recorded.contains(s));
    sessions
}

fn cannot_show(e: &str) -> Response {
    html(
        StatusCode::BAD_REQUEST,
        openlens_ui::message("Can't show that", e),
    )
}

/// `GET /p/{id}/heatmap?path=&mode=` and the filters.
pub(super) async fn heatmap_page(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<HeatmapQuery>,
) -> Response {
    let Some(p) = project(&state, id).await else {
        return html(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let f = match q.board.filters(&auth::tz_for(&state, &headers)) {
        Ok(f) => f,
        Err(e) => return cannot_show(&e.to_string()),
    };
    let mode = openlens_ui::heatmap_mode(q.mode.as_deref());
    let path = q.path.unwrap_or_default();
    let shell = openlens_ui::waiting_shell(
        "Heatmap",
        &openlens_ui::ProjectInfo {
            id: &p.id,
            name: &p.name,
            key: &p.api_key,
        },
        "Reading the clicks…",
        None,
        &openlens_ui::ShellFilters {
            filters: &f,
            path: "/heatmap",
            page: &openlens_ui::heatmap_own(&path, mode),
            with_period: true,
        },
    );
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, heatmap_content(state, p, f, path, mode)).await
}

/// The heatmap of `path`, or of the most viewed page, computed now.
async fn heatmap_content(
    state: AppState,
    p: openlens_meta::Project,
    f: openlens_engine::Filters,
    path: String,
    mode: &'static str,
) -> Response {
    let feature_map = crate::load_map(&state, &p.id).await;
    let feature_map = feature_map.as_ref().map(|(m, _)| m);
    let bar = openlens_engine::filter_options(&state.query, &p.id, &f, feature_map).await;
    let mut bar = match bar {
        Ok(b) => b,
        Err(e) => return cannot_show(&e.to_string()),
    };
    crate::environments::offer(&state, &p.id, &mut bar, &f.environment).await;
    // The Heatmap tab (#592) names no page: open the most viewed one, or
    // the empty state when there is none yet.
    let (path, first_pages) = if path.is_empty() {
        match pages_for(&state, &p, f.clone()).await {
            Ok(pages) => {
                let top = pages.first().map(|pg| pg.path.clone()).unwrap_or_default();
                (top, Some(pages))
            }
            // Not the empty state: the app may have pages.
            Err(e) => return cannot_show(&e.to_string()),
        }
    } else {
        (path, None)
    };
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let view = openlens_ui::HeatmapView {
        path: &path,
        mode,
        read: None,
        overlay: None,
        pages: &[],
        bar: &bar,
        filters: &f,
    };
    if path.is_empty() {
        // No page viewed yet: the page with its empty state, no query.
        return html(StatusCode::OK, openlens_ui::heatmap(&info, &view));
    }
    let beside = Beside {
        scroll: true,
        dead: mode == "rage",
    };
    // The recorded visits of this page, to draw the map over the real one,
    // and the most viewed pages, for the picker. Without them the map still
    // shows.
    let (map, sessions, pages) = tokio::join!(
        click_map_for(&state, &p, &path, f.clone(), (Some(SKETCHED), beside)),
        recorded_sessions(&state, &p, &f, &path),
        async {
            match first_pages {
                Some(pages) => Ok(pages),
                None => pages_for(&state, &p, f.clone()).await,
            }
        }
    );
    // Which visit shows the page is looked for when the link is followed:
    // it reads recordings.
    let overlay =
        (!sessions.is_empty()).then(|| openlens_ui::heatmap_overlay_href(&p.id, &path, &f));
    let pages = pages.unwrap_or_default();
    // A period it cannot read is said on the page, whose bar has another.
    let why = map.as_ref().err().map(ToString::to_string);
    let status = if why.is_some() {
        StatusCode::BAD_REQUEST
    } else {
        StatusCode::OK
    };
    let read = map
        .as_ref()
        .map(|m| openlens_ui::HeatmapRead {
            map: &m.map,
            elements: &m.elements,
            scroll: m.scroll.as_ref(),
            dead: m.dead.as_ref(),
            days: (&m.period.from, &m.period.to),
        })
        .map_err(|_| why.as_deref().unwrap_or_default());
    html(
        status,
        openlens_ui::heatmap(
            &info,
            &openlens_ui::HeatmapView {
                read: Some(read),
                overlay: overlay.as_deref(),
                pages: &pages,
                ..view
            },
        ),
    )
}

pub(super) async fn heatmap_json(
    _: crate::access::SessionData,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<HeatmapQuery>,
) -> Response {
    let Some(p) = project(&state, id).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(path) = q.path else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Ok(f) = q.board.filters(&auth::tz_for(&state, &headers)) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    match click_map_for(&state, &p, &path, f, (None, Beside::default())).await {
        Ok(m) => (
            [(header::CACHE_CONTROL, "no-store")],
            axum::Json(serde_json::json!({
                "columns": m.columns,
                "row": m.row,
                "map": m.map,
            })),
        )
            .into_response(),
        Err(_) => StatusCode::BAD_REQUEST.into_response(),
    }
}

pub(super) async fn heatmap_overlay(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<HeatmapQuery>,
) -> Response {
    let Some(p) = project(&state, id).await else {
        return html(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let f = match q.board.filters(&auth::tz_for(&state, &headers)) {
        Ok(f) => f,
        Err(e) => return cannot_show(&e.to_string()),
    };
    let path = q.path.unwrap_or_default();
    let session = match q.session.filter(|s| openlens_replay::valid_id(s)) {
        Some(asked) => Some(asked),
        None => {
            let sessions = recorded_sessions(&state, &p, &f, &path).await;
            // When no recording shows the page, the player says so.
            let latest = sessions.first().cloned();
            let (root, pid, page) = (state.data_dir.clone(), p.id.clone(), path.clone());
            tokio::task::spawn_blocking(move || {
                openlens_engine::recorded_page::visit(&root, &pid, &sessions, &page)
            })
            .await
            .ok()
            .flatten()
            .or(latest)
        }
    };
    let Some(session) = session.filter(|_| !path.is_empty()) else {
        return html(
            StatusCode::NOT_FOUND,
            openlens_ui::message("No recording", "Pick a page with a recorded visit."),
        );
    };
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    player_csp(html(
        StatusCode::OK,
        openlens_ui::heatmap_overlay(&info, &path, &session, &f),
    ))
}
