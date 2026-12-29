//! Alert rules (#1139, D-201): the API over the engine's `rules.*`
//! commands. The scopes layer refuses a read token on every change; the
//! author is read from the credentials, never from the request. Every
//! change is written to the audit log besides the rule's own history.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use openlens_engine::commands::rules::{
    self as cmd, DeclineInput, DraftsInput, HistoryInput, ListInput, PauseInput, RemoveInput,
    ReplayInput, RestoreInput, SetInput,
};
use openlens_engine::commands::{Command, Error};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::AppState;

/// The longest `fields` of a replay, in bytes.
pub(crate) const MAX_FIELDS: usize = 4096;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{project}/alert-rules", get(api_list))
        .route(
            "/api/projects/{project}/alert-rules/{key}",
            put(api_set).delete(api_remove),
        )
        .route(
            "/api/projects/{project}/alert-rules/{key}/pause",
            post(api_pause),
        )
        .route(
            "/api/projects/{project}/alert-rules/{key}/restore",
            post(api_restore),
        )
        .route(
            "/api/projects/{project}/alert-rules/{key}/dismiss",
            post(api_dismiss),
        )
        .route(
            "/api/projects/{project}/alert-rule-history",
            get(api_history),
        )
        .route(
            "/api/projects/{project}/alert-rules-declined",
            put(api_decline),
        )
        .route("/api/projects/{project}/alert-rule-drafts", get(api_drafts))
        .route("/api/projects/{project}/alert-rule-replay", get(api_replay))
}

/// The audit entry of a change.
pub(crate) fn audit(
    state: &AppState,
    headers: &HeaderMap,
    project: &str,
    action: &str,
    detail: &str,
) {
    crate::privacy::audit(state, headers, Some(project), action, detail);
}

fn api_failed(e: Error) -> Response {
    let (status, m) = match e {
        Error::NotFound => (StatusCode::NOT_FOUND, "unknown project".to_owned()),
        Error::Invalid(m) => (StatusCode::UNPROCESSABLE_ENTITY, m),
        Error::Unavailable(m) => (StatusCode::BAD_REQUEST, m),
        Error::Storage(m) => (StatusCode::INTERNAL_SERVER_ERROR, m),
    };
    crate::apierr::json(status, m)
}

pub(crate) fn answer<T: serde::Serialize>(r: Result<T, Error>) -> Response {
    match r {
        Ok(v) => Json(v).into_response(),
        Err(e) => api_failed(e),
    }
}

async fn api_open(
    state: &AppState,
    headers: &HeaderMap,
    id: &str,
) -> Result<String, Box<Response>> {
    if let Some(r) = crate::api::guard(state, headers) {
        return Err(Box::new(r));
    }
    crate::api::known_project(state, id).await.map(|p| p.id)
}

/// `GET /api/projects/{id}/alert-rules`: `rules.list`.
async fn api_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let project = match api_open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let caller = crate::commands::caller(&state, &headers);
    answer(cmd::List::run(&state, &caller, ListInput { project }).await)
}

