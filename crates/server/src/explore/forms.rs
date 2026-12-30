//! The Forms page.

use super::*;

/// `GET /p/{id}/forms` (#232).
pub(crate) async fn forms(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let Ok(q) = serde_urlencoded::from_str::<FilterQuery>(&raw.unwrap_or_default()) else {
        return not_found("Unreadable filters.");
    };
    let f = q.filters(&auth::tz_for(&state, &headers));
    let map = crate::load_map(&state, &p.id).await;
    let caller = Caller::default();
    let input = cmd::FormsInput {
        project: p.id.clone(),
        filters: f.clone(),
        days: None,
    };
    let (b, list) = tokio::join!(
        filter_bar(&state, &p.id, &f, map.as_ref().map(|(m, _)| m)),
        cmd::Forms::run(&state, &caller, input)
    );
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    match (b, list) {
        (Ok(b), Ok(mut list)) => {
            // "Replay a session that gave up" only when it was recorded (#1040).
            crate::replay::keep_recorded(&state, &p.id, &mut list, |x| &mut x.abandoned_session)
                .await;
            html_page(StatusCode::OK, openlens_ui::forms(&info, &b, &f, &list))
        }
        (Err(e), _) => cant_show(&e.to_string()),
        (_, Err(e)) => cant_show(&e.to_string()),
    }
}
