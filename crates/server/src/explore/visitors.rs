//! All visitors: the map, devices and languages (#1347).

use super::*;

/// `GET /p/{id}/audience/visitors` (#225, #1347).
pub(crate) async fn visitors(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let raw = raw.unwrap_or_default();
    let Ok(q) = serde_urlencoded::from_str::<FilterQuery>(&raw) else {
        return not_found("Unreadable filters.");
    };
    crate::audience::init(&state.data_dir);
    let f = q.filters(&auth::tz_for(&state, &headers));
    let shell = waiting(
        &p,
        "All visitors",
        "Counting the visitors…",
        &bar_of(&f, "/audience/visitors", &[]),
    );
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, async move {
        let map = crate::load_map(&state, &p.id).await;
        let caller = Caller::default();
        let (b, a) = tokio::join!(
            filter_bar(&state, &p.id, &f, map.as_ref().map(|(m, _)| m)),
            cmd::GetAudience::run(&state, &caller, filtered(&p, &f))
        );
        let info = openlens_ui::ProjectInfo {
            id: &p.id,
            name: &p.name,
            key: &p.api_key,
        };
        match (b, a) {
            (Ok(b), Ok(a)) => html_page(
                StatusCode::OK,
                openlens_ui::visitors(&info, &b, &f, &a, crate::audience::has_geo()),
            ),
            (Err(e), _) => cant_show(&e.to_string()),
            (_, Err(e)) => cant_show(&e.to_string()),
        }
    })
    .await
}
