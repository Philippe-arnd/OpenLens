//! The Audience page.

use super::*;

#[derive(serde::Deserialize)]
struct AccountsSort {
    #[serde(default)]
    accounts_sort: Option<String>,
}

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
    // The column the accounts are sorted by (#1147).
    let sort = serde_urlencoded::from_str::<AccountsSort>(&raw)
        .ok()
        .and_then(|s| s.accounts_sort);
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
        let (b, accounts) = tokio::join!(
            filter_bar(&state, &p.id, &f, map.as_ref().map(|(m, _)| m)),
            // Account health, shown when the app sends `account` (#719).
            crate::accounts::of_project(&state, &p.id, &f.environment, sort.as_deref())
        );
        let info = openlens_ui::ProjectInfo {
            id: &p.id,
            name: &p.name,
            key: &p.api_key,
        };
        match b {
            Ok(b) => html_page(
                StatusCode::OK,
                openlens_ui::audience(&info, &b, &f, accounts.as_ref()),
            ),
            Err(e) => cant_show(&e.to_string()),
        }
    })
    .await
}
