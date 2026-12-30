//! The events page (#544): the event list with its filters and pager,
//! and the events the map declares (#1079, D-175), each with its feature.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde::Deserialize;

use super::{html, project};
use crate::api::FilterQuery;
use crate::{AppState, auth};

#[derive(Deserialize)]
struct EventsQuery {
    #[serde(flatten)]
    f: FilterQuery,
    family: Option<String>,
    person: Option<String>,
    path: Option<String>,
    browser: Option<String>,
    search: Option<String>,
    days: Option<String>,
    sort: Option<String>,
    before: Option<String>,
    before_id: Option<String>,
    after: Option<String>,
}

/// The parameters that say where a page starts (`skip`: links made before
/// 0.19.1).
const CURSOR: [&str; 4] = ["before", "before_id", "after", "skip"];

pub(super) async fn events(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let Some(p) = project(&state, id).await else {
        return html(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let raw = raw.unwrap_or_default();
    let Ok(q) = serde_urlencoded::from_str::<EventsQuery>(&raw) else {
        return html(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Can't show that", "Unreadable filters."),
        );
    };
    let some = |v: &Option<String>| {
        v.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let f = q.f.filters(&auth::tz_for(&state, &headers));
    // This page has its own days, and says them.
    let own_days = openlens_engine::Filters {
        window: openlens_engine::Window::Fixed,
        ..f.clone()
    };
    let eq = openlens_engine::EventQuery {
        event: some(&q.f.event),
        family: some(&q.family),
        person: some(&q.person),
        path: some(&q.path),
        browser: some(&q.browser),
        search: some(&q.search),
        days: some(&q.days).and_then(|d| d.parse().ok()),
        sort: some(&q.sort).filter(|s| s == "event" || s == "person"),
        before: some(&q.before),
        before_id: some(&q.before_id),
        // As sent: the value of a row, spaces included.
        after: q.after.clone(),
        limit: 100,
    };
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let map = crate::load_map(&state, &p.id).await;
    let m = map.as_ref().map(|(m, _)| m);
    let (b, rows, declared) = tokio::join!(
        openlens_engine::filter_options(&state.query, &p.id, &f, m),
        openlens_engine::event_list(&state.query, &p.id, &own_days, m, &eq),
        openlens_engine::tracking::declared_events(&state.query, &p.id, m, &f)
    );
    match (b, rows) {
        (Ok(mut b), Ok(mut rows)) => {
            crate::environments::offer(&state, &p.id, &mut b, &f.environment).await;
            crate::replay::keep_recorded(&state, &p.id, &mut rows, |r| &mut r.session_id).await;
            // The next page keeps every filter and starts after the last row.
            let last = rows.last().filter(|_| rows.len() == eq.limit);
            let next = last.map(|last| {
                let mut kept: Vec<(String, String)> =
                    serde_urlencoded::from_str::<Vec<(String, String)>>(&raw)
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|(k, _)| !CURSOR.contains(&k.as_str()))
                        .collect();
                kept.push(("before".into(), last.timestamp.clone()));
                kept.push(("before_id".into(), last.uuid.clone()));
                match eq.sort.as_deref() {
                    Some("event") => kept.push(("after".into(), last.event.clone())),
                    Some(_) => kept.push(("after".into(), last.distinct_id.clone())),
                    None => {}
                }
                format!(
                    "/p/{}/events?{}",
                    p.id,
                    serde_urlencoded::to_string(&kept).unwrap_or_default()
                )
            });
            html(
                StatusCode::OK,
                openlens_ui::events(&info, &b, &rows, &declared, &f, &eq, next.as_deref()),
            )
        }
        (Err(e), _) | (_, Err(e)) => html(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Can't show that", &e.to_string()),
        ),
    }
}
