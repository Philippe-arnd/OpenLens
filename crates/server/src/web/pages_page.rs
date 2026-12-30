//! The Pages page.

use super::*;

#[derive(Deserialize)]
pub(super) struct PagesQuery {
    #[serde(flatten)]
    board: crate::board_query::BoardQuery,
    search: Option<String>,
    /// `people` (when absent), `views` or `path`.
    sort: Option<String>,
    limit: Option<String>,
}

/// Lines of the page before *Show more*.
const LINES: usize = 25;

pub(super) async fn pages_page(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<PagesQuery>,
) -> Response {
    let Some(p) = project(&state, id).await else {
        return html(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let cannot = |e: &str| {
        let page = openlens_ui::message("Can't show that", e);
        html(StatusCode::BAD_REQUEST, page)
    };
    let f = match q.board.filters(&auth::tz_for(&state, &headers)) {
        Ok(f) => f,
        Err(e) => return cannot(&e.to_string()),
    };
    let search = q.search.as_deref().unwrap_or_default().trim();
    let sort = q.sort.as_deref().filter(|s| !s.is_empty());
    let sort = sort.unwrap_or("people");
    let input = openlens_engine::commands::pages::ListInput {
        project: p.id.clone(),
        filters: f.clone(),
        search: Some(search.to_owned()),
        sort: Some(sort.to_owned()),
        limit: Some(q.limit.and_then(|n| n.parse().ok()).unwrap_or(LINES)),
        ..Default::default()
    };
    let map = crate::load_map(&state, &p.id).await;
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    // The list runs `pages.list`, as the MCP `pages` tool does (#961).
    let caller = openlens_engine::commands::Caller::default();
    let struggle = crate::features::struggle(&state, &p.id, &f.environment);
    let (b, list, vitals, struggle, searches) = tokio::join!(
        openlens_engine::filter_options(&state.query, &p.id, &f, map.as_ref().map(|(m, _)| m)),
        <openlens_engine::commands::pages::List as openlens_engine::commands::Command>::run(
            &state, &caller, input
        ),
        openlens_engine::vitals(&state.query, &p.id, &f, map.as_ref().map(|(m, _)| m)),
        struggle,
        crate::api::signals::searches_for(&state, &headers, &p.id, None, &f.environment)
    );
    // Without the vitals, the page still shows the rest and says it.
    let vitals = vitals
        .inspect_err(|err| tracing::warn!(project = %p.id, %err, "web vitals not read"))
        .ok();
    let (b, list) = (
        b.map_err(|e| e.to_string()),
        list.map_err(|e| e.to_string()),
    );
    match (b, list) {
        (Ok(mut b), Ok(l)) => {
            crate::environments::offer(&state, &p.id, &mut b, &f.environment).await;
            b.window = Some(l.period.window());
            let struggle = struggle.ok();
            let view = openlens_ui::PagesView {
                days: (&l.period).into(),
                list: &l.pages,
                total: l.total,
                search,
                sort,
                unread: l.recordings_unread,
                recordings_failed: l.recordings_failed,
                vitals: vitals.as_deref(),
                struggle: struggle.as_ref(),
                searches: searches.as_ref(),
            };
            html(StatusCode::OK, openlens_ui::pages(&info, &b, &f, &view))
        }
        (Err(e), _) | (_, Err(e)) => cannot(&e),
    }
}
