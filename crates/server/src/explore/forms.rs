//! The Forms page.

use super::*;

/// The days read when the filters name no period: those of `explore.forms`.
const DAYS: i64 = 30;

/// `GET /p/{id}/forms` (#232, #1394).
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
    let raw = raw.unwrap_or_default();
    let Ok(q) = serde_urlencoded::from_str::<crate::board_query::BoardQuery>(&raw) else {
        return not_found("Unreadable filters.");
    };
    let f = match q.filters(&auth::tz_for(&state, &headers)) {
        Ok(f) => f,
        Err(e) => return cant_show(&e.to_string()),
    };
    let map = crate::load_map(&state, &p.id).await;
    let caller = Caller::default();
    let input = cmd::FormsInput {
        project: p.id.clone(),
        filters: f.clone(),
        days: None,
    };
    let (b, period, list) = tokio::join!(
        filter_bar(&state, &p.id, &f, map.as_ref().map(|(m, _)| m)),
        f.period(&state.query, &p.id, DAYS),
        cmd::Forms::run(&state, &caller, input)
    );
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    match (b, period, list) {
        (Ok(mut b), Ok(period), Ok(mut list)) => {
            b.window = Some(period.window());
            // "Watch one that gave up" only when it was recorded (#1040).
            crate::replay::keep_recorded(&state, &p.id, &mut list, |x| &mut x.abandoned_session)
                .await;
            let page = openlens_ui::forms(&info, &b, &f, &(&period).into(), &list);
            html_page(StatusCode::OK, page)
        }
        (Err(e), ..) | (_, Err(e), _) => cant_show(&e.to_string()),
        (.., Err(e)) => cant_show(&e.to_string()),
    }
}
