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
        filters: last_days(auth::tz_for(&state, &headers), &who),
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
    let one = std::iter::once(who.as_str());
    let names = crate::identity::names_of(&state, &p.id, one).await;
    html_page(
        StatusCode::OK,
        openlens_ui::person(
            &info,
            openlens_ui::PersonPage {
                who: &who,
                name: names.get(&who).map(String::as_str),
                person: prof.person.as_ref(),
                roles: &prof.roles,
                replays: &prof.replays,
                events: &prof.events,
                plans: &prof.plans,
                story: prof.story.as_ref(),
                activity: prof.activity.as_ref(),
                mood: &prof.mood,
            },
            &tz,
            admin,
            q.action(),
        ),
    )
}

/// Days the page reads, today included.
const DAYS: i64 = 28;

/// Whole days that end today, so each one has its square: those of the
/// reader, or of UTC for an id made for one UTC day.
fn last_days(tz: String, who: &str) -> openlens_engine::Filters {
    let f = openlens_engine::Filters {
        tz,
        ..openlens_engine::Filters::default()
    };
    let f = openlens_engine::person_period::filters(f, who);
    let zone: chrono_tz::Tz = f.tz.parse().unwrap_or(chrono_tz::UTC);
    let to = chrono::Utc::now().with_timezone(&zone).date_naive();
    openlens_engine::Filters {
        window: openlens_engine::Window::Range {
            from: to - chrono::Duration::days(DAYS - 1),
            to,
        },
        ..f
    }
}
