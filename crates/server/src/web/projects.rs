//! The home address and the list of the projects.

use super::*;

pub(super) async fn home(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let meta = state.meta.clone();
    let viewer = auth::viewer(&state, &headers);
    // An App maintainer's sign-in lands on their Get started until their
    // agent called (#841).
    if viewer
        .as_ref()
        .is_some_and(|v| crate::maintainers::needs_agent(&state, v))
    {
        return Redirect::to("/setup").into_response();
    }
    let viewer_admin = viewer.as_ref().is_some_and(crate::setup::shown_to);
    let visible = tokio::task::spawn_blocking(move || meta.projects())
        .await
        .map(|r| {
            r.map(|ps| {
                ps.into_iter()
                    .filter(|p| viewer.as_ref().is_some_and(|v| v.can_see(&p.id)))
                    .collect::<Vec<_>>()
            })
        });
    match visible {
        Ok(Ok(ps)) if ps.len() > 1 => Redirect::to("/projects").into_response(),
        Ok(Ok(ps)) => match ps.first() {
            Some(p) => Redirect::to(&format!("/p/{}", p.id)).into_response(),
            // Before the first project, an admin of every project gets the
            // Get started card (#777); the others the plain message.
            None if viewer_admin => {
                let caller = viewer.as_ref().map(crate::setup::asked_by);
                match crate::setup::status(&state, &caller.unwrap_or_default()).await {
                    Some(s) => html(StatusCode::OK, openlens_ui::get_started_page(&s)),
                    None => html(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        openlens_ui::message("Oops", "The metadata store is unavailable."),
                    ),
                }
            }
            // #860 C: a maintainer or a viewer gets their *Get started*,
            // which says no project was shared with them yet.
            None => match auth::viewer(&state, &headers) {
                Some(v) => crate::maintainers::page(&state, &v).await,
                None => to_login(),
            },
        },
        _ => html(
            StatusCode::INTERNAL_SERVER_ERROR,
            openlens_ui::message("Oops", "The metadata store is unavailable."),
        ),
    }
}

pub(super) async fn projects_page(
    crate::access::Signed(viewer): crate::access::Signed,
    State(state): State<AppState>,
) -> Response {
    let meta = state.meta.clone();
    let Ok(Ok(ps)) = tokio::task::spawn_blocking(move || meta.projects()).await else {
        return html(
            StatusCode::INTERNAL_SERVER_ERROR,
            openlens_ui::message("Oops", "The metadata store is unavailable."),
        );
    };
    let mut list = Vec::new();
    for p in ps.into_iter().filter(|p| viewer.can_see(&p.id)) {
        let (recent_events, last_event) =
            openlens_engine::reads::recent_activity(&state.query, &p.id).await;
        let (meta, id) = (state.meta.clone(), p.id.clone());
        let app = tokio::task::spawn_blocking(move || {
            openlens_engine::commands::alerts::status(&meta, &id)
        })
        .await
        .ok();
        list.push(openlens_ui::ProjectSummary {
            recent_events,
            last_event,
            app_state: app.as_ref().map_or("unknown", |a| a.state),
            incidents: app.as_ref().map_or(0, |a| a.open.len()),
            id: p.id,
            name: p.name,
        });
    }
    list.sort_by_key(|p| std::cmp::Reverse(p.recent_events));
    let setup = crate::setup::pending_for(&state, Some(&viewer)).await;
    html(
        StatusCode::OK,
        openlens_ui::projects(&list, viewer.admin, viewer.can_wire(), setup.as_ref()),
    )
}
