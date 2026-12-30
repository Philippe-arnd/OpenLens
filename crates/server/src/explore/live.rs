//! The Live page.

use super::*;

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
            let mut r = html_page(StatusCode::OK, openlens_ui::live(&info, &f, &l));
            if let Ok(v) = HeaderValue::from_str(&format!("10;url=/p/{}/live{query}", p.id)) {
                r.headers_mut().insert(header::REFRESH, v);
            }
            r
        }
        Err(e) => cant_show(&e.to_string()),
    }
}
