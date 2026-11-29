//! Scoped API tokens: list, create (shown once), assign an owner, revoke.
//! Each route runs its engine command (#807, D-127); this is the HTTP
//! glue and the audit entry.

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use openlens_engine::commands::tokens::{
    Assign, AssignInput, Create, CreateInput, List, ListInput, Revoke, RevokeInput,
};
use openlens_engine::commands::{Caller, Command, Error};
use serde::Deserialize;

use super::{err, guard};
use crate::AppState;

/// The caller of a token route: the guard let only the admin token or an
/// `admin` API token through (`/api/tokens` needs `admin`, `scopes.rs`).
fn admin_caller(state: &AppState, headers: &HeaderMap) -> Caller {
    Caller {
        admin: true,
        ..crate::commands::caller(state, headers)
    }
}

fn failed(e: &Error) -> Response {
    match e {
        Error::Invalid(m) => err(StatusCode::BAD_REQUEST, m),
        Error::NotFound => err(StatusCode::NOT_FOUND, "no such token"),
        e => err(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    }
}

/// `GET /api/tokens` (`?owner=`: a member's id or email, `owner`, or
/// `none`): the API tokens (never their values), with their owners.
pub(super) async fn list_tokens(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ListInput>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    match List::run(&state, &admin_caller(&state, &headers), q).await {
        Ok(list) => Json(list).into_response(),
        Err(e) => failed(&e),
    }
}

/// `POST /api/tokens` `{scope, projects?, label, owner?}`: the token is
/// shown once. Its owner defaults to the caller.
pub(super) async fn create_token(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<CreateInput>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    match Create::run(&state, &admin_caller(&state, &headers), body).await {
        Ok(made) => {
            crate::privacy::audit(
                &state,
                &headers,
                None,
                "token.create",
                &format!(
                    "{} {} for {}",
                    made.info.id,
                    made.info.scope,
                    made.info.owner.as_deref().unwrap_or("?")
                ),
            );
            Json(made).into_response()
        }
        Err(e) => failed(&e),
    }
}

#[derive(Deserialize)]
pub(super) struct OwnerBody {
    owner: String,
}

/// `PUT /api/tokens/{id}/owner` `{owner}`: give the token to a team
/// member, within their rights.
pub(super) async fn assign_token(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<OwnerBody>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    let input = AssignInput {
        id,
        owner: body.owner,
    };
    match Assign::run(&state, &admin_caller(&state, &headers), input).await {
        Ok(t) => {
            crate::privacy::audit(
                &state,
                &headers,
                None,
                "token.assign",
                &format!("{} to {}", t.id, t.owner.as_deref().unwrap_or("?")),
            );
            Json(t).into_response()
        }
        Err(e) => failed(&e),
    }
}

/// `DELETE /api/tokens/{id}`.
pub(super) async fn revoke_token(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Some(r) = guard(&state, &headers) {
        return r;
    }
    match Revoke::run(&state, &admin_caller(&state, &headers), RevokeInput { id }).await {
        Ok(done) => {
            crate::privacy::audit(&state, &headers, None, "token.revoke", &done.revoked);
            Json(done).into_response()
        }
        Err(e) => failed(&e),
    }
}
