//! *Get started* (#777): the engine's `setup.status` as the card on `/`
//! (before the first project) and `/setup`, the compact line atop the
//! projects and the Focus board, and `/setup/agent`, which makes the
//! coding agent's `write` token (#776) and shows the one block to paste
//! into the agent (#799). Admins of every project only: the steps are the
//! instance's. For agents, the REST routes of `setup.activity` and
//! `setup.note` (#805).

use axum::Router;
use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use openlens_engine::commands::setup::activity::{ActivityInput, NoteInput};
use openlens_engine::commands::setup::{Get, GetActivity, Note, Status, StatusInput};
use openlens_engine::commands::{Caller, Command};
use serde::Deserialize;

use crate::AppState;
use crate::auth::Viewer;
use crate::web::html_page;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/setup", get(page))
        .route("/setup/agent", get(agent_page).post(agent_create))
        .route("/setup/maintainers", get(crate::maintainers::invite_page))
        .route(
            "/setup/app",
            get(crate::connect_app::page).post(crate::connect_app::create),
        )
        .route("/p/{project}/setup/prompt", get(crate::connect_app::prompt))
        .route(
            "/p/{project}/setup/handed",
            post(crate::connect_app::handed),
        )
        .route("/api/setup", get(api))
        .route("/api/projects/{project}/setup/activity", get(api_activity))
        .route("/api/projects/{project}/setup/note", post(api_note))
        .route("/api/projects/{project}/setup/arrivals", get(api_arrivals))
}

/// Only an admin of every project sees *Get started*.
pub(crate) fn shown_to(v: &Viewer) -> bool {
    v.admin && v.projects.is_none()
}

/// The person as the caller of `setup.status`: what it says of the
/// instance's account and tokens is an admin of every project's.
pub(crate) fn asked_by(v: &Viewer) -> Caller {
    Caller {
        admin: shown_to(v),
        projects: v.projects.clone(),
        ..Caller::default()
    }
}

/// The setup's state for `caller`; `None` when the store cannot be read
/// (the card is then left out, never shown wrong).
pub(crate) async fn status(state: &AppState, caller: &Caller) -> Option<Status> {
    Get::run(state, caller, StatusInput::default()).await.ok()
}

/// The setup's state for `viewer`, while it is not done: what the compact
/// line shows.
pub(crate) async fn pending_for(state: &AppState, viewer: Option<&Viewer>) -> Option<Status> {
    let caller = asked_by(viewer.filter(|v| shown_to(v))?);
    status(state, &caller).await.filter(|s| !s.complete())
}

/// `GET /api/setup` (#779): any token; a token limited to some projects
/// sees those. `?project=` adds what that project's map covers (#799); the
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
            for w in &mut s.waiting_on_human {
                w.approve_at = format!("{base}{}", w.approve_at);
            }
            axum::Json(s).into_response()
        }
        Err(e) => crate::apierr::json(StatusCode::SERVICE_UNAVAILABLE, e.to_string()),
    }
}

fn failed(e: openlens_engine::commands::Error) -> Response {
    use openlens_engine::commands::Error;
    let (status, m) = match e {
        Error::NotFound => (StatusCode::NOT_FOUND, "unknown project".to_owned()),
        Error::Invalid(m) => (StatusCode::UNPROCESSABLE_ENTITY, m),
        Error::Unavailable(m) => (StatusCode::BAD_REQUEST, m),
        Error::Storage(m) => (StatusCode::INTERNAL_SERVER_ERROR, m),
    };
    crate::apierr::json(status, m)
}

