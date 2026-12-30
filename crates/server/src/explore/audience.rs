//! The Audience page.

use super::*;

/// `GET /p/{id}/audience` (#225).
pub(crate) async fn audience(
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
    // The accounts have their own page (#1348).
    if let Some(to) = accounts::moved(&p.id, &raw) {
        return axum::response::Redirect::permanent(&to).into_response();
    }
    let f = q.filters(&auth::tz_for(&state, &headers));
    let shell = waiting(
        &p,
        "Audience",
        "Computing the audience…",
        &bar_of(&f, "/audience", &[]),
    );
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, async move {
        let map = crate::load_map(&state, &p.id).await;
        let b = filter_bar(&state, &p.id, &f, map.as_ref().map(|(m, _)| m)).await;
        let accounts = accounts::sends_accounts(&state, &p.id);
        let info = openlens_ui::ProjectInfo {
            id: &p.id,
            name: &p.name,
            key: &p.api_key,
        };
        match b {
            Ok(b) => html_page(
                StatusCode::OK,
                openlens_ui::audience(&info, &b, &f, accounts),
            ),
            Err(e) => cant_show(&e.to_string()),
        }
    })
    .await
}
