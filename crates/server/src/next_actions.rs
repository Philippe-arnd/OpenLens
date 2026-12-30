//! Next actions (#715, D-114): the page and its Approve, Ask for more
//! (#1091) and Dismiss forms, and the REST routes the CLI and the MCP tools use (D-020): the list,
//! and an agent's proposal. The ranking, the states and the storage live
//! in `openlens_engine::commands::actions`. Every change is written to the
//! audit log.
//!
//! Approving and dismissing are a person's decisions: they are dashboard
//! forms for admins, not API routes. Proposing posts nothing outside
//! OpenLens, so a `read` token may propose (`crate::scopes`); it takes the
//! place of nothing a `write` token or a person put there (D-255).

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use openlens_engine::commands::actions::{
    self as cmd, ApproveInput, AskInput, CurveInput, DismissInput, Expected, HistoryInput,
    NextInput, Offer, PredictInput, ProposeInput, UndoInput,
};
use openlens_engine::commands::learnings::predictions::Prediction;
use openlens_engine::commands::{Caller, Command, Error, Host};
use openlens_ui::ActionsAt;
use serde::Deserialize;

use crate::AppState;
use crate::web::html_page;

fn info(p: &openlens_meta::Project) -> openlens_ui::ProjectInfo<'_> {
    openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    }
}

fn not_found() -> Response {
    html_page(
        StatusCode::NOT_FOUND,
        openlens_ui::message("Not found", "No such project."),
    )
}

/// Why a decision was not taken, on the card it is about, with what was
/// typed: it may have changed since the person read it (D-325). Only an
/// admin posts here.
async fn undecided(
    (state, headers): (&AppState, &HeaderMap),
    id: &str,
    (title, e): (&str, &Error),
    at: ActionsAt,
) -> Response {
    if matches!(e, Error::NotFound) {
        return not_found();
    }
    let at = ActionsAt {
        refused: Some(format!("{title}. {e}")),
        ..at
    };
    show((state, headers), id, &at, true, StatusCode::BAD_REQUEST).await
}

/// The card of the action `action`.
fn card(action: &str) -> ActionsAt {
    ActionsAt {
        card: Some(action.to_owned()),
        ..ActionsAt::default()
    }
}

/// After a decision that is stored: the list, which says it and offers to take
/// it back, or a page that says what could not be kept beside it. It never reads as a decision that failed (#1277).
fn decided(id: &str, a: &cmd::Action) -> Response {
    let list = format!("/p/{id}/actions");
    let Some(lost) = &a.unkept else {
        let to = match &a.last_decision {
            Some(m) => format!("{list}?done={}&decision={}", a.id, m.id),
            None => list,
        };
        return Redirect::to(&to).into_response();
    };
    tracing::warn!(project = id, %lost, "a decision is stored, not all that goes with it");
    let body = maud::html! {
        "Your decision is saved: nothing to do again. " (lost) " " a href=(list) { "Back to Next actions" }
    };
    html_page(
        StatusCode::OK,
        openlens_ui::message_html("Saved, but not everything was kept", body),
    )
}

/// What the address of the page says was just done: nothing shows but what
/// is stored.
#[derive(Default, Deserialize)]
pub(crate) struct PageQuery {
    /// The action decided on, with the id of the decision.
    #[serde(default)]
    done: Option<String>,
    #[serde(default)]
    decision: String,
    /// The action whose decision was taken back.
    #[serde(default)]
    back: Option<String>,
}

/// `GET /p/{id}/actions`: the decisions waiting, then the others.
pub(crate) async fn page(
    crate::access::Signed(v): crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<PageQuery>,
) -> Response {
    let just = match (&q.done, &q.back) {
        (Some(a), _) => cmd::just_decided(&state.meta, &id, a, &q.decision),
        (None, Some(a)) => cmd::just_undone(&state.meta, &id, a),
        (None, None) => Ok(None),
    };
    // What cannot be read says so on the page itself.
    let at = ActionsAt {
        card: q.back,
        just: just.unwrap_or_default(),
        ..ActionsAt::default()
    };
    show((&state, &headers), &id, &at, v.admin, StatusCode::OK).await
}

