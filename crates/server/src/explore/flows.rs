//! Feature flow, as a page and as JSON.

use super::*;

/// `from=<feature>` and `to=success`, as before the period; beside a period
/// of `from=` and `to=` days, `after=<feature>` and `only=success` say it.
#[derive(Deserialize)]
struct FlowParams {
    #[serde(flatten)]
    board: crate::board_query::BoardQuery,
    after: Option<String>,
    only: Option<String>,
}

/// The query of a flow: its period and filters, the feature it starts at and
/// its end.
struct Asked {
    board: crate::board_query::BoardQuery,
    from: Option<String>,
    to: Option<String>,
}

impl Asked {
    fn read(raw: Option<String>) -> Option<Self> {
        let mut q = serde_urlencoded::from_str::<FlowParams>(&raw.unwrap_or_default()).ok()?;
        let (from, to) = q.board.take_ends();
        Some(Self {
            board: q.board,
            from: q.after.or(from),
            to: q.only.or(to),
        })
    }

    fn input(&self, project: &str, f: &openlens_engine::Filters) -> cmd::FlowsInput {
        cmd::FlowsInput {
            project: project.to_owned(),
            filters: f.clone(),
            from: self.from.clone(),
            to: self.to.clone(),
            flow_only: false,
        }
    }
}

/// `GET /p/{id}/flows[?from=<feature>|to=success]` (#224).
pub(crate) async fn flows(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let Some(q) = Asked::read(raw) else {
        return not_found("Unreadable filters.");
    };
    // The page keeps its last 30 days: it has no period to choose yet.
    let f = q.board.f.filters(&auth::tz_for(&state, &headers));
    let fq = cmd::flow_query(q.from.as_deref(), q.to.as_deref());
    // The view asked for, as the page keeps it.
    let view: Vec<(&str, &str)> = fq
        .from
        .as_deref()
        .map(|k| ("from", k))
        .into_iter()
        .chain(fq.to_success.then_some(("to", "success")))
        .collect();
    let bar = bar_of(&f, "/flows", &view);
    let shell = waiting(&p, "Feature flow", "Computing the flow…", &bar);
    let input = cmd::FlowsInput {
        // The page does not show it.
        flow_only: true,
        ..q.input(&p.id, &f)
    };
    // Streamed when slow (#686, D-073).
    crate::streamed::page(shell, async move {
        let map = crate::load_map(&state, &p.id).await;
        let m = map.as_ref().map(|(m, v)| (m, *v));
        let caller = Caller::default();
        // The paths of the *Paths to success* view, under its flow: one that
        // cannot be read leaves the flow on the page (#1198).
        let paths = async {
            if !fq.to_success {
                return None;
            }
            let paths = openlens_engine::paths_to_success(&state.query, &p.id, &f, m).await;
            block(&p.id, "paths to success", paths)
        };
        let (b, flow, paths) = tokio::join!(
            filter_bar(&state, &p.id, &f, m.map(|(m, _)| m)),
            cmd::Flows::run(&state, &caller, input),
            paths
        );
        let features: Vec<(String, String)> = map
            .as_ref()
            .map(|(m, _)| {
                m.features
                    .iter()
                    .map(|x| (x.key.clone(), x.name.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let info = openlens_ui::ProjectInfo {
            id: &p.id,
            name: &p.name,
            key: &p.api_key,
        };
        match (b, flow) {
            (Ok(b), Ok(flow)) => html_page(
                StatusCode::OK,
                openlens_ui::flows(&info, &b, &f, &flow.flow, &features, &fq, paths.as_deref()),
            ),
            (Err(e), _) => cant_show(&e.to_string()),
            (_, Err(e)) => cant_show(&e.to_string()),
        }
    })
    .await
}

/// `GET /api/projects/{id}/flows[?from=&to=success]` (bearer): the
/// flow as JSON over the period of the board, for the CLI and agents, with
/// the way to a first success (#1440).
pub(crate) async fn api_flows(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let Some(p) = project(&state, &id).await else {
        return crate::apierr::json(StatusCode::NOT_FOUND, "unknown project");
    };
    let Some(q) = Asked::read(raw) else {
        return crate::apierr::json(StatusCode::BAD_REQUEST, "bad query");
    };
    let f = match q.board.filters("UTC") {
        Ok(f) => f,
        Err(e) => return crate::apierr::json(StatusCode::BAD_REQUEST, e.to_string()),
    };
    match cmd::Flows::run(&state, &Caller::default(), q.input(&p.id, &f)).await {
        Ok(flow) => axum::Json(flow).into_response(),
        Err(Error::NotFound) => crate::apierr::json(StatusCode::NOT_FOUND, "unknown project"),
        Err(e) => crate::apierr::json(StatusCode::BAD_REQUEST, e.to_string()),
    }
}
