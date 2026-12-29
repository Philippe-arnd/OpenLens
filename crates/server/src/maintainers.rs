//! App maintainers and viewers on *Get started* (#841 A, #844, #860): the
//! admin invites them from `/setup/maintainers`; their own `/setup` has
//! their sign-in, for a maintainer their coding agent (their own `write`
//! token, made and shown to them alone) and, optional, connecting an app,
//! then the projects shared with them with each one's setup (the engine's
//! `setup` checklist). A maintainer's first sign-in lands there until
//! their agent called.

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;

use crate::AppState;
use crate::auth::Viewer;
use crate::web::html_page;

/// Where a maintainer's own agent stands: a token of theirs exists, and
/// the last call of any of them ("Claude Code 2.1 · just now").
pub(crate) struct OwnAgent {
    pub(crate) has_token: bool,
    pub(crate) last_call: Option<String>,
}

/// The maintainer's tokens and their last call.
pub(crate) fn own_agent(state: &AppState, viewer: &Viewer) -> OwnAgent {
    let tokens: Vec<_> = state
        .meta
        .api_tokens()
        .unwrap_or_default()
        .into_iter()
        .filter(|t| t.owner.as_deref() == Some(viewer.id.as_str()))
        .collect();
    let last = tokens
        .iter()
        .filter_map(|t| {
            t.last_used
                .as_ref()
                .map(|at| (at.clone(), t.last_client.clone()))
        })
        .max_by(|a, b| a.0.cmp(&b.0));
    OwnAgent {
        has_token: !tokens.is_empty(),
        last_call: last.map(|(at, client)| {
            let at = at.get(..16).unwrap_or(&at).replace('T', " ");
            match client {
                Some(c) => format!("{c} · last call {at} UTC"),
                None => format!("last call {at} UTC"),
            }
        }),
    }
}

/// A maintainer whose agent never called: their sign-in lands on their
/// *Get started* (#841).
pub(crate) fn needs_agent(state: &AppState, viewer: &Viewer) -> bool {
    viewer.maintainer && own_agent(state, viewer).last_call.is_none()
}

/// The projects `viewer` was given, each with its setup (at most
/// [`MAX_SHARED`], in the store's order), or why they cannot be read.
fn shared(state: &AppState, viewer: &Viewer) -> Result<Vec<openlens_ui::SharedProject>, String> {
    state
        .meta
        .projects()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|p| viewer.can_see(&p.id))
        .take(MAX_SHARED)
        .filter_map(|p| {
            let s = match openlens_engine::commands::setup::project_setup(state, &p.id) {
                Ok(s) => s?,
                Err(e) => return Some(Err(e.to_string())),
            };
            let events = s.steps.iter().any(|st| st.key == "events" && st.done);
            Some(Ok(openlens_ui::SharedProject {
                id: s.id,
                name: s.name,
                done: s.done,
                total: s.total,
                events,
            }))
        })
        .collect()
}

/// Projects *Get started* lists at most (each reads its setup facts).
const MAX_SHARED: usize = 50;

/// `GET /setup` (and `/` before any project) for an App maintainer or a
/// viewer (#860).
pub(crate) async fn page(state: &AppState, viewer: &Viewer) -> Response {
    let agent = viewer
        .maintainer
        .then(|| own_agent(state, viewer).last_call)
        .flatten();
    let account = crate::web::has_sign_in(state, &viewer.id).await;
    let (st, v) = (state.clone(), viewer.clone());
    let projects = tokio::task::spawn_blocking(move || shared(&st, &v))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    // Not "no project shared with you".
    let projects = match projects {
        Ok(p) => p,
        Err(e) => {
            return html_page(
                StatusCode::SERVICE_UNAVAILABLE,
                openlens_ui::message("Your projects could not be read now", &e),
            );
        }
    };
    html_page(
        StatusCode::OK,
        openlens_ui::member_start_page(&openlens_ui::MemberStart {
            maintainer: viewer.maintainer,
            account,
            agent: agent.as_deref(),
            projects: &projects,
        }),
    )
}

/// `GET /setup/maintainers`: the admin invites App maintainers.
pub(crate) async fn invite_page(
    _: crate::access::Admin,
    State(state): State<AppState>,
    _headers: HeaderMap,
) -> Response {
    let ids: Vec<String> = state
        .meta
        .projects()
        .unwrap_or_default()
        .into_iter()
        .map(|p| p.id)
        .collect();
    html_page(StatusCode::OK, openlens_ui::invite_maintainers_page(&ids))
}
