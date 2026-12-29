//! The product handbook (#1081, D-174): its page, its Markdown, and every
//! feature's health read in the background for it.
//!
//! `features.health` runs for every feature of the map, two at a time,
//! once per project, environment and map version, when someone asks for
//! the handbook and nothing fresh is kept; the result is kept for an hour
//! ([`crate::cache::Caches::handbook`]). Until then the handbook answers
//! with the map's facts, the tickets and the releases, and says the
//! health is being read.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use openlens_engine::commands::features::{Handbook, HandbookInput};
use openlens_engine::commands::{Command, Error};
use openlens_engine::handbook::Read;
use serde::Deserialize;

use crate::AppState;
use crate::web::html_page;

/// Every feature's health for map `version`, when kept; else none, and
/// the read starts in the background unless it is running already.
pub(crate) fn health(state: &AppState, project: &str, env: &str, version: i64) -> Option<Read> {
    let key = format!("{project}\n{env}\n{version}");
    if let Some(r) = state.caches.handbook.get(&key) {
        return Some((*r).clone());
    }
    // Claim the read once; a running read is left as it is, so a stuck
    // one expires with its entry and the next request starts it again.
    let start = state.caches.handbook_reading.get(&key).is_none()
        && state
            .caches
            .handbook_reading
            .update(key.clone(), |running| (Some(()), running.is_none()))
            == Some(true);
    if start {
        let (state, project, env) = (state.behind_pages(), project.to_owned(), env.to_owned());
        tokio::spawn(async move {
            let generation = state.boards.generation(&project);
            let map = crate::load_map(&state, &project)
                .await
                .filter(|(_, v)| *v == version);
            if let Some((map, v)) = map {
                let read =
                    openlens_engine::handbook::read_health(&state, &project, &env, &map, v).await;
                let (kept, read) = (&state.caches.handbook, Arc::new(read));
                crate::privacy::keep(&state, &project, generation, kept, key.clone(), read);
            }
            state.caches.handbook_reading.remove(&key);
        });
    }
    None
}

#[derive(Deserialize, Default)]
pub(crate) struct EnvQuery {
    env: Option<String>,
}

/// `features.handbook` for the dashboard's viewer.
async fn run(
    state: &AppState,
    headers: &HeaderMap,
    id: &str,
    env: Option<String>,
) -> Result<openlens_engine::handbook::Handbook, Error> {
    let input = HandbookInput {
        project: id.to_owned(),
        environment: env,
    };
    let caller = crate::commands::caller(state, headers);
    Handbook::run(state, &caller, input).await
}

/// `GET /p/{id}/handbook`: the handbook page.
pub(crate) async fn page(
    _: crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<EnvQuery>,
) -> Response {
    let Some(p) = openlens_engine::commands::Host::project(&state, &id).await else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let h = run(&state, &headers, &p.id, q.env).await;
    if let Err(e @ Error::Storage(_)) = &h {
        let title = "The handbook could not be written now";
        let page = (StatusCode::SERVICE_UNAVAILABLE, title);
        return crate::documents::failed_page(&state, &p.id, page, e);
    }
    let error = h.as_ref().err().map(ToString::to_string);
    html_page(
        StatusCode::OK,
        openlens_ui::handbook_page(&info, h.as_ref().ok(), error.as_deref()),
    )
}

/// `GET /p/{id}/handbook.md`: the same handbook in Markdown.
pub(crate) async fn markdown(
    _: crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<EnvQuery>,
) -> Response {
    match run(&state, &headers, &id, q.env).await {
        Ok(mut h) => {
            // The words that the page has in its frame.
            if let Some(note) = crate::population::current_words() {
                h.markdown.push_str(&format!("\n{note}\n"));
            }
            (
                StatusCode::OK,
                [
                    (header::CONTENT_TYPE, "text/markdown; charset=utf-8"),
                    (
                        header::CONTENT_DISPOSITION,
                        "inline; filename=\"handbook.md\"",
                    ),
                ],
                h.markdown,
            )
                .into_response()
        }
        Err(e) => (StatusCode::NOT_FOUND, e.to_string()).into_response(),
    }
}
