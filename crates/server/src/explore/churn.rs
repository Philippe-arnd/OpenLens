//! The Churn page.

use super::*;

/// `GET /p/{id}/churn` (#247).
pub(crate) async fn churn(
    crate::access::Signed(viewer): crate::access::Signed,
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
    let map = crate::load_map(&state, &p.id).await;
    let input = cmd::ChurnInput {
        project: p.id.clone(),
        filters: Some(f.clone()),
        quiet: quiet_of(&raw),
    };
    let (b, c) = tokio::join!(
        filter_bar(&state, &p.id, &f, map.as_ref().map(|(m, _)| m)),
        cmd::churn_at_once(&state, input)
    );
    let c = c.map(|(report, start)| {
        if start {
            let map = map.as_ref().map(|(m, _)| m.clone());
            crate::churn_daily::start(&state, p.id.clone(), map, f.clone());
        }
        report
    });
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let churn_event = map.as_ref().and_then(|(m, _)| m.churn_event.clone());
    let extras = openlens_ui::ChurnExtras {
        admin: viewer.admin,
        exit: exit_answers(&state, &p.id, churn_event.as_deref(), viewer.admin).await,
        audiences: audiences(&state, &p.id).await,
        churn_event,
    };
    match (b, c) {
        (Ok(b), Ok(c)) => html_page(
            StatusCode::OK,
            openlens_ui::churn(&info, &b, &f, &c, &extras),
        ),
        (Err(e), _) => cant_show(&e.to_string()),
        (_, Err(e)) => cant_show(&e.to_string()),
    }
}

/// Answers of the surveys shown on the map's `churn_event` (an exit
/// survey, #269); none when they, or the surveys, could not be read. The free
/// answers come with them for an admin only (`texts`, D-116).
async fn exit_answers(
    state: &AppState,
    project: &str,
    churn_event: Option<&str>,
    texts: bool,
) -> Option<Vec<openlens_engine::surveys::SurveyResults>> {
    let Some(ev) = churn_event else {
        return Some(Vec::new());
    };
    let unread = |err: &String| {
        tracing::warn!(project, %err, "the answers of the exit survey could not be read");
    };
    let surveys = crate::surveys::read(state, project).await;
    let surveys = surveys.inspect_err(unread).ok()?;
    let keys: Vec<String> = surveys
        .iter()
        .filter(|s| s.trigger == ev)
        .map(|s| s.key.clone())
        .collect();
    if keys.is_empty() {
        return Some(Vec::new());
    }
    let mut answers = crate::surveys::results(state, project, &surveys, texts)
        .await
        .inspect_err(unread)
        .ok()?;
    answers.retain(|r| keys.contains(&r.key));
    // One that nobody answered is there all the same.
    for key in keys {
        if !answers.iter().any(|r| r.key == key) {
            answers.push(openlens_engine::surveys::SurveyResults {
                key,
                ..Default::default()
            });
        }
    }
    Some(answers)
}

/// Flags made from the quiet users (#269): how many of the treated and
/// of the held-out users were active in the last 7 days; none when that
/// could not be read.
async fn audiences(state: &AppState, project: &str) -> Option<Vec<openlens_ui::Audience>> {
    let input = cmd::FlagAudiencesInput {
        project: project.to_owned(),
        filters: None,
    };
    let read = cmd::FlagAudiences::run(state, &Caller::default(), input).await;
    let shown = block(project, "win-back flags", read)?
        .into_iter()
        .map(|a| openlens_ui::Audience {
            flag: a.flag,
            enabled: a.enabled,
            treated: a.treated,
            treated_active: a.treated_active,
            held: a.held,
            held_active: a.held_active,
        })
        .collect();
    Some(shown)
}
