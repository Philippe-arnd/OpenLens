//! The impact of a change over the API (#1089, D-247): `POST
//! /api/projects/{id}/impact` reads it (`releases.impact`), for the app's
//! CI on a pull request, and `PUT /api/projects/{id}/impact/{commit}`
//! records it against the commit that ships it (`releases.arm`). The scope
//! each needs is in [`crate::scopes`]: read, then write.

use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{post, put};
use axum::{Json, Router};
use openlens_engine::commands::impact::{Arm, ArmInput, GetImpact, ImpactInput};
use openlens_engine::commands::{Caller, Command, Error};
use serde::Serialize;

use crate::{AppState, auth};

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{project}/impact", post(read))
        .route("/api/projects/{project}/impact/{commit}", put(arm))
}

const BODY: &str = "send JSON: {paths: [\"src/a.rs\"], environment?}";

fn answer<T: Serialize>(r: Result<T, Error>) -> Response {
    match r {
        Ok(v) => Json(v).into_response(),
        Err(Error::NotFound) => crate::apierr::json(StatusCode::NOT_FOUND, "unknown project"),
        Err(Error::Invalid(m)) => crate::apierr::json(StatusCode::BAD_REQUEST, m),
        Err(e) => crate::apierr::json(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

/// `POST /api/projects/{id}/impact` (bearer, read): `releases.impact`.
async fn read(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Result<Json<ImpactInput>, JsonRejection>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let Ok(Json(mut input)) = body else {
        return crate::apierr::json(StatusCode::BAD_REQUEST, BODY);
    };
    input.project = id;
    let got = GetImpact::run(&state, &Caller::default(), input).await;
    let env = got.as_ref().ok().map(|i| i.environment.clone());
    let mut r = answer(got);
    if let Some(env) = env {
        r.extensions_mut()
            .insert(crate::population::Environment(env));
    }
    r
}

/// `PUT /api/projects/{id}/impact/{commit}` (bearer, write):
/// `releases.arm`.
async fn arm(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, commit)): Path<(String, String)>,
    body: Result<Json<ArmInput>, JsonRejection>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let Ok(Json(mut input)) = body else {
        return crate::apierr::json(StatusCode::BAD_REQUEST, BODY);
    };
    input.project = id;
    input.commit = commit;
    answer(Arm::run(&state, &Caller::default(), input).await)
}
