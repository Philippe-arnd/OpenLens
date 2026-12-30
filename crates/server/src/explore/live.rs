//! The Live page.

use super::*;
use openlens_engine::commands::alerts;

/// `GET /p/{id}/live` (#228).
pub(crate) async fn live(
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
    let f = q.filters(&auth::tz_for(&state, &headers));
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    // Keep the filters across refreshes (re-encoded, so nothing else rides along).
    let keep = serde_urlencoded::from_str::<Vec<(String, String)>>(&raw)
        .unwrap_or_default()
        .into_iter()
        .filter(|(k, _)| ["env", "role", "release", "internal", "tz"].contains(&k.as_str()))
        .collect::<Vec<_>>();
    // "Roles and pages" is open only as the address says: the page loads
    // again every 10 seconds, which would close it.
    let more = serde_urlencoded::from_str::<Vec<(String, String)>>(&raw)
        .is_ok_and(|q| q.iter().any(|(k, v)| k == "more" && v == "1"));
    let mut keep = keep;
    if more {
        keep.push(("more".to_owned(), "1".to_owned()));
    }
    let query = if keep.is_empty() {
        String::new()
    } else {
        format!(
            "?{}",
            serde_urlencoded::to_string(&keep).unwrap_or_default()
        )
    };
    match cmd::GetLive::run(&state, &Caller::default(), filtered(&p, &f)).await {
        Ok(mut l) => {
            crate::replay::keep_recorded(&state, &p.id, &mut l.events, |r| &mut r.session_id).await;
            // No event is read for the checks: this page loads every 10 s.
            let uptime = alerts::uptime(&state.meta, &p.id, alerts::status(&state.meta, &p.id));
            // The environments only: this page loads every 10 s, and the
            // roles and the releases read events.
            let mut bar = openlens_engine::Board::default();
            if let Some(stored) = block(&p.id, "environments", state.query.raw_summary(&p.id).await)
            {
                bar.environments = stored.environments;
            }
            crate::environments::offer(&state, &p.id, &mut bar, &f.environment).await;
            let map = state.feature_map(&p.id).await;
            let names: std::collections::BTreeMap<String, String> = map
                .iter()
                .flat_map(|(m, _)| &m.features)
                .map(|x| (x.key.clone(), x.name.clone()))
                .collect();
            let ids = l.events.iter().map(|e| e.distinct_id.as_str());
            let people = crate::identity::names_of(&state, &p.id, ids).await;
            let view = openlens_ui::LiveView {
                live: &l,
                uptime: &uptime,
                bar: &bar,
                names: &names,
                people: &people,
                more,
            };
            let mut r = html_page(StatusCode::OK, openlens_ui::live(&info, &f, &view));
            if let Ok(v) = HeaderValue::from_str(&format!("10;url=/p/{}/live{query}", p.id)) {
                r.headers_mut().insert(header::REFRESH, v);
            }
            r
        }
        Err(e) => cant_show(&e.to_string()),
    }
}
