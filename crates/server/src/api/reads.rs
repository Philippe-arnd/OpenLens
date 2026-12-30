//! SQL, errors and their source maps, breakdowns and one person.

use super::*;

#[derive(Deserialize)]
pub(super) struct SqlBody {
    sql: String,
}

pub(super) async fn sql(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    Json(body): Json<SqlBody>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    let p = match known_project(&state, &project).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    // Free-form SQL is a cold query: one at a time, the next waits (#326, #677).
    match state.query.cold().sql(&p.id, &body.sql).await {
        Ok(res) => Json(res).into_response(),
        Err(e @ openlens_query::QueryError::Busy) => {
            let mut r = crate::apierr::with_code(StatusCode::SERVICE_UNAVAILABLE, "busy", &e);
            r.headers_mut().insert(
                axum::http::header::RETRY_AFTER,
                axum::http::HeaderValue::from_static("5"),
            );
            r
        }
        Err(e) => err(StatusCode::BAD_REQUEST, &e.to_string()),
    }
}

pub(super) async fn errors(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    axum::extract::Query(q): axum::extract::Query<ErrorsQuery>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    let p = match known_project(&state, &project).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let map = crate::load_map(&state, &p.id).await;
    let src = openlens_engine::source(map.as_ref().map(|(m, _)| m));
    let f = match q.board.filters("UTC") {
        Ok(f) => f,
        Err(e) => return err(StatusCode::BAD_REQUEST, &e.to_string()),
    };
    let report = openlens_engine::errors_report(&state.query, &p.id, &src, &f, q.origin()).await;
    match report.and_then(|r| Ok((r.period, r.groups, r.failed?))) {
        Ok((period, g, failed)) => {
            let g = crate::web::with_replays(&state, &p.id, g).await;
            let original = crate::resolve_frames(&state, &p.id, &g).await;
            let groups: Vec<Value> = g
                .iter()
                .zip(original)
                .map(|(g, o)| {
                    let mut v = json!(g);
                    v["original"] = json!(o);
                    v
                })
                .collect();
            // The browser's failed requests, the interrupted ones apart (#971).
            Json(json!({ "period": period, "groups": groups, "failed_requests": failed }))
                .into_response()
        }
        Err(e) => err(StatusCode::BAD_REQUEST, &e.to_string()),
    }
}

#[derive(Deserialize)]
pub(super) struct BreakdownQuery {
    by: String,
    #[serde(flatten)]
    filters: FilterQuery,
}

/// `GET /api/projects/{id}/breakdown?by=role|account|plan|page|feature`.
pub(super) async fn breakdown(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    axum::extract::Query(q): axum::extract::Query<BreakdownQuery>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    let p = match known_project(&state, &project).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    use openlens_engine::commands::{Caller, Command, explore};
    let input = explore::BreakdownInput {
        project: p.id.clone(),
        filters: q.filters.filters("UTC"),
        by: q.by.clone(),
    };
    match explore::Breakdown::run(&state, &Caller::default(), input).await {
        Ok(rows) => Json(explore::breakdown_report(&q.by, &rows)).into_response(),
        Err(e) => err(StatusCode::BAD_REQUEST, &e.to_string()),
    }
}

/// `PUT /api/projects/{id}/sourcemaps/{release}/{bundle}`: the source map of
/// one minified file (`bundle` is its file name, e.g. `app.3f9a.js`).
pub(super) async fn put_sourcemap(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, release, bundle)): Path<(String, String, String)>,
    body: String,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    let p = match known_project(&state, &project).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let root = state.data_dir.clone();
    let release = crate::map_release(&release);
    let res = tokio::task::spawn_blocking(move || {
        openlens_errors::store(&root, &p.id, &release, &bundle, &body)
    })
    .await;
    match res {
        Ok(Ok(())) => Json(json!({ "stored": true })).into_response(),
        Ok(Err(openlens_errors::Error::Io(e))) => {
            tracing::error!(%e, "cannot store source map");
            err(
                StatusCode::SERVICE_UNAVAILABLE,
                "cannot store the source map right now",
            )
        }
        Ok(Err(e)) => err(StatusCode::BAD_REQUEST, &e.to_string()),
        Err(_) => err(StatusCode::INTERNAL_SERVER_ERROR, "storage task failed"),
    }
}

/// `GET /api/projects/{id}/people/{distinct_id}`: one user's timeline: who
/// they are, their role changes, their latest events and recorded sessions.
pub(super) async fn person(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, distinct_id)): Path<(String, String)>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    let p = match known_project(&state, &project).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    // `explore.person` (#525); an unknown id is the same 404 as before.
    use openlens_engine::commands::{Caller, Command, Error, explore};
    let input = explore::PersonInput {
        project: p.id.clone(),
        distinct_id: distinct_id.clone(),
    };
    // No caller here may read a person's answers (#1120): `mood` is empty.
    let explore::Profile {
        person,
        roles,
        plans,
        replays,
        events,
        story,
        ..
    } = match explore::GetPerson::run(&state, &Caller::default(), input).await {
        Ok(prof) => prof,
        Err(Error::Invalid(_)) => {
            return err(StatusCode::NOT_FOUND, "no such person in the last 90 days");
        }
        Err(e) => return err(StatusCode::BAD_REQUEST, &e.to_string()),
    };
    Json(json!({
        "distinct_id": distinct_id,
        "person": person.map(|p| json!({
            "role": p.role, "account": p.account, "plan": p.plan,
            "first_seen": p.first_seen, "last_seen": p.last_seen, "signed_up": p.signed_up,
        })),
        "role_history": roles.iter().map(|(r, since)| json!({ "role": r, "since": since })).collect::<Vec<_>>(),
        "plan_history": plans.iter().map(|(pl, since)| json!({ "plan": pl, "since": since })).collect::<Vec<_>>(),
        "recordings": replays.iter().map(|r| json!({
            "session_id": r.session_id, "started": r.started, "chunks": r.chunks,
            "dashboard": format!("/p/{}/replays/{}", p.id, r.session_id),
        })).collect::<Vec<_>>(),
        "events": events,
        "story": story,
    }))
    .into_response()
}
