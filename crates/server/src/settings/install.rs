//! The *Install* tab: its wiring check, and the form for a new capture key.

use openlens_engine::commands::setup::GetArrivals;

use super::*;

/// The wiring check: what arrived in the last 24 hours, as (label, count,
/// what to do when it is 0). None when it could not be read: that is not
/// an app that sends nothing.
pub(super) async fn checks(
    state: &AppState,
    project: &str,
) -> Option<Vec<(&'static str, i64, &'static str)>> {
    let a = match GetArrivals::run(state, &Caller::default(), project_input(project)).await {
        Ok(a) => a,
        Err(e) => {
            tracing::warn!(project, ?e, "wiring check not read");
            return None;
        }
    };
    let mut checks = vec![(
        "Events",
        a.events.count,
        "add the script tag or an SDK to the app",
    )];
    // Nobody is named on purpose there (#1236, D-332): a 0 is no gap.
    let anonymous = a.anonymous.count > 0;
    if anonymous {
        checks.push((
            "Events of people signed in, measured anonymously",
            a.anonymous.count,
            "",
        ));
    }
    let people = [
        (
            "Logins (identify)",
            a.logins.count,
            "call identify(id, { role }) after sign-in",
        ),
        (
            "Events with a role",
            a.with_role.count,
            "pass the user's role to identify",
        ),
    ];
    checks.extend(people.into_iter().filter(|(_, n, _)| !anonymous || *n > 0));
    checks.push((
        "Releases",
        a.releases.count,
        "set data-release (or release) to the app's version",
    ));
    Some(checks)
}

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
