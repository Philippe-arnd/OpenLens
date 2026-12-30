//! The Errors page.

use super::*;

pub(super) async fn errors_page(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<crate::api::ErrorsQuery>,
) -> Response {
    let Some(p) = project(&state, id).await else {
        return html(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let f = match q.board.filters(&auth::tz_for(&state, &headers)) {
        Ok(f) => f,
        Err(e) => {
            return html(
                StatusCode::BAD_REQUEST,
                openlens_ui::message("Can't show that", &e.to_string()),
            );
        }
    };
    let origin = q.origin();
    let own = [("origin", origin.as_str())];
    let page: &[(&str, &str)] = if origin == openlens_engine::Origin::All {
        &[]
    } else {
        &own
    };
    let shell = openlens_ui::waiting_shell(
        "Errors",
        &openlens_ui::ProjectInfo {
            id: &p.id,
            name: &p.name,
            key: &p.api_key,
        },
        "Computing the errors…",
        None,
        &openlens_ui::ShellFilters {
            filters: &f,
            path: "/errors",
            page,
            with_period: true,
        },
    );
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, errors_content(state, p, f, origin)).await
}

/// The Errors page of `p`, computed now.
async fn errors_content(
    state: AppState,
    p: openlens_meta::Project,
    f: openlens_engine::Filters,
    origin: openlens_engine::Origin,
) -> Response {
    use openlens_engine::commands::{Command, dependencies, errors, routes};
    let map = crate::load_map(&state, &p.id).await;
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let errors_in = errors::ListInput {
        project: p.id.clone(),
        filters: f.clone(),
        origin: Some(origin.as_str().to_owned()),
        sort: Some("sessions".to_owned()),
    };
    let routes_in = routes::ListInput {
        project: p.id.clone(),
        environment: Some(f.environment.clone()),
        days: None,
    };
    let deps_in = dependencies::ListInput {
        project: p.id.clone(),
        environment: Some(f.environment.clone()),
        days: None,
    };
    let caller = openlens_engine::commands::Caller::default();
    let (b, list, routes, deps) = tokio::join!(
        openlens_engine::filter_options(&state.query, &p.id, &f, map.as_ref().map(|(m, _)| m)),
        errors::parts(&state, errors_in),
        routes::List::run(&state, &caller, routes_in),
        dependencies::List::run(&state, &caller, deps_in)
    );
    let (mut b, mut list) = match (b, list) {
        (Ok(b), Ok(list)) => (b, list),
        (Err(e), _) => return cant_show(&e.to_string()),
        (_, Err(e)) => return cant_show(&e.to_string()),
    };
    for place in list.groups.iter_mut().flat_map(|g| &mut g.group.places) {
        place.0 = feature_name(map.as_ref().map(|(m, _)| m), &place.0);
    }
    b.window = Some(list.period.window());
    crate::environments::offer(&state, &p.id, &mut b, &f.environment).await;
    let goal = goal_of(&state, &p.id, &list);
    // The errors still show without what is beside them, and the page says it.
    let mut unread = Vec::new();
    for (what, err) in [
        (
            "server routes",
            routes.as_ref().err().map(ToString::to_string),
        ),
        ("dependencies", deps.as_ref().err().map(ToString::to_string)),
        ("the goal", goal.as_ref().err().map(ToString::to_string)),
    ] {
        if let Some(err) = err {
            tracing::warn!(project = %p.id, %err, "{what} not read");
            unread.push(what);
        }
    }
    html(
        StatusCode::OK,
        openlens_ui::errors(
            &info,
            &b,
            &f,
            &openlens_ui::ErrorsView {
                list: &list,
                goal: goal.ok().flatten().as_ref(),
                releases: &b.newest_releases,
                routes: routes.ok().as_ref(),
                dependencies: deps.ok().as_ref(),
                unread: &unread,
            },
        ),
    )
}

/// The goal on the sessions with errors, against the period of `list`.
fn goal_of(
    state: &AppState,
    project: &str,
    list: &openlens_engine::errors::list::ErrorList,
) -> Result<Option<openlens_engine::goals::GoalStanding>, openlens_engine::commands::Error> {
    let period = list.sessions.as_ref().map(|s| &s.period);
    let Some((rate, range)) = period.and_then(|s| Some((s.error_rate?, s.error_range))) else {
        return Ok(None);
    };
    openlens_engine::commands::goals::against(
        &state.meta,
        project,
        "error_rate",
        (rate, range),
        chrono::Utc::now().date_naive(),
    )
}

fn cant_show(why: &str) -> Response {
    html(
        StatusCode::BAD_REQUEST,
        openlens_ui::message("Can't show that", why),
    )
}
