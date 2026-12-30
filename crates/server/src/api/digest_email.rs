//! The weekly digest by email, for the caller alone (#1446, D-436).

use axum::Router;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::put;
use openlens_engine::commands::Command;
use openlens_engine::commands::digest::{EmailInput, Subscribe, Unsubscribe};

use super::actions::{answer, open};
use crate::AppState;

pub(super) fn routes() -> Router<AppState> {
    Router::new().route(
        "/api/projects/{project}/digest/email",
        put(subscribe).delete(unsubscribe),
    )
}

/// `PUT /api/projects/{id}/digest/email`: `digest.subscribe`.
async fn subscribe(state: State<AppState>, headers: HeaderMap, id: Path<String>) -> Response {
    choose::<Subscribe>(&state, &headers, &id).await
}

/// `DELETE /api/projects/{id}/digest/email`: `digest.unsubscribe`.
async fn unsubscribe(state: State<AppState>, headers: HeaderMap, id: Path<String>) -> Response {
    choose::<Unsubscribe>(&state, &headers, &id).await
}

async fn choose<C: Command<Input = EmailInput>>(
    state: &AppState,
    headers: &HeaderMap,
    id: &str,
) -> Response {
    let p = match open(state, headers, id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let caller = crate::commands::caller(state, headers);
    let input = EmailInput {
        project: p.id.clone(),
    };
    let done = C::run(state, &caller, input).await;
    if done.is_ok() {
        crate::privacy::audit(state, headers, Some(&p.id), C::NAME, crate::digest::OWN);
    }
    answer(done)
}
