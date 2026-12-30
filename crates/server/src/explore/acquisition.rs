//! The Acquisition page.

use super::*;

#[derive(Deserialize)]
pub(crate) struct AcqParams {
    #[serde(flatten)]
    f: FilterQuery,
    by: Option<String>,
    touch: Option<String>,
    view: Option<String>,
}

/// `GET /p/{id}/acquisition?by=channel|source|campaign|referrer|page&touch=first|last` (#226),
/// or `?view=lifecycle`: every step ([`super::lifecycle`]).
pub(crate) async fn acquisition(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let Ok(q) = serde_urlencoded::from_str::<AcqParams>(&raw.unwrap_or_default()) else {
        return not_found("Unreadable filters.");
    };
    let f = q.f.filters(&auth::tz_for(&state, &headers));
    if q.view.as_deref() == Some("lifecycle") {
        return super::lifecycle::page(state, p, f, q.by).await;
    }
    let by = cmd::acquisition_by(q.by.as_deref());
    let touch = if q.touch.as_deref() == Some("last") {
        "last"
    } else {
        "first"
    };
    let shell = waiting(
        &p,
        "Acquisition",
        "Counting where people come from…",
        &bar_of(&f, "/acquisition", &[("by", by), ("touch", touch)]),
    );
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, content(state, p, f, by, touch)).await
}

/// The page, computed now.
async fn content(
    state: AppState,
    p: openlens_meta::Project,
    f: openlens_engine::Filters,
    by: &'static str,
    touch: &'static str,
) -> Response {
    let map = crate::load_map(&state, &p.id).await;
    let input = cmd::AcquisitionInput {
        project: p.id.clone(),
        filters: f.clone(),
        by: Some(by.to_owned()),
        touch: Some(touch.to_owned()),
    };
    let caller = Caller::default();
    let (b, a) = tokio::join!(
        filter_bar(&state, &p.id, &f, map.as_ref().map(|(m, _)| m)),
        cmd::GetAcquisition::run(&state, &caller, input)
    );
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    match (b, a) {
        (Ok(b), Ok(a)) => html_page(
            StatusCode::OK,
            openlens_ui::acquisition(&info, &b, &f, &a.report, a.by, a.last),
        ),
        (Err(e), _) => cant_show(&e.to_string()),
        (_, Err(e)) => cant_show(&e.to_string()),
    }
}