/// `PUT /api/projects/{id}/alert-rules/{key}`: `rules.set`, the fields
/// sent over the stored rule.
async fn api_set(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, key)): Path<(String, String)>,
    Json(mut fields): Json<Map<String, Value>>,
) -> Response {
    let project = match api_open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let reason = fields
        .remove("reason")
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    let input = SetInput {
        project: project.clone(),
        key,
        fields,
        reason,
        by: crate::findings::author(&state, &headers),
    };
    let caller = crate::commands::caller(&state, &headers);
    let r = cmd::Set::run(&state, &caller, input).await;
    if let Ok(v) = &r {
        let detail = format!("{} ({}): {}", v.key, v.state.as_str(), v.words);
        audit(&state, &headers, &project, "rules.set", &detail);
    }
    answer(r)
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct PauseBody {
    until: Option<String>,
    minutes: Option<u32>,
    reason: String,
}

/// `POST /api/projects/{id}/alert-rules/{key}/pause`: `rules.pause`.
async fn api_pause(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, key)): Path<(String, String)>,
    Json(b): Json<PauseBody>,
) -> Response {
    let project = match api_open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = PauseInput {
        project: project.clone(),
        key,
        until: b.until,
        minutes: b.minutes,
        reason: b.reason,
        by: crate::findings::author(&state, &headers),
    };
    let caller = crate::commands::caller(&state, &headers);
    let r = cmd::Pause::run(&state, &caller, input).await;
    if let Ok(v) = &r {
        audit(&state, &headers, &project, "rules.pause", &v.key);
    }
    answer(r)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ReasonQuery {
    reason: String,
}

/// `DELETE /api/projects/{id}/alert-rules/{key}`: `rules.remove`.
async fn api_remove(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, key)): Path<(String, String)>,
    Query(q): Query<ReasonQuery>,
) -> Response {
    let project = match api_open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = RemoveInput {
        project: project.clone(),
        key: key.clone(),
        reason: q.reason,
        by: crate::findings::author(&state, &headers),
    };
    let caller = crate::commands::caller(&state, &headers);
    match cmd::Remove::run(&state, &caller, input).await {
        Ok(()) => {
            audit(&state, &headers, &project, "rules.remove", &key);
            Json(json!({ "removed": key })).into_response()
        }
        Err(e) => api_failed(e),
    }
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RestoreBody {
    change: Option<i64>,
    reason: String,
}

/// `POST /api/projects/{id}/alert-rules/{key}/restore`: `rules.restore`.
async fn api_restore(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, key)): Path<(String, String)>,
    Json(b): Json<RestoreBody>,
) -> Response {
    let project = match api_open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = RestoreInput {
        project: project.clone(),
        key: key.clone(),
        change: b.change,
        reason: b.reason,
        by: crate::findings::author(&state, &headers),
    };
    let caller = crate::commands::caller(&state, &headers);
    let r = cmd::Restore::run(&state, &caller, input).await;
    if r.is_ok() {
        audit(&state, &headers, &project, "rules.restore", &key);
    }
    answer(r)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct KeyQuery {
    key: Option<String>,
}

/// `GET /api/projects/{id}/alert-rule-history`: `rules.history`.
async fn api_history(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<KeyQuery>,
) -> Response {
    let project = match api_open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = HistoryInput {
        project,
        key: q.key.filter(|k| !k.is_empty()),
    };
    let caller = crate::commands::caller(&state, &headers);
    match cmd::GetHistory::run(&state, &caller, input).await {
        Ok(v) => Json(json!({ "changes": v })).into_response(),
        Err(e) => api_failed(e),
    }
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct ReasonBody {
    reason: String,
}

/// `POST /api/projects/{id}/alert-rules/{key}/dismiss`: `rules.dismiss`.
async fn api_dismiss(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, key)): Path<(String, String)>,
    Json(b): Json<ReasonBody>,
) -> Response {
    let project = match api_open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = RemoveInput {
        project: project.clone(),
        key: key.clone(),
        reason: b.reason,
        by: crate::findings::author(&state, &headers),
    };
    let caller = crate::commands::caller(&state, &headers);
    let r = cmd::Dismiss::run(&state, &caller, input).await;
    if r.is_ok() {
        audit(&state, &headers, &project, "rules.dismiss", &key);
    }
    answer(r)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct DraftsQuery {
    dismissed: bool,
    tz: Option<String>,
}

/// `GET /api/projects/{id}/alert-rule-drafts`: `rules.drafts`.
async fn api_drafts(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<DraftsQuery>,
) -> Response {
    let project = match api_open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = DraftsInput {
        project,
        dismissed: q.dismissed,
        tz: q.tz,
    };
    let caller = crate::commands::caller(&state, &headers);
    answer(cmd::GetDrafts::run(&state, &caller, input).await)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ReplayQuery {
    key: Option<String>,
    fields: String,
    tz: Option<String>,
}

/// `GET /api/projects/{id}/alert-rule-replay`: `rules.replay`; `fields` is
/// a JSON object, as `PUT …/alert-rules/{key}` takes it.
async fn api_replay(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<ReplayQuery>,
) -> Response {
    let project = match api_open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let fields: Map<String, Value> = if q.fields.is_empty() {
        Map::new()
    } else if q.fields.len() > MAX_FIELDS {
        return api_failed(Error::Invalid(format!(
            "fields: at most {MAX_FIELDS} bytes"
        )));
    } else {
        match serde_json::from_str(&q.fields) {
            Ok(m) => m,
            Err(_) => return api_failed(Error::Invalid("fields: a JSON object".into())),
        }
    };
    let input = ReplayInput {
        project,
        key: q.key,
        fields,
        tz: q.tz,
    };
    let caller = crate::commands::caller(&state, &headers);
    answer(cmd::GetReplay::run(&state, &caller, input).await)
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct DeclineBody {
    reason: String,
    undo: bool,
}

/// `PUT /api/projects/{id}/alert-rules-declined`: `rules.decline`.
async fn api_decline(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<DeclineBody>,
) -> Response {
    let project = match api_open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = DeclineInput {
        project: project.clone(),
        undo: b.undo,
        reason: b.reason,
        by: crate::findings::author(&state, &headers),
    };
    let caller = crate::commands::caller(&state, &headers);
    match cmd::Decline::run(&state, &caller, input).await {
        Ok(v) => {
            let detail = if b.undo { "undone" } else { "" };
            audit(&state, &headers, &project, "rules.decline", detail);
            Json(json!({ "declined": v })).into_response()
        }
        Err(e) => api_failed(e),
    }
}
