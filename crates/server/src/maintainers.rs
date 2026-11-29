//! App maintainers on *Get started* (#841 A, on the #844 role): the
//! admin invites them from `/setup/maintainers`; a maintainer's own
//! `/setup` has two steps, their coding agent (their own `write` token,
//! made and shown to them alone) and, optional, connecting an app; their
//! first sign-in lands there until their agent called.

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

/// `GET /setup` for an App maintainer.
pub(crate) fn page(state: &AppState, viewer: &Viewer) -> Response {
    let agent = own_agent(state, viewer);
    let apps = viewer.projects.as_ref().map_or(0, Vec::len);
    html_page(
        StatusCode::OK,
        openlens_ui::maintainer_start_page(&openlens_ui::MaintainerStart {
            agent: agent.last_call.as_deref(),
            apps,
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
