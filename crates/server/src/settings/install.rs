//! The *Install* tab: its wiring check, and the form for a new capture key.

use super::*;

/// The wiring check: what arrived in the last 24 hours, as (label, count,
/// what to do when it is 0).
pub(super) async fn checks(
    state: &AppState,
    project: &str,
) -> Vec<(&'static str, i64, &'static str)> {
    let counts = openlens_engine::reads::day_counts(&state.query, project).await;
    let mut checks = vec![(
        "Events",
        counts.events,
        "add the script tag or an SDK to the app",
    )];
    // Nobody is named on purpose there (#1236, D-332): a 0 is no gap.
    let anonymous = counts.anonymous > 0;
    if anonymous {
        checks.push((
            "Events of people signed in, measured anonymously",
            counts.anonymous,
            "",
        ));
    }
    let people = [
        (
            "Logins (identify)",
            counts.identified,
            "call identify(id, { role }) after sign-in",
        ),
        (
            "Events with a role",
            counts.with_role,
            "pass the user's role to identify",
        ),
    ];
    checks.extend(people.into_iter().filter(|(_, n, _)| !anonymous || *n > 0));
    checks.push((
        "Releases",
        counts.releases,
        "set data-release (or release) to the app's version",
    ));
    checks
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
