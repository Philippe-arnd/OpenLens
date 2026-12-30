//! The History tab of Next actions (#1332). What it reads is
//! `openlens_engine::commands::actions::history`, as `actions.history` does.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use openlens_engine::commands::actions as cmd;
use openlens_engine::commands::{Error, Host};
use openlens_engine::{Filters, analysed};
use serde::Deserialize;

use crate::AppState;
use crate::web::html_page;

#[derive(Default, Deserialize)]
pub(crate) struct PastQuery {
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    page: Option<String>,
}

/// `GET /p/{project}/actions/history?state=&page=`: every decision, newest
/// first. A state or a page that does not exist reads as all of them, and as
/// the first page.
pub(crate) async fn page(
    crate::access::Signed(v): crate::access::Signed,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<PastQuery>,
) -> Response {
    let Some(p) = state.project(&id).await else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let number = q.page.and_then(|n| n.parse().ok()).unwrap_or(1);
    let meta = &state.meta;
    let asked = q.state.as_deref().filter(|s| !s.is_empty());
    let (filter, read) = match cmd::history(meta, &p.id, asked, number) {
        Err(Error::Invalid(_)) => ("all", cmd::history(meta, &p.id, None, number)),
        read => (asked.unwrap_or("all"), read),
    };
    let read = read.and_then(|h| Ok((h, cmd::undoable(meta, &p.id)?)));
    match read {
        Ok((history, undo)) => {
            let info = openlens_ui::ProjectInfo {
                id: &p.id,
                name: &p.name,
                key: &p.api_key,
            };
            let view = openlens_ui::PastView {
                history: &history,
                filter: filter.trim(),
                undo: &undo,
                waiting: cmd::waiting(meta, &p.id).ok(),
                last: analysed::read(meta, &p.id, &Filters::default().environment)
                    .line(chrono::Utc::now()),
            };
            html_page(
                StatusCode::OK,
                openlens_ui::next_history(&info, &view, v.admin),
            )
        }
        Err(e) => {
            let title = "The history is not available now";
            let page = (StatusCode::SERVICE_UNAVAILABLE, title);
            crate::documents::failed_page(&state, &p.id, page, &e)
        }
    }
}
