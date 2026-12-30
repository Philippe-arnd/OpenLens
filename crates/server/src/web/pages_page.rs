//! The Pages page.

use super::*;

pub(super) async fn pages_page(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<FilterQuery>,
) -> Response {
    let Some(p) = project(&state, id).await else {
        return html(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let f = q.filters(&auth::tz_for(&state, &headers));
    let map = crate::load_map(&state, &p.id).await;
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    // The list runs `pages.list`, as the MCP `pages` tool does (#961).
    let struggle = crate::features::struggle(&state, &p.id, &f.environment);
    let (b, list, vitals, struggle, searches) = tokio::join!(
        openlens_engine::filter_options(&state.query, &p.id, &f, map.as_ref().map(|(m, _)| m)),
        pages_for(&state, &p, f.clone()),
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
            html(
                StatusCode::OK,
                openlens_ui::pages(
                    &info,
                    &b,
                    &l,
                    vitals.as_deref(),
                    struggle.ok().as_ref(),
                    searches.as_ref(),
                    &f,
                ),
            )
        }
        (Err(e), _) | (_, Err(e)) => html(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Can't show that", &e),
        ),
    }
}
