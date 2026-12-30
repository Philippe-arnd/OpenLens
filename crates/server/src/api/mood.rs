//! The mood check over the REST API (#1083, D-177): whether it is on, and
//! turning it on or off.

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use openlens_engine::commands::{Caller, Command, mood};
use serde::Deserialize;
use serde_json::json;

use super::actions::{answer, failed, open};
use crate::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/projects/{project}/mood",
        get(mood_state).put(mood_set),
    )
}

/// `GET /api/projects/{id}/mood`: `mood.get` (#1083, D-177), whether
/// the mood check is on and how it asks.
async fn mood_state(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = mood::GetInput { project: p.id };
    answer(mood::Get::run(&state, &Caller::default(), input).await)
}

/// The body of `PUT /api/projects/{id}/mood`.
#[derive(Deserialize)]
struct MoodBody {
    on: bool,
}

/// `PUT /api/projects/{id}/mood` (admin scope): `mood.set` (#1083,
/// D-177). It changes what the app's users see: an agent files it with
/// `request_approval` instead, and a person approves it.
async fn mood_set(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<MoodBody>,
) -> Response {
    let p = match open(&state, &headers, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let input = mood::SetInput {
        project: p.id.clone(),
        on: b.on,
    };
    match mood::Set::run(&state, &Caller::default(), input).await {
        Ok(on) => {
            let d = if on { "on" } else { "off" };
            crate::privacy::audit(&state, &headers, Some(&p.id), "mood.set", d);
            Json(json!({ "on": on })).into_response()
        }
        Err(e) => failed(e),
    }
}
