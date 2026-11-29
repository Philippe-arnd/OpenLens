//! *Get started* (#777): the engine's `setup.status` as the card on `/`
//! (before the first project) and `/setup`, the compact line atop the
//! projects and the Focus board, and `/setup/agent`, which makes the
//! coding agent's `write` token (#776) and shows what to paste into the
//! agent. Admins of every project only: the steps are the instance's.

use axum::Router;
use axum::extract::{Form, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use openlens_engine::commands::setup::{Get, Status, StatusInput};
use openlens_engine::commands::{Caller, Command};
use serde::Deserialize;

use crate::AppState;
use crate::auth::Viewer;
use crate::web::html_page;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/setup", get(page))
        .route("/setup/agent", get(agent_page).post(agent_create))
        .route("/api/setup", get(api))
}

/// Only an admin of every project sees *Get started*.
pub(crate) fn shown_to(v: &Viewer) -> bool {
    v.admin && v.projects.is_none()
}

/// The setup's state; `None` when the store cannot be read (the card is
/// then left out, never shown wrong).
pub(crate) async fn status(state: &AppState) -> Option<Status> {
    Get::run(state, &Caller::default(), StatusInput::default())
        .await
        .ok()
}

/// The setup's state for `viewer`, while it is not done: what the compact
/// line shows.
pub(crate) async fn pending_for(state: &AppState, viewer: Option<&Viewer>) -> Option<Status> {
    if !viewer.is_some_and(shown_to) {
        return None;
    }
    status(state).await.filter(|s| !s.complete())
}

/// `GET /api/setup` (#779): any token; a token limited to some projects
/// sees those. `?project=` adds that project's map score (#799); the
/// *Setup progress* addresses are absolute.
async fn api(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(input): Query<StatusInput>,
) -> Response {
    if !crate::auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let caller = crate::commands::caller(&state, &headers);
    match Get::run(&state, &caller, input).await {
        Ok(mut s) => {
            let base = crate::public_url(&headers);
            if let Some(u) = &mut s.watch_url {
                *u = format!("{base}{u}");
            }
            for p in &mut s.projects {
                p.watch_url = format!("{base}{}", p.watch_url);
            }
            axum::Json(s).into_response()
        }
        Err(e) => crate::apierr::json(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

fn unavailable() -> Response {
    html_page(
        StatusCode::INTERNAL_SERVER_ERROR,
        openlens_ui::message("Unavailable", "The metadata store is unavailable."),
    )
}

/// `GET /setup`: the card.
async fn page(_: crate::access::Admin, State(state): State<AppState>) -> Response {
    match status(&state).await {
        Some(s) => html_page(StatusCode::OK, openlens_ui::get_started_page(&s)),
        None => unavailable(),
    }
}

async fn render(
    state: &AppState,
    headers: &HeaderMap,
    token: Option<&str>,
    error: Option<&str>,
) -> Response {
    let Some(s) = status(state).await else {
        return unavailable();
    };
    let agent = s.steps.iter().find(|st| st.key == "agent");
    let url = crate::public_url(headers);
    let view = openlens_ui::AgentSetup {
        url: &url,
        token,
        state: agent.and_then(|a| a.detail.as_deref()),
        connected: agent.is_some_and(|a| a.done),
        error,
    };
    let mut r = html_page(StatusCode::OK, openlens_ui::setup_agent(&view));
    // The page can carry a fresh token: never cache it.
    r.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    r
}

/// `GET /setup/agent`.
async fn agent_page(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    render(&state, &headers, None, None).await
}

#[derive(Deserialize)]
struct AgentForm {
    #[serde(default)]
    label: String,
}

/// `POST /setup/agent`: a `write` token for every project, shown once,
/// made (`tokens.create`) and audited as on *Settings → API tokens*. It
/// belongs to the admin who makes it (#807, D-127).
async fn agent_create(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(f): Form<AgentForm>,
) -> Response {
    let label = match f.label.trim() {
        "" => "coding agent".to_owned(),
        l => l.to_owned(),
    };
    let input = openlens_engine::commands::tokens::CreateInput {
        scope: "write".to_owned(),
        projects: None,
        label,
        owner: None,
    };
    let caller = Caller {
        admin: true,
        ..crate::commands::caller(&state, &headers)
    };
    match openlens_engine::commands::tokens::Create::run(&state, &caller, input).await {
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
            render(&state, &headers, Some(&made.token), None).await
        }
        Err(openlens_engine::commands::Error::Invalid(m)) => {
            render(&state, &headers, None, Some(&m)).await
        }
        Err(_) => {
            render(
                &state,
                &headers,
                None,
                Some("The token could not be created."),
            )
            .await
        }
    }
}
