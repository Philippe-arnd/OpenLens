//! The form of the *Install* tab: a new capture key.

use super::*;

/// When the project's deploy hook was made, in the zone `tz`, if it has one.
/// An error, also in the log, when that could not be read: that is not a
/// project without one.
pub(super) fn hook_since(
    state: &AppState,
    project: &str,
    tz: &str,
) -> openlens_meta::Result<Option<String>> {
    let zone = tz.parse::<chrono_tz::Tz>().unwrap_or(chrono_tz::UTC);
    let since = state
        .meta
        .deploy_hook_since(project)
        .inspect_err(|err| tracing::warn!(project, %err, "the deploy hook was not read"))?;
    let since = since.and_then(|t| chrono::DateTime::from_timestamp(t, 0));
    Ok(since.map(|t| t.with_timezone(&zone).format("%Y-%m-%d %H:%M").to_string()))
}

/// `POST /p/{id}/settings/rotate-key`, once `rotate` is typed in its
/// dialog (#681).
pub(crate) async fn rotate(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<ConfirmForm>,
) -> Response {
    if !openlens_ui::Confirm::Rotate.typed(&f.confirm) {
        return oops("Type rotate in the confirmation: the old key stops working at once.");
    }
    let meta = state.meta.clone();
    let pid = id.clone();
    match tokio::task::spawn_blocking(move || meta.rotate_project_key(&pid)).await {
        Ok(Ok(Some(_))) => {
            crate::privacy::audit(&state, &headers, Some(&id), "project.rotate_key", "");
            Redirect::to(&format!("/p/{id}/settings/install?done=rotated")).into_response()
        }
        _ => oops("No such project."),
    }
}
