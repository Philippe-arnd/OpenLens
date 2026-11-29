//! Approval requests (#804, D-130): the REST routes an agent files and
//! lists them with (D-020), the Approve and Decline forms of *Setup
//! progress*, and the server's part of running an approved environment
//! change (the rules' cache and the re-labelling of stored events). The
//! allow-list, the checks, the bounds and the storage live in
//! `openlens_engine::commands::approvals`.
//!
//! Filing is a `write` token's (the scope's default for a POST); listing
//! a `read` token's. Deciding is a person's: a dashboard form for an
//! admin of every project, never an API route. Every filing, approval
//! and decline is written to the audit log: a decision as the person,
//! with the requesting token in the detail.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use openlens_engine::commands::approvals::{
    self as cmd, DecideInput, Decision, EnvChange, ListInput, RequestInput,
};
use openlens_engine::commands::{Command, Error};
use openlens_engine::environments as envs;
use serde::Deserialize;

use crate::AppState;
use crate::web::html_page;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/projects/{project}/approvals",
            get(api_list).post(api_request),
        )
        .route(
            "/p/{project}/setup/approvals/{request}/approve",
            post(approve),
        )
        .route(
            "/p/{project}/setup/approvals/{request}/decline",
            post(decline),
        )
}

/// A command's error as an API answer.
fn failed(e: Error) -> Response {
    let status = match e {
        Error::NotFound => StatusCode::NOT_FOUND,
        Error::Invalid(_) => StatusCode::UNPROCESSABLE_ENTITY,
        Error::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
        Error::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    crate::apierr::json(status, e)
}

/// The requester as a request keeps it: the token's label and id, never
/// its owner's address (agents list the requests).
fn requester(state: &AppState, headers: &HeaderMap) -> String {
    let Some(id) = crate::scopes::token_id(state, headers) else {
        return crate::privacy::actor(state, headers);
    };
    let label = state
        .meta
        .api_tokens()
        .ok()
        .and_then(|all| all.into_iter().find(|t| t.id == id))
        .map(|t| t.label);
    match label {
        Some(l) => format!("api token \"{l}\" ({id})"),
        None => format!("api token ({id})"),
    }
}

/// `GET /api/projects/{id}/approvals`: `approvals.list`, the pending
/// requests, oldest first.
async fn api_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
) -> Response {
    if let Some(r) = crate::api::guard(&state, &headers) {
        return r;
    }
    let caller = crate::commands::caller(&state, &headers);
    match cmd::List::run(&state, &caller, ListInput { project }).await {
        Ok(mut out) => {
            out.approve_at = format!("{}{}", crate::public_url(&headers), out.approve_at);
            Json(out).into_response()
        }
        Err(e) => failed(e),
    }
}

/// The body of `POST /api/projects/{id}/approvals`.
#[derive(Debug, Deserialize)]
struct RequestBody {
    command: String,
    #[serde(default)]
    input: serde_json::Value,
    #[serde(default)]
    why: String,
}

/// `POST /api/projects/{id}/approvals` with `{"command", "input",
/// "why"}`: `approvals.request`, audited as `approval.request`.
async fn api_request(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    Json(body): Json<RequestBody>,
) -> Response {
    if let Some(r) = crate::api::guard(&state, &headers) {
        return r;
    }
    let caller = crate::commands::caller(&state, &headers);
    let input = RequestInput {
        project: project.clone(),
        command: body.command,
        input: body.input,
        why: body.why,
        requested_by: requester(&state, &headers),
    };
    match cmd::File::run(&state, &caller, input).await {
        Ok(mut filed) => {
            let detail = format!("{}: {}", filed.request.command, filed.request.description);
            crate::privacy::audit(
                &state,
                &headers,
                Some(&project),
                "approval.request",
                &detail,
            );
            filed.approve_at = format!("{}{}", crate::public_url(&headers), filed.approve_at);
            Json(filed).into_response()
        }
        Err(e) => failed(e),
    }
}

/// A person's decision, from a *Setup progress* form.
async fn decide(
    state: &AppState,
    headers: &HeaderMap,
    project: String,
    id: String,
    decision: Decision,
) -> Response {
    let caller = crate::commands::caller(state, headers);
    let input = DecideInput {
        project: project.clone(),
        id,
        decision,
        by: crate::privacy::actor(state, headers),
    };
    let (action, done, refused) = match decision {
        Decision::Approve => ("approval.approve", "approved", "Can't approve it"),
        Decision::Decline => ("approval.decline", "declined", "Can't decline it"),
    };
    match cmd::Decide::run(state, &caller, input).await {
        Ok(d) => {
            let detail = format!(
                "{}: {} Requested by {}. {}",
                d.request.command, d.request.description, d.request.requested_by, d.outcome
            );
            crate::privacy::audit(state, headers, Some(&project), action, &detail);
            Redirect::to(&format!(
                "/p/{}/setup?done={done}",
                openlens_ui::url_enc(&project)
            ))
            .into_response()
        }
        Err(Error::NotFound) => html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        ),
        Err(e) => html_page(
            StatusCode::BAD_REQUEST,
            openlens_ui::message(refused, &e.to_string()),
        ),
    }
}

/// `POST /p/{id}/setup/approvals/{request}/approve`: run the request's
/// command as the person, after its input is checked again.
async fn approve(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, request)): Path<(String, String)>,
) -> Response {
    decide(&state, &headers, project, request, Decision::Approve).await
}

/// `POST /p/{id}/setup/approvals/{request}/decline`: drop the request;
/// nothing changes.
async fn decline(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, request)): Path<(String, String)>,
) -> Response {
    decide(&state, &headers, project, request, Decision::Decline).await
}

/// Apply an approved environment change (the host's part of
/// `approvals.decide`): a host rule and the re-labelling of its past
/// events (#802), or the host allow-list (#485), as the *Environments*
/// page applies them.
pub(crate) async fn apply_environments(
    state: &AppState,
    project: &str,
    change: &EnvChange,
) -> Result<String, Error> {
    match change {
        EnvChange::Rule { host, env, relabel } => {
            let c = crate::environments::RuleChange {
                environment_rule: Some(envs::Rule {
                    host: host.clone(),
                    env: env.clone(),
                }),
                relabel: Some(*relabel),
                ..Default::default()
            };
            let (st, pid) = (state.clone(), project.to_owned());
            let done = tokio::task::spawn_blocking(move || {
                crate::environments::change_and_relabel(&st, &pid, &c)
            })
            .await
            .map_err(|_| Error::Storage("the rule could not be saved".into()))?;
            match done {
                Ok((_, Some(Ok(r)))) => Ok(format!(
                    "{host} is now {env}; {} events of the last {} days were moved.",
                    r.events, r.days
                )),
                Ok((_, Some(Err(e)))) => Ok(format!(
                    "{host} is now {env}, but its past events could not be moved: {e}"
                )),
                Ok((_, None)) => Ok(format!("{host} is now {env}.")),
                Err((_, msg)) => Err(Error::Invalid(msg)),
            }
        }
        EnvChange::Allow { hosts } => {
            match crate::allowlist::preview_and_save(state, project, hosts, true).await {
                Ok((p, _)) if p.hosts.is_empty() => Ok("The host allow-list is off.".into()),
                Ok((p, _)) => Ok(format!("Only {} may send events now.", p.hosts.join(", "))),
                Err((_, msg)) => Err(Error::Invalid(msg)),
            }
        }
    }
}