/// `GET /api/projects/{id}/setup/activity` (#805): `setup.activity`, what
/// the agent did on the project and where its setup stands now.
async fn api_activity(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Some(r) = crate::api::guard(&state, &headers) {
        return r;
    }
    let p = match crate::api::known_project(&state, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let caller = crate::commands::caller(&state, &headers);
    let input = ActivityInput { project: p.id };
    match GetActivity::run(&state, &caller, input).await {
        Ok(a) => axum::Json(a).into_response(),
        Err(e) => failed(e),
    }
}

/// `GET /api/projects/{id}/setup/arrivals` (#1334): `setup.arrivals`, what
/// arrived in the last 24 hours.
async fn api_arrivals(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Some(r) = crate::api::guard(&state, &headers) {
        return r;
    }
    let p = match crate::api::known_project(&state, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let caller = crate::commands::caller(&state, &headers);
    let input = openlens_engine::commands::alerts::ProjectInput { project: p.id };
    match openlens_engine::commands::setup::GetArrivals::run(&state, &caller, input).await {
        Ok(a) => axum::Json(a).into_response(),
        Err(e) => failed(e),
    }
}

#[derive(Deserialize)]
struct NoteBody {
    #[serde(default)]
    text: String,
}

/// `POST /api/projects/{id}/setup/note` (#805): `setup.note`, the agent's
/// status line on *Setup progress*.
async fn api_note(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::Json(b): axum::Json<NoteBody>,
) -> Response {
    if let Some(r) = crate::api::guard(&state, &headers) {
        return r;
    }
    let p = match crate::api::known_project(&state, &id).await {
        Ok(p) => p,
        Err(r) => return *r,
    };
    let caller = crate::commands::caller(&state, &headers);
    let input = NoteInput {
        project: p.id,
        text: b.text,
    };
    match Note::run(&state, &caller, input).await {
        Ok(mut n) => {
            n.watch_url = format!("{}{}", crate::public_url(&headers), n.watch_url);
            axum::Json(n).into_response()
        }
        Err(e) => failed(e),
    }
}

fn unavailable() -> Response {
    html_page(
        StatusCode::INTERNAL_SERVER_ERROR,
        openlens_ui::message("Unavailable", "The metadata store is unavailable."),
    )
}

fn not_for_you() -> Response {
    html_page(
        StatusCode::FORBIDDEN,
        openlens_ui::message(
            "Not for you",
            "Only admins and App maintainers set up OpenLens.",
        ),
    )
}

/// `GET /setup`: the card; an App maintainer's or a viewer's own steps
/// (#841, #860).
async fn page(
    crate::access::Signed(viewer): crate::access::Signed,
    State(state): State<AppState>,
) -> Response {
    // #860: App maintainers and viewers get their own steps and the
    // projects shared with them.
    if viewer.maintainer || !viewer.admin {
        return crate::maintainers::page(&state, &viewer).await;
    }
    match status(&state, &asked_by(&viewer)).await {
        Some(s) => html_page(StatusCode::OK, openlens_ui::get_started_page(&s)),
        None => unavailable(),
    }
}

/// What `/setup/agent` renders besides the setup's state.
#[derive(Default)]
pub(crate) struct AgentView<'a> {
    /// The token just made, shown this once.
    pub token: Option<&'a str>,
    /// Why the token could not be made.
    pub error: Option<&'a str>,
    /// The form for another token was asked for (`?new=1`).
    pub new: bool,
}

/// `/setup/agent` from the same `setup.status` as the MCP `onboarding`
/// (#799): the agent step's `done` decides the connected screen, and while
/// a token waits for its first call the page refreshes itself (a
/// `Refresh` header, as the board jobs do; no JavaScript, rule 12).
pub(crate) async fn render(
    state: &AppState,
    headers: &HeaderMap,
    caller: &Caller,
    v: &AgentView<'_>,
) -> Response {
    let Some(s) = status(state, caller).await else {
        return unavailable();
    };
    let agent = s.steps.iter().find(|st| st.key == "agent");
    let url = crate::public_url(headers);
    let view = openlens_ui::AgentSetup {
        url: &url,
        token: v.token,
        state: agent.and_then(|a| a.detail.as_deref()),
        connected: agent.is_some_and(|a| a.done),
        // The engine gives the step a detail once a token exists.
        waiting: agent.is_some_and(|a| !a.done && a.detail.is_some()),
        new: v.new,
        error: v.error,
        watch: s.watch_url.as_deref(),
        maintainer: false,
    };
    respond(&view)
}

/// `/setup/agent` for an App maintainer (#841): their own token, limited
/// to their projects, and their own agent's state.
async fn render_for(
    state: &AppState,
    headers: &HeaderMap,
    viewer: &Viewer,
    v: &AgentView<'_>,
) -> Response {
    let own = crate::maintainers::own_agent(state, viewer);
    let url = crate::public_url(headers);
    let view = openlens_ui::AgentSetup {
        url: &url,
        token: v.token,
        state: own.last_call.as_deref(),
        connected: own.last_call.is_some(),
        waiting: own.has_token && own.last_call.is_none(),
        new: v.new,
        error: v.error,
        watch: None,
        maintainer: true,
    };
    respond(&view)
}

fn respond(view: &openlens_ui::AgentSetup<'_>) -> Response {
    let mut r = html_page(StatusCode::OK, openlens_ui::setup_agent(view));
    // The page can carry a fresh token: never cache it.
    r.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    if view.refreshes() {
        r.headers_mut().insert(
            axum::http::header::REFRESH,
            axum::http::HeaderValue::from_static("5"),
        );
    }
    r
}

#[derive(Deserialize)]
struct AgentQuery {
    #[serde(default)]
    new: Option<String>,
}

/// `GET /setup/agent`.
async fn agent_page(
    crate::access::Signed(viewer): crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<AgentQuery>,
) -> Response {
    let view = AgentView {
        new: q.new.is_some(),
        ..AgentView::default()
    };
    if viewer.maintainer {
        return render_for(&state, &headers, &viewer, &view).await;
    }
    if !viewer.admin {
        return not_for_you();
    }
    render(&state, &headers, &asked_by(&viewer), &view).await
}

#[derive(Deserialize)]
struct AgentForm {
    #[serde(default)]
    label: String,
}

/// Make the coding agent's token: `write`, every project, shown once,
/// made by `tokens.create` (rule 10) and audited as on *Settings → API
/// tokens*. `owner`: who it belongs to (#807, D-127); `None`, the admin
/// making it.
///
/// # Errors
/// Why the token could not be made, for the person.
pub(crate) async fn create_agent_token(
    state: &AppState,
    headers: &HeaderMap,
    label: &str,
    owner: Option<String>,
    projects: Option<Vec<String>>,
) -> Result<String, String> {
    let label = match label.trim() {
        "" => "coding agent".to_owned(),
        l => l.to_owned(),
    };
    let input = openlens_engine::commands::tokens::CreateInput {
        scope: "write".to_owned(),
        projects,
        label,
        owner,
    };
    let caller = Caller {
        admin: true,
        ..crate::commands::caller(state, headers)
    };
    match openlens_engine::commands::tokens::Create::run(state, &caller, input).await {
        Ok(made) => {
            crate::privacy::audit(
                state,
                headers,
                None,
                "token.create",
                &format!(
                    "{} {} for {}",
                    made.info.id,
                    made.info.scope,
                    made.info.owner.as_deref().unwrap_or("?")
                ),
            );
            Ok(made.token)
        }
        Err(openlens_engine::commands::Error::Invalid(m)) => Err(m),
        Err(_) => Err("The token could not be created.".to_owned()),
    }
}

/// `POST /setup/agent`: another agent token, shown once. An App
/// maintainer's is theirs, limited to their projects (#841, #844); an
/// admin's reaches the projects the admin does.
async fn agent_create(
    crate::access::Signed(viewer): crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(f): Form<AgentForm>,
) -> Response {
    let (owner, projects) = if viewer.maintainer {
        (
            Some(viewer.id.clone()),
            Some(viewer.projects.clone().unwrap_or_default()),
        )
    } else if viewer.admin {
        (None, viewer.projects.clone())
    } else {
        return not_for_you();
    };
    let made = create_agent_token(&state, &headers, &f.label, owner, projects).await;
    let (token, error) = match &made {
        Ok(t) => (Some(t.as_str()), None),
        Err(m) => (None, Some(m.as_str())),
    };
    let view = AgentView {
        token,
        error,
        new: error.is_some(),
    };
    if viewer.maintainer {
        render_for(&state, &headers, &viewer, &view).await
    } else {
        render(&state, &headers, &asked_by(&viewer), &view).await
    }
}
