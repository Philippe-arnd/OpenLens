//! The Retention page.

use super::*;

/// `GET /p/{id}/retention` (#619): the weekly cohorts, as the whole board
/// gives them, the survival curve, as in the churn report, the shape of use
/// (#1105) and the app's rhythm (#1098). One that cannot be read leaves the
/// others on the page (#1198).
pub(crate) async fn retention(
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
        "Retention",
        "Computing the cohorts…",
        &bar_of(&f, "/retention", &[]),
    );
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, async move {
        let map = crate::load_map(&state, &p.id).await;
        // 90 days of people, on a page that already shows it is working: as
        // patient as a board (D-267).
        let state = AppState {
            query: state.query.patient(),
            ..state
        };
        let caller = Caller::default();
        let of = openlens_engine::commands::views::FilteredInput {
            project: p.id.clone(),
            filters: f.clone(),
        };
        let shape = openlens_engine::commands::usage::ShapeInput {
            project: p.id.clone(),
            filters: f.clone(),
            feature: None,
            account: None,
            period: None,
        };
        let m = map.as_ref().map(|(m, v)| (m, *v));
        let (b, cohorts, stay, rhythm, shape) = tokio::join!(
            filter_bar(&state, &p.id, &f, m.map(|(m, _)| m)),
            openlens_engine::retention_cohorts(&state.query, &p.id, &f, m),
            openlens_engine::churn::stay(&state.query, &p.id, m.map(|(m, _)| m), &f),
            openlens_engine::commands::usage::Rhythm::run(&state, &caller, of),
            openlens_engine::commands::usage::Shape::run(&state, &caller, shape)
        );
        let b = match b {
            Ok(b) => b,
            Err(e) => return cant_show(&e.to_string()),
        };
        let info = openlens_ui::ProjectInfo {
            id: &p.id,
            name: &p.name,
            key: &p.api_key,
        };
        html_page(
            StatusCode::OK,
            openlens_ui::retention(
                &info,
                &b,
                &f,
                block(&p.id, "cohorts", cohorts).as_deref(),
                block(&p.id, "survival", stay).as_ref(),
                block(&p.id, "rhythm", rhythm).as_ref(),
                block(&p.id, "shape", shape).as_ref(),
            ),
        )
    })
    .await
}
