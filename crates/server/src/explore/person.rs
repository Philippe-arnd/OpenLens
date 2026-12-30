//! One person.

use super::*;

/// `GET /p/{id}/people/{distinct_id}` (`?confirm=forget`: the dialog that
/// forgets them; the POST still checks the typed id).
pub(crate) async fn person(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, who)): Path<(String, String)>,
    Query(q): Query<ConfirmQuery>,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let input = cmd::PersonInput {
        project: p.id.clone(),
        distinct_id: who.clone(),
        filters: openlens_engine::Filters {
            tz: auth::tz_for(&state, &headers),
            ..openlens_engine::Filters::default()
        },
        days: None,
    };
    // Their answers to the mood check are read for an admin only (#1120).
    let admin = auth::viewer(&state, &headers).is_some_and(|v| v.admin);
    let caller = Caller {
        detail: admin,
        ..Caller::default()
    };
    let mut prof = match cmd::GetPerson::run(&state, &caller, input).await {
        Ok(prof) => prof,
        Err(Error::NotFound) => return not_found("No such project."),
        Err(e) => return not_found(&e.to_string()),
    };
    // Their events link a replay only where a recording exists (#1040),
    // including one made while they were still anonymous.
    crate::replay::keep_recorded(&state, &p.id, &mut prof.events, |e| &mut e.session_id).await;
    let tz = auth::tz_for(&state, &headers);
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    html_page(
        StatusCode::OK,
        openlens_ui::person(
            &info,
            openlens_ui::PersonPage {
                who: &who,
                person: prof.person.as_ref(),
                roles: &prof.roles,
                replays: &prof.replays,
                events: &prof.events,
                plans: &prof.plans,
                story: prof.story.as_ref(),
                mood: &prof.mood,
            },
            &tz,
            admin,
            q.action(),
        ),
    )
}
