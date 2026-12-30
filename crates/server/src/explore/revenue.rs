//! The Revenue page.

use super::*;

/// `GET /p/{id}/revenue` (#231).
pub(crate) async fn revenue(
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
    let shell = waiting(
        &p,
        "Revenue",
        "Adding up the payments…",
        &bar_of(&f, "/revenue", &[]),
    );
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, content(state, p, f)).await
}

/// The page, computed now.
async fn content(
    state: AppState,
    p: openlens_meta::Project,
    f: openlens_engine::Filters,
) -> Response {
    let map = crate::load_map(&state, &p.id).await;
    let (found, subscribed) = tokio::join!(
        crate::boards::with_revenue(&state, &p.id, &f, map.as_ref().map(|(m, v)| (m, *v))),
        crate::subscriptions::of_project(&state, &p.id, &f.environment)
    );
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let found = found
        .map_err(|e| e.to_string())
        .and_then(|(b, r)| Ok((b, r?)));
    let recurring_unread = subscribed.is_err();
    let recurring = block(&p.id, "subscriptions", subscribed).flatten();
    match found {
        Ok((b, r)) => html_page(
            StatusCode::OK,
            openlens_ui::revenue(
                &info,
                &b,
                &f,
                &openlens_ui::RevenueView {
                    payments: r.as_ref(),
                    recurring: recurring.as_ref(),
                    recurring_unread,
                },
            ),
        ),
        Err(e) => cant_show(&e),
    }
}
