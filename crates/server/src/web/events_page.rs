//! The events page (#544, #1403): how many events the filters keep and when
//! they came, the event list, and the events the map declares (#1079, D-175).
//! The list is sent without waiting for the count.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde::Deserialize;

use openlens_engine::commands::events::{Summary, SummaryInput};
use openlens_engine::commands::{Caller, Command};
use openlens_engine::{Filters, Window};
use openlens_ui::{Curve, EventCount};

use super::{html, project};
use crate::board_query::BoardQuery;
use crate::{AppState, auth};

/// Lines of the page before *Show more*.
const LINES: usize = 25;

/// Days read when the address chooses none, up to now: the newest events are
/// those that people look for here.
const DAYS: i64 = 28;

#[derive(Deserialize)]
struct EventsQuery {
    #[serde(flatten)]
    b: BoardQuery,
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
    let mut f = match q.b.filters(&auth::tz_for(&state, &headers)) {
        Ok(f) => f,
        Err(e) => {
            return html(
                StatusCode::BAD_REQUEST,
                openlens_ui::message("Can't show that", &e.to_string()),
            );
        }
    };
    if let Some(days) = some(&q.days).and_then(|d| d.parse().ok()) {
        last_days(&mut f, days);
    }
    // The last days up to now; the period of the bar once one is chosen.
    let days = (f.window == Window::DEFAULT_PAGE).then_some(DAYS);
    let eq = openlens_engine::EventQuery {
        event: some(&q.b.f.event),
        family: some(&q.family),
        person: some(&q.person),
        path: some(&q.path),
        browser: some(&q.browser),
        search: some(&q.search),
        days,
        sort: some(&q.sort).filter(|s| s == "event" || s == "person"),
        before: some(&q.before),
        before_id: some(&q.before_id),
        // As sent: the value of a row, spaces included.
        after: q.after.clone(),
        limit: LINES,
    };
    let map = crate::load_map(&state, &p.id).await;
    let m = map.as_ref().map(|(m, _)| m);
    // What the map declares is read over 30 days, whatever the period.
    let always = Filters {
        window: Window::Fixed,
        ..f.clone()
    };
    let (b, rows, declared) = tokio::join!(
        openlens_engine::filter_options(&state.query, &p.id, &f, m),
        openlens_engine::event_list(&state.query, &p.id, &f, m, &eq),
        openlens_engine::tracking::declared_events(&state.query, &p.id, m, &always)
    );
    let (mut b, mut rows) = match (b, rows) {
        (Ok(b), Ok(rows)) => (b, rows),
        (Err(e), _) | (_, Err(e)) => {
            return html(
                StatusCode::BAD_REQUEST,
                openlens_ui::message("Can't show that", &e.to_string()),
            );
        }
    };
    crate::environments::offer(&state, &p.id, &mut b, &f.environment).await;
    crate::replay::keep_recorded(&state, &p.id, &mut rows, |r| &mut r.session_id).await;
    let ids = rows.iter().map(|r| r.distinct_id.as_str());
    let people = crate::identity::names_of(&state, &p.id, ids).await;
    let next = next_page(&p.id, &raw, &eq, &rows);
    let input = SummaryInput {
        project: p.id.clone(),
        filters: f.clone(),
        days,
        event: eq.event.clone(),
        family: eq.family.clone(),
        person: eq.person.clone(),
        path: eq.path.clone(),
        browser: eq.browser.clone(),
        search: eq.search.clone(),
    };
    let shown = move |curve: Curve<'_>| {
        let info = openlens_ui::ProjectInfo {
            id: &p.id,
            name: &p.name,
            key: &p.api_key,
        };
        let view = openlens_ui::EventsView {
            rows: &rows,
            declared: &declared,
            query: &eq,
            people: &people,
            next: next.as_deref(),
            curve,
        };
        openlens_ui::events(&info, &b, &f, &view)
    };
    crate::streamed::page(shown(Curve::Counting), async move {
        let read = Summary::run(&state, &Caller::default(), input).await;
        let curve = match &read {
            Ok(s) => Curve::Read(EventCount::from(s)),
            Err(err) => {
                tracing::warn!(%err, "the events could not be counted");
                Curve::Unread
            }
        };
        html(StatusCode::OK, shown(curve))
    })
    .await
}

/// `days` of an older link (`?days=90`): that many days and today, as the
/// filter bar chooses them. A period of the bar comes first.
fn last_days(f: &mut Filters, days: i64) {
    let zone: chrono_tz::Tz = f.tz.parse().unwrap_or(chrono_tz::UTC);
    let to = chrono::Utc::now().with_timezone(&zone).date_naive();
    if f.window == Window::DEFAULT_PAGE {
        let from = to - chrono::Duration::days(days.clamp(1, 90));
        f.window = Window::Range { from, to };
    }
}

/// The address of the lines after `rows`: every filter kept, from the last
/// one on. None when they were the last ones.
fn next_page(
    project: &str,
    raw: &str,
    eq: &openlens_engine::EventQuery,
    rows: &[openlens_engine::EventRow],
) -> Option<String> {
    let last = rows.last().filter(|_| rows.len() == eq.limit)?;
    let mut kept: Vec<(String, String)> = serde_urlencoded::from_str::<Vec<(String, String)>>(raw)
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
    let query = serde_urlencoded::to_string(&kept).unwrap_or_default();
    Some(format!("/p/{project}/events?{query}"))
}
