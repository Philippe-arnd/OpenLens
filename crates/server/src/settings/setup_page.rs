//! `/p/{id}/setup` (#799, points 5, 6, 13): the project's *Setup
//! progress*, fed by `setup.status`'s checklist: what the coding agent
//! did and does, what waits for the person, the app address when it is
//! empty and the hosts seen without a rule (each posts the *Environments*
//! rule form, with the re-labelling), the *Now* line and what the agent
//! did (`setup.activity`, #805). It refreshes itself every 5 s while the
//! agent is at work (a note or a write in the last 15 minutes) or its
//! steps are left and it has not stopped; never once the app is wired.

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use openlens_engine::commands::setup::{project_activity, project_setup, with_map_coverage};

use super::{classify_app_host, load, oops};
use crate::AppState;
use crate::web::html_page;

/// Hosts without a rule the page lists at most.
const MAX_HOSTS: usize = 20;

#[derive(Deserialize, Default)]
pub(crate) struct SetupQuery {
    #[serde(default)]
    done: Option<String>,
    /// `still=1`: no refresh, to type in the form.
    #[serde(default)]
    still: Option<String>,
}

/// `GET /p/{id}/setup`.
pub(crate) async fn page(
    crate::access::Signed(viewer): crate::access::Signed,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<SetupQuery>,
) -> Response {
    let Some(p) = load(&state, &id).await else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let Ok(Some(mut s)) = project_setup(&state, &p.id) else {
        return html_page(
            StatusCode::INTERNAL_SERVER_ERROR,
            openlens_ui::message("Unavailable", "The metadata store is unavailable."),
        );
    };
    with_map_coverage(&state, &mut s).await;
    // `setup.activity` on the checklist already read (#805).
    let activity = project_activity(&state, &s, chrono::Utc::now()).await;
    let instance = crate::setup::status(&state, &crate::setup::asked_by(&viewer)).await;
    let agent = instance
        .as_ref()
        .and_then(|i| i.steps.iter().find(|st| st.key == "agent" && st.done))
        .and_then(|st| st.detail.clone());
    let rules = crate::environments::current(&state, &p.id);
    let hosts: Vec<(String, i64)> = match openlens_engine::environments::environments(
        &state.query,
        &p.id,
        &rules.rules,
    )
    .await
    {
        Ok(e) => e
            .unclassified
            .iter()
            .take(MAX_HOSTS)
            .map(|h| {
                let n = e
                    .hosts
                    .iter()
                    .filter(|r| &r.host == h && r.environment == "unknown")
                    .map(|r| r.events)
                    .sum();
                (h.clone(), n)
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    let notice = match q.done.as_deref() {
        Some("app_url") => Some(
            "Saved. Its host counts as production; the events it already sent are re-classified within a minute.",
        ),
        Some("relabelled") => Some("Saved, and the events already received re-classified."),
        Some("environments") => Some("Saved."),
        Some("approved") => Some("Approved and done. The audit log keeps what changed."),
        Some("handed") => {
            Some("Sent to your agent. Each step ticks itself here as OpenLens sees it done.")
        }
        Some("declined") => Some("Declined: nothing was changed."),
        _ => None,
    };
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    // Approval requests (#804): only instance admins (admin of every
    // project) see and decide them.
    let approvals = if crate::setup::shown_to(&viewer) {
        openlens_engine::commands::approvals::pending(
            &state.meta,
            &p.id,
            chrono::Utc::now().timestamp(),
        )
    } else {
        Ok(Vec::new())
    };
    let (approvals, notice) = match approvals {
        Ok(list) => (list, notice),
        Err(err) => {
            tracing::warn!(project = %p.id, %err, "approval requests not read");
            let why = "The approval requests could not be read now: some may be waiting. If this stays, an admin of every project can start them again (OpenLens docs, Self-hosting, When a list or a setting cannot be read).";
            (Vec::new(), Some(why))
        }
    };
    let view = openlens_ui::SetupProgress {
        agent: agent.as_deref(),
        agent_active: activity.active || instance.as_ref().is_some_and(|i| i.agent_active),
        admin: viewer.can_wire(),
        hosts: &hosts,
        notice,
        refresh: activity.refresh && q.still.is_none(),
        approvals: &approvals,
        activity: Some(&activity),
    };
    html_page(
        StatusCode::OK,
        openlens_ui::setup_progress_page(&info, &s, &view),
    )
}

#[derive(Deserialize)]
pub(crate) struct AppUrlForm {
    #[serde(default)]
    app_url: String,
}

/// `POST /p/{id}/setup/app-url`: the app address, from *Setup progress*.
/// Its host becomes production, with its past events (#799, point 7a).
pub(crate) async fn app_url(
    _: crate::access::ProjectWire,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<AppUrlForm>,
) -> Response {
    let Some(origin) = crate::icon::origin(f.app_url.trim()) else {
        return oops("The app address must start with https:// (or http://).");
    };
    if load(&state, &id).await.is_none() {
        return oops("No such project.");
    }
    let (st, pid, o) = (state.clone(), id.clone(), origin.clone());
    let saved = tokio::task::spawn_blocking(move || {
        let r = st.meta.set_project_setting(&pid, "app_url", &o);
        if r.is_ok() {
            crate::icon::forget(&st, &pid);
        }
        r.map(drop)
    })
    .await;
    match saved {
        Ok(Ok(())) => {
            classify_app_host(&state, &headers, &id, origin);
            crate::privacy::audit(&state, &headers, Some(&id), "project.update", "app address");
            Redirect::to(&format!("/p/{id}/setup?done=app_url")).into_response()
        }
        Ok(Err(e)) => oops(&e.to_string()),
        Err(_) => oops("Try again."),
    }
}