/// The page, opened as `at` says.
async fn show(
    (state, headers): (&AppState, &HeaderMap),
    id: &str,
    at: &ActionsAt,
    admin: bool,
    status: StatusCode,
) -> Response {
    let Some(p) = state.project(id).await else {
        return not_found();
    };
    let now = chrono::Utc::now().timestamp();
    let orders = openlens_engine::commands::orders::list(&state.meta, &p.id, now)
        .map(|all| all.len())
        .map_err(|e| e.to_string());
    let orders =
        openlens_ui::orders_line(&info(&p), orders.as_ref().copied().map_err(String::as_str));
    // Every open finding (#1148, #1317), read now, with the names and the
    // measures that Home counted last: nothing is counted for this page.
    let zone = crate::auth::tz_for(state, headers);
    let kept = crate::boards::kept_default(state, &p, Some(&zone)).await;
    let mut board = kept.board.map(|(b, _)| (*b).clone()).unwrap_or_default();
    let f = openlens_engine::Filters::default();
    board.read_findings(&state.meta, &p.id, &f.environment, &zone);
    let below = maud::html! {
        (openlens_ui::findings_section(&p.id, &f, &board))
        (orders)
    };
    match cmd::inbox(state, &p.id).await {
        Ok(out) => {
            let ids: Vec<&str> = out.waiting.iter().map(|d| d.action.id.as_str()).collect();
            let curves = Box::pin(cmd::curves(state, &p.id, &ids)).await;
            html_page(
                status,
                openlens_ui::next_actions(&info(&p), &out, &curves, at, admin, &below),
            )
        }
        Err(e) => {
            let title = "Next actions are not available now";
            let page = (StatusCode::SERVICE_UNAVAILABLE, title);
            crate::documents::failed_page(state, &p.id, page, &e)
        }
    }
}

/// `POST /p/{id}/actions/{action}/approve` (admins): approve it; the
/// agent files the issue and records its link (D-166).
pub(crate) async fn approve(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, action)): Path<(String, String)>,
    Form(f): Form<crate::learnings::ExpectForm>,
) -> Response {
    let (here, at) = ((&state, &headers), card(&action));
    let prediction = match f.prediction() {
        Ok(p) => p,
        Err(e) => return undecided(here, &id, ("Not approved", &e), at).await,
    };
    let input = ApproveInput {
        project: id.clone(),
        id: action,
        host: crate::public_url(&headers),
        prediction,
        seen: Some(f.seen),
    };
    match cmd::Approve::run(&state, &Caller::default(), input).await {
        Ok(a) => {
            crate::privacy::audit(
                &state,
                &headers,
                Some(&id),
                "action.approve",
                &a.finding.title,
            );
            decided(&id, &a)
        }
        Err(e) => undecided(here, &id, ("Not approved", &e), at).await,
    }
}

#[derive(Deserialize)]
pub(crate) struct AskForm {
    #[serde(default)]
    note: String,
    #[serde(default)]
    seen: String,
}

/// `POST /p/{id}/actions/{action}/ask` (admins): ask the agent for more
/// before deciding (#1091).
pub(crate) async fn ask_more(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, action)): Path<(String, String)>,
    Form(f): Form<AskForm>,
) -> Response {
    let at = ActionsAt {
        note: f.note.clone(),
        ..card(&action)
    };
    let input = AskInput {
        project: id.clone(),
        id: action,
        note: f.note,
        seen: Some(f.seen),
    };
    match cmd::AskMore::run(&state, &Caller::default(), input).await {
        Ok(a) => {
            let note = a.asked.as_ref().map_or("", |q| q.note.as_str());
            let detail = format!("{}: {note}", a.finding.title);
            crate::privacy::audit(&state, &headers, Some(&id), "action.ask_more", &detail);
            decided(&id, &a)
        }
        Err(e) => undecided((&state, &headers), &id, ("Not asked", &e), at).await,
    }
}

#[derive(Deserialize)]
pub(crate) struct DismissForm {
    #[serde(default)]
    reason: String,
    #[serde(default)]
    seen: String,
}

/// `POST /p/{id}/actions/{action}/dismiss` (admins): hide it for 30 days.
pub(crate) async fn dismiss(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, action)): Path<(String, String)>,
    Form(f): Form<DismissForm>,
) -> Response {
    let at = ActionsAt {
        reason: f.reason.clone(),
        ..card(&action)
    };
    let input = DismissInput {
        project: id.clone(),
        id: action,
        reason: f.reason,
        seen: Some(f.seen),
    };
    match cmd::Dismiss::run(&state, &Caller::default(), input).await {
        Ok(a) => {
            let reason = a.dismissed.as_ref().map_or("", |d| d.reason.as_str());
            let detail = format!("{}: {reason}", a.finding.title);
            crate::privacy::audit(&state, &headers, Some(&id), "action.dismiss", &detail);
            decided(&id, &a)
        }
        Err(e) => undecided((&state, &headers), &id, ("Not dismissed", &e), at).await,
    }
}

#[derive(Deserialize)]
pub(crate) struct UndoForm {
    /// The decision they saw; empty for one taken before 0.21.
    #[serde(default)]
    decision: String,
}

/// `POST /p/{id}/actions/{action}/undo` (admins): take back the last
/// approval or dismissal (D-382).
pub(crate) async fn undo(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, action)): Path<(String, String)>,
    Form(f): Form<UndoForm>,
) -> Response {
    let at = card(&action);
    let input = UndoInput {
        project: id.clone(),
        id: action,
        decision: f.decision,
    };
    match cmd::Undo::run(&state, &Caller::default(), input).await {
        Ok(a) => {
            crate::privacy::audit(&state, &headers, Some(&id), "action.undo", &a.finding.title);
            if a.unkept.is_some() {
                return decided(&id, &a);
            }
            Redirect::to(&format!("/p/{id}/actions?back={}", a.id)).into_response()
        }
        Err(e) => undecided((&state, &headers), &id, ("Not undone", &e), at).await,
    }
}

