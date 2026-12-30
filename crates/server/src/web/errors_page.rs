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
    let map = crate::load_map(&state, &p.id).await;
    let src = openlens_engine::source(map.as_ref().map(|(m, _)| m));
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let routes_in = openlens_engine::commands::routes::ListInput {
        project: p.id.clone(),
        environment: Some(f.environment.clone()),
        days: None,
    };
    let deps_in = openlens_engine::commands::dependencies::ListInput {
        project: p.id.clone(),
        environment: Some(f.environment.clone()),
        days: None,
    };
    let caller = openlens_engine::commands::Caller::default();
    let (b, report, routes, deps) = tokio::join!(
        openlens_engine::filter_options(&state.query, &p.id, &f, map.as_ref().map(|(m, _)| m)),
        openlens_engine::errors_report(&state.query, &p.id, &src, &f, origin),
        <openlens_engine::commands::routes::List as openlens_engine::commands::Command>::run(
            &state, &caller, routes_in
        ),
        <openlens_engine::commands::dependencies::List as openlens_engine::commands::Command>::run(
            &state, &caller, deps_in
        )
    );
    // The errors still show without what is beside them, and the page says it.
    let mut unread = Vec::new();
    for (what, err) in [
        (
            "failed requests",
            report
                .as_ref()
                .ok()
                .and_then(|r| r.failed.as_ref().err())
                .map(ToString::to_string),
        ),
        (
            "server routes",
            routes.as_ref().err().map(ToString::to_string),
        ),
        ("dependencies", deps.as_ref().err().map(ToString::to_string)),
    ] {
        if let Some(err) = err {
            tracing::warn!(project = %p.id, %err, "{what} not read");
            unread.push(what);
        }
    }
    match (b, report) {
        (Ok(mut b), Ok(report)) => {
            let (period, mut g, failed) = (report.period, report.groups, report.failed);
            b.window = Some(period.window());
            crate::environments::offer(&state, &p.id, &mut b, &f.environment).await;
            crate::replay::mark_groups(&state, &p.id, &mut g).await;
            let original = crate::resolve_frames(&state, &p.id, &g).await;
            html(
                StatusCode::OK,
                openlens_ui::errors(
                    &info,
                    &b,
                    &g,
                    &original,
                    &f,
                    origin,
                    openlens_ui::ErrorsBackend {
                        period: &period,
                        routes: routes.ok().as_ref(),
                        dependencies: deps.ok().as_ref(),
                        failed: failed.ok().as_ref(),
                        unread: &unread,
                    },
                ),
            )
        }
        (Err(e), _) | (_, Err(e)) => html(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Can't show that", &e.to_string()),
        ),
    }
}

/// `groups` with their linked browser sessions marked when a recording of
/// them exists (#624), checked off the async threads.
pub(crate) async fn with_replays(
    state: &AppState,
    project: &str,
    groups: Vec<openlens_engine::ErrorGroup>,
) -> Vec<openlens_engine::ErrorGroup> {
    if groups.iter().all(|g| g.linked.is_empty()) {
        return groups;
    }
    let root = state.data_dir.clone();
    let project = project.to_owned();
    let kept = groups.clone();
    tokio::task::spawn_blocking(move || {
        let mut groups = groups;
        openlens_engine::mark_replays(&root, &project, &mut groups);
        groups
    })
    .await
    .unwrap_or(kept)
}
