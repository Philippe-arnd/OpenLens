//! Standing orders (#1090, D-234): the read route of the API, and the
//! dashboard forms that switch an order on, stop it and undo a run. The
//! forms are for an admin of every project signed in: a token is refused
//! here and again by the engine. Each change is written to the audit log.

use axum::extract::{Form, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use openlens_engine::commands::orders::{
    self as cmd, ListInput, OrderView, Reaction, RevokeInput, SetInput, UndoInput,
};
use openlens_engine::commands::{Caller, Command, Error, rules};
use openlens_engine::rules::State as RuleState;
use serde::Deserialize;

use crate::AppState;
use crate::web::html_page;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{project}/orders", get(api_list))
        .route("/p/{project}/orders", post(set))
        .route("/p/{project}/orders/{order}/revoke", post(revoke))
        .route("/p/{project}/orders/runs/{run}/undo", post(undo))
}

/// `GET /api/projects/{id}/orders`: `orders.list`.
async fn api_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Some(r) = crate::api::guard(&state, &headers) {
        return r;
    }
    let project = match crate::api::known_project(&state, &id).await {
        Ok(p) => p.id,
        Err(r) => return *r,
    };
    match cmd::List::run(&state, &Caller::default(), ListInput { project }).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => {
            let status = match e {
                Error::NotFound => StatusCode::NOT_FOUND,
                Error::Invalid(_) => StatusCode::UNPROCESSABLE_ENTITY,
                Error::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
                Error::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
            };
            crate::apierr::json(status, e)
        }
    }
}

/// The section of the Next actions page.
pub(crate) fn view(
    state: &AppState,
    headers: &HeaderMap,
    project: &str,
) -> Result<openlens_ui::OrdersView, Error> {
    let now = chrono::Utc::now().timestamp();
    let caller = crate::commands::caller(state, headers);
    let mut rules = Vec::new();
    for r in rules::list(state, project, now)? {
        if r.state == RuleState::Active {
            rules.push(openlens_ui::OrderRule {
                seen: cmd::seen(&r.rule)?,
                key: r.key,
                words: r.words,
            });
        }
    }
    Ok(openlens_ui::OrdersView {
        orders: cmd::list(&state.meta, project, now)?,
        rules,
        choices: cmd::choices(&state.meta, project)?,
        admin: cmd::signed_admin(&caller).is_ok(),
        unavailable: None,
    })
}

/// The caller, when they are an admin of every project signed in.
fn allowed(state: &AppState, headers: &HeaderMap) -> Result<Caller, Box<Response>> {
    let caller = crate::commands::caller(state, headers);
    match cmd::signed_admin(&caller) {
        Ok(()) => Ok(caller),
        Err(e) => Err(Box::new(html_page(
            StatusCode::FORBIDDEN,
            openlens_ui::message("Admins only", &e.to_string()),
        ))),
    }
}

fn done(
    state: &AppState,
    headers: &HeaderMap,
    project: &str,
    action: &str,
    r: Result<OrderView, Error>,
) -> Response {
    match r {
        Ok(o) => {
            let detail = format!("order {}: {}", o.id, o.words);
            crate::privacy::audit(state, headers, Some(project), action, &detail);
            Redirect::to(&format!(
                "/p/{}/actions#orders",
                openlens_ui::url_enc(project)
            ))
            .into_response()
        }
        Err(Error::NotFound) => html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        ),
        Err(e) => html_page(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Not done", &e.to_string()),
        ),
    }
}

/// The form of a new order. The rule comes with the fingerprint the
/// person saw, the act with its target.
#[derive(Deserialize)]
struct SetForm {
    rule: String,
    act: String,
    days: i64,
    max_runs: i64,
    #[serde(default)]
    note: String,
}

/// `POST /p/{id}/orders`: `orders.set`.
async fn set(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(project): Path<String>,
    Form(f): Form<SetForm>,
) -> Response {
    let caller = match allowed(&state, &headers) {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let (rule, seen) = f.rule.split_once(':').unwrap_or((&f.rule, ""));
    let (act, target) = f.act.split_once(':').unwrap_or((&f.act, ""));
    let Some(reaction) = Reaction::parse(act) else {
        return html_page(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Not done", "Choose what the order does."),
        );
    };
    let input = SetInput {
        project: project.clone(),
        rule: rule.to_owned(),
        reaction,
        target: target.to_owned(),
        days: f.days,
        max_runs: f.max_runs,
        note: f.note,
        rule_seen: seen.to_owned(),
    };
    let r = cmd::Set::run(&state, &caller, input).await;
    done(&state, &headers, &project, "orders.set", r)
}

/// `POST /p/{id}/orders/{order}/revoke`: `orders.revoke`.
async fn revoke(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, id)): Path<(String, String)>,
) -> Response {
    let caller = match allowed(&state, &headers) {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let input = RevokeInput {
        project: project.clone(),
        id,
    };
    let r = cmd::Revoke::run(&state, &caller, input).await;
    done(&state, &headers, &project, "orders.revoke", r)
}

/// `POST /p/{id}/orders/runs/{run}/undo`: `orders.undo`.
async fn undo(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((project, run)): Path<(String, i64)>,
) -> Response {
    let caller = match allowed(&state, &headers) {
        Ok(c) => c,
        Err(r) => return *r,
    };
    let input = UndoInput {
        project: project.clone(),
        run,
    };
    let r = cmd::Undo::run(&state, &caller, input).await;
    // A follow-up question back on asks its cohort at once.
    if r.as_ref()
        .is_ok_and(|o| o.reaction == Reaction::SurveyPause)
    {
        crate::cohorts::refresh(&state, &project).await;
    }
    done(&state, &headers, &project, "orders.undo", r)
}
