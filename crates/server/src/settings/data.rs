//! The forms of the *Data* tab: export and delete.

use super::*;

/// `POST /p/{id}/settings/delete`: the id must be typed again.
pub(crate) async fn delete(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<ConfirmForm>,
) -> Response {
    // The name, as the page asks (the id, as `delete-project --confirm`, works too).
    let typed = f.confirm.trim();
    let Some(p) = load(&state, &id).await else {
        return oops("No such project.");
    };
    if typed.is_empty() || (typed != p.name && typed != p.id) {
        return oops("Type the project's name exactly to delete it.");
    }
    let st = state.clone();
    let pid = id.clone();
    match tokio::task::spawn_blocking(move || crate::purge::purge_project(&st, &pid)).await {
        Ok(Ok(_)) => {
            crate::privacy::audit(&state, &headers, Some(&id), "project.delete", "");
            Redirect::to("/projects").into_response()
        }
        Ok(Err(e)) => oops(&e),
        Err(_) => oops("Try again."),
    }
}

#[derive(Deserialize)]
pub(crate) struct ExportQuery {
    date: String,
}

/// `GET /p/{id}/export?date=YYYY-MM-DD`: one day as an NDJSON download
/// (admins: the export holds every event property).
pub(crate) async fn export(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<ExportQuery>,
) -> Response {
    let Some(p) = load(&state, &id).await else {
        return oops("No such project.");
    };
    let mut r = crate::api::export_day(&state, &p.id, &q.date).await;
    if r.status().is_success()
        && let Ok(v) = axum::http::HeaderValue::from_str(&format!(
            "attachment; filename=\"{}-{}.ndjson\"",
            p.id, q.date
        ))
    {
        r.headers_mut()
            .insert(axum::http::header::CONTENT_DISPOSITION, v);
    }
    r
}
