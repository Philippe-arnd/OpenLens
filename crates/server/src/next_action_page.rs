//! The page of one recommendation (#1331), and the form that records the
//! issue somebody opened for it. What it reads is
//! `openlens_engine::commands::actions::one`; its other forms post where
//! those of Next actions do.

use axum::extract::{Form, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use openlens_engine::commands::actions as cmd;
use openlens_engine::commands::{Caller, Command, Error, Host, tickets};
use openlens_ui::{FormErrors, RecommendationAt};
use serde::Deserialize;

use crate::AppState;
use crate::web::html_page;

/// `GET /p/{project}/actions/{action}`: one recommendation, with what was
/// decided and what came of it.
pub(crate) async fn page(
    crate::access::Signed(v): crate::access::Signed,
    State(state): State<AppState>,
    Path((id, action)): Path<(String, String)>,
) -> Response {
    let at = RecommendationAt::default();
    show(&state, (&id, &action), &at, v.admin, StatusCode::OK).await
}

/// The page, with what a form had to say.
async fn show(
    state: &AppState,
    (id, action): (&str, &str),
    at: &RecommendationAt,
    admin: bool,
    status: StatusCode,
) -> Response {
    let Some(p) = state.project(id).await else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    match cmd::one(state, &p.id, action).await {
        Ok(Some(v)) => {
            let waits = v.action.as_ref().filter(|a| a.ticket.is_none());
            let ids: Vec<&str> = waits.iter().map(|a| a.id.as_str()).collect();
            let curves = Box::pin(cmd::curves(state, &p.id, &ids)).await;
            let info = openlens_ui::ProjectInfo {
                id: &p.id,
                name: &p.name,
                key: &p.api_key,
            };
            html_page(
                status,
                openlens_ui::recommendation(&info, action, &v, &curves, at, admin),
            )
        }
        Ok(None) => unknown(&p.id),
        Err(e) => {
            let title = "This recommendation is not available now";
            let page = (StatusCode::SERVICE_UNAVAILABLE, title);
            crate::documents::failed_page(state, &p.id, page, &e)
        }
    }
}

/// The page after a prediction that is not kept, with what was typed.
pub(crate) async fn not_predicted(
    state: &AppState,
    (id, action): (&str, &str),
    f: &crate::learnings::ExpectForm,
    e: &Error,
) -> Response {
    let status = match e {
        Error::NotFound => return unknown(id),
        Error::Invalid(_) => StatusCode::BAD_REQUEST,
        _ => StatusCode::SERVICE_UNAVAILABLE,
    };
    let at = RecommendationAt {
        expect: f.kept(e),
        ..RecommendationAt::default()
    };
    show(state, (id, action), &at, true, status).await
}

/// Nothing is known of this address.
fn unknown(project: &str) -> Response {
    let body = maud::html! {
        "No recommendation has this address in this project. "
        a href={ "/p/" (project) "/actions/history" } { "Open History" }
    };
    html_page(
        StatusCode::NOT_FOUND,
        openlens_ui::message_html("Not found", body),
    )
}

#[derive(Deserialize)]
pub(crate) struct RecordForm {
    #[serde(default)]
    url: String,
    #[serde(default)]
    closed: String,
}

/// `POST /p/{project}/actions/{action}/record` (admins): the issue somebody
/// opened by hand for an approved action. Nothing is opened in the tracker.
pub(crate) async fn record(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, action)): Path<(String, String)>,
    Form(f): Form<RecordForm>,
) -> Response {
    let e = match recorded(&state, &headers, (&id, &action), &f).await {
        Ok(title) => {
            crate::privacy::audit(&state, &headers, Some(&id), "ticket.record", &title);
            return Redirect::to(&format!("/p/{id}/actions/{action}")).into_response();
        }
        Err(Error::NotFound) => return unknown(&id),
        Err(e) => e,
    };
    let (said, status) = match e {
        Error::Invalid(said) => (said, StatusCode::BAD_REQUEST),
        e => (e.to_string(), StatusCode::SERVICE_UNAVAILABLE),
    };
    // The engine names the input it refuses first.
    let field = match said.split(' ').next() {
        Some("url") => "issue-url",
        Some("closed") => "issue-closed",
        _ => "",
    };
    let at = RecommendationAt {
        errors: FormErrors::field(field, &said)
            .keep("issue-url", &f.url)
            .keep("issue-closed", &f.closed),
        ..RecommendationAt::default()
    };
    show(&state, (&id, &action), &at, true, status).await
}

/// Record it; the title of the ticket.
async fn recorded(
    state: &AppState,
    headers: &HeaderMap,
    (id, action): (&str, &str),
    f: &RecordForm,
) -> Result<String, Error> {
    let one = cmd::one(state, id, action).await?;
    let a = one.and_then(|v| v.action).ok_or(Error::NotFound)?;
    if a.ticket.is_some() || a.state != cmd::State::Approved {
        return Err(Error::Invalid(
            "Only an approved action that has no issue takes one.".into(),
        ));
    }
    let input = tickets::RecordInput {
        project: id.to_owned(),
        kind: a.finding.kind,
        subject: a.finding.subject,
        url: f.url.clone(),
        number: None,
        flag: None,
        closed: Some(f.closed.clone()),
        prediction: None,
        host: crate::public_url(headers),
    };
    let t = tickets::Record::run(state, &Caller::default(), input).await?;
    Ok(t.title)
}