/// `POST /p/{id}/actions/{action}/predict` (admins): what a person expects of
/// a change they approved (#1325).
pub(crate) async fn predict(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, action)): Path<(String, String)>,
    Form(f): Form<crate::learnings::ExpectForm>,
) -> Response {
    let said = f.prediction().and_then(|p| {
        p.ok_or_else(|| Error::Invalid("Say what you expect of this change.".into()))
    });
    let (title, at) = ("What you expect is not kept", card(&action));
    let one = format!("/p/{id}/actions/{action}");
    let input = match said {
        Ok(prediction) => PredictInput {
            project: id.clone(),
            id: action,
            prediction,
        },
        Err(e) => return undecided((&state, &headers), &id, (title, &e), at).await,
    };
    let caller = crate::commands::caller(&state, &headers);
    match cmd::Predict::run(&state, &caller, input).await {
        Ok(a) => {
            crate::privacy::audit(&state, &headers, Some(&id), "action.predict", &a.title);
            Redirect::to(&one).into_response()
        }
        Err(e) => undecided((&state, &headers), &id, (title, &e), at).await,
    }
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

#[derive(Deserialize)]
pub(crate) struct NextQuery {
    #[serde(default)]
    state: Option<String>,
}

/// `GET /api/projects/{id}/next-actions?state=`: `actions.next`.
pub(crate) async fn api_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<NextQuery>,
) -> Response {
    if let Some(r) = crate::api::guard(&state, &headers) {
        return r;
    }
    let input = NextInput {
        project: id,
        state: q.state,
    };
    match cmd::Next::run(&state, &Caller::default(), input).await {
        Ok(out) => axum::Json(out).into_response(),
        Err(e) => failed(e),
    }
}

#[derive(Deserialize)]
pub(crate) struct HistoryQuery {
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    page: Option<usize>,
}

/// `GET /api/projects/{id}/next-actions/history?state=&page=`:
/// `actions.history`.
pub(crate) async fn api_history(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<HistoryQuery>,
) -> Response {
    if let Some(r) = crate::api::guard(&state, &headers) {
        return r;
    }
    let input = HistoryInput {
        project: id,
        state: q.state,
        page: q.page,
    };
    match cmd::PastDecisions::run(&state, &Caller::default(), input).await {
        Ok(out) => axum::Json(out).into_response(),
        Err(e) => failed(e),
    }
}

/// `GET /api/projects/{id}/next-actions/{action}/curve`: `actions.curve`.
pub(crate) async fn api_curve(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, action)): Path<(String, String)>,
) -> Response {
    if let Some(r) = crate::api::guard(&state, &headers) {
        return r;
    }
    let input = CurveInput {
        project: id,
        id: action,
    };
    match cmd::Curve::run(&state, &Caller::default(), input).await {
        Ok(out) => axum::Json(out).into_response(),
        Err(e) => failed(e),
    }
}

#[derive(Default, Deserialize)]
pub(crate) struct ProposeBody {
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    work: Option<String>,
    #[serde(default)]
    expected: Option<Expected>,
    #[serde(default)]
    retire: bool,
    #[serde(default)]
    prediction: Option<Prediction>,
    #[serde(default)]
    options: Vec<Offer>,
    #[serde(default)]
    recommendation: Option<String>,
    #[serde(default)]
    paths: Vec<String>,
}

/// `POST /api/projects/{id}/next-actions/{action}/propose`:
/// `actions.propose`. The ticket is drafted and kept; nothing is posted.
pub(crate) async fn api_propose(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, action)): Path<(String, String)>,
    body: Option<axum::Json<ProposeBody>>,
) -> Response {
    if let Some(r) = crate::api::guard(&state, &headers) {
        return r;
    }
    let body = body.map(|b| b.0).unwrap_or_default();
    let writes = crate::learnings::may_write(&state, &headers);
    if body.prediction.is_some() && !writes {
        return crate::apierr::json(
            StatusCode::FORBIDDEN,
            "a prediction needs a token with the write scope; propose without it, or use one",
        );
    }
    let input = ProposeInput {
        project: id.clone(),
        id: action,
        note: body.note,
        title: body.title,
        work: body.work,
        expected: body.expected,
        retire: body.retire,
        prediction: body.prediction,
        options: body.options,
        recommendation: body.recommendation,
        paths: body.paths,
        host: crate::public_url(&headers),
        reader: !writes,
    };
    match cmd::Propose::run(&state, &Caller::default(), input).await {
        Ok(a) => {
            crate::privacy::audit(
                &state,
                &headers,
                Some(&id),
                "action.propose",
                &a.finding.title,
            );
            axum::Json(a).into_response()
        }
        Err(e) => failed(e),
    }
}
