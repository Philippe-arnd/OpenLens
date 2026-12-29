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
    /// The filters of the page it is opened from, the environment first.
    #[serde(flatten)]
    filters: FilterQuery,
}

/// The click map of `path` through `pages.click_map` (#961): the UI and
/// the MCP `pages` tool share one path.
pub(super) async fn click_map_for(
    state: &AppState,
    p: &openlens_meta::Project,
    path: &str,
    filters: openlens_engine::Filters,
) -> Result<openlens_engine::commands::pages::PageMap, openlens_engine::commands::Error> {
    use openlens_engine::commands::{Caller, Command, pages};
    let input = pages::ClickMapInput {
        project: p.id.clone(),
        path: path.to_owned(),
        filters,
        viewport: None,
        cells: None,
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
        viewport: None,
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
    let (root, pid) = (state.data_dir.clone(), p.id.clone());
    let recorded: std::collections::HashSet<String> =
        match tokio::task::spawn_blocking(move || openlens_replay::list(&root, &pid, None)).await {
            Ok(Ok(l)) => l.into_iter().map(|r| r.session_id).collect(),
            _ => Default::default(),
        };
    let mut sessions = sessions.unwrap_or_default();
    sessions.retain(|s| recorded.contains(s));
    sessions
}

fn cannot_show(e: &openlens_engine::commands::Error) -> Response {
    html(
        StatusCode::BAD_REQUEST,
        openlens_ui::message("Can't show that", &e.to_string()),
    )
}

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
    let f = q.filters.filters(&auth::tz_for(&state, &headers));
    let feature_map = crate::load_map(&state, &p.id).await;
    let feature_map = feature_map.as_ref().map(|(m, _)| m);
    let bar = openlens_engine::filter_options(&state.query, &p.id, &f, feature_map).await;
    let mut bar = match bar {
        Ok(b) => b,
        Err(e) => {
            return html(
                StatusCode::BAD_REQUEST,
                openlens_ui::message("Can't show that", &e.to_string()),
            );
        }
    };
    crate::environments::offer(&state, &p.id, &mut bar, &f.environment).await;
    // The Heatmap tab (#592) names no page: open the most viewed one, or
    // the empty state when there is none yet.
    let (path, first_pages) = match q.path.filter(|s| !s.is_empty()) {
        Some(path) => (path, None),
        None => match pages_for(&state, &p, f.clone()).await {
            Ok(pages) => {
                let top = pages.first().map(|pg| pg.path.clone()).unwrap_or_default();
                (top, Some(pages))
            }
            // Not the empty state: the app may have pages.
            Err(e) => return cannot_show(&e),
        },
    };
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    if path.is_empty() {
        // No page viewed yet: the page with its empty state, no query.
        let none = openlens_engine::ClickMap {
            path: String::new(),
            cells: Vec::new(),
            clicks: 0,
            viewport: 0,
        };
        let view = openlens_ui::HeatmapView {
            mode: "clicks",
            pages: &[],
            bar: &bar,
            filters: &f,
        };
        return html(
            StatusCode::OK,
            openlens_ui::heatmap(&info, &none, None, &view),
        );
    }
    let map = match click_map_for(&state, &p, &path, f.clone()).await {
        Ok(m) => m.map,
        Err(e) => return cannot_show(&e),
    };
    // The recorded visits of this page, to draw the heatmap over the real
    // page, and the most viewed pages: the picker, and this page's labels
    // and scroll depth (#548). Without them the map still shows.
    let (sessions, pages) = tokio::join!(recorded_sessions(&state, &p, &f, &path), async {
        match first_pages {
            Some(pages) => Ok(pages),
            None => pages_for(&state, &p, f.clone()).await,
        }
    });
    let pages = pages.unwrap_or_default();
    // Which visit shows the page is looked for when the link is followed:
    // it reads recordings.
    let overlay =
        (!sessions.is_empty()).then(|| openlens_ui::heatmap_overlay_href(&p.id, &path, &f));
    html(
        StatusCode::OK,
        openlens_ui::heatmap(
            &info,
            &map,
            overlay.as_deref(),
            &openlens_ui::HeatmapView {
                mode: q.mode.as_deref().unwrap_or("clicks"),
                pages: &pages,
                bar: &bar,
                filters: &f,
            },
        ),
    )
}

pub(super) async fn heatmap_json(
    _: crate::access::SessionData,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<HeatmapQuery>,
) -> Response {
    let Some(p) = project(&state, id).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(path) = q.path else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    match click_map_for(&state, &p, &path, q.filters.filters("UTC")).await {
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
    Path(id): Path<String>,
    Query(q): Query<HeatmapQuery>,
) -> Response {
    let Some(p) = project(&state, id).await else {
        return html(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let f = q.filters.filters("UTC");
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
