//! Goals on KPIs (#235): the Goals page, setting a goal from a suggested
//! target, deleting one, and the API for agents. The logic is the engine's
//! `goals.*` commands (#494); these handlers adapt them to forms, pages
//! and JSON.

use axum::Json;
use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use maud::Markup;
use openlens_engine::commands::goals::{self as cmd, NewGoal};
use openlens_engine::commands::{Caller, Command, Error, Host};
use openlens_engine::goals::Goal;
use openlens_ui::{FormErrors, GoalForm, RowActions};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;
use crate::auth;
use crate::web::html_page;

mod form;
pub(crate) use form::{change, create};

/// Hourly (#272): the engine's pass over the goals and objectives
/// ([`cmd::hourly`]). Breached guardrails become incidents, and close when
/// they recover.
pub(crate) async fn hourly(state: &AppState, p: &openlens_meta::Project) {
    let checks = match Box::pin(cmd::hourly(state, p)).await {
        Ok(checks) => checks,
        Err(err) => {
            tracing::warn!(project = %p.id, %err, "goals: not followed this hour");
            return;
        }
    };
    for c in checks {
        Box::pin(openlens_engine::commands::alerts::track(
            state, &p.id, &p.name, &c.rule, c.breached, &c.text, 0,
        ))
        .await;
    }
}

/// What the address of the Goals page asks for.
#[derive(Deserialize)]
pub(crate) struct PageQuery {
    /// `?confirm=remove&item=<id>`: the dialog that removes that goal or
    /// objective (#681).
    #[serde(default)]
    confirm: Option<String>,
    #[serde(default)]
    item: Option<String>,
    /// `?set=<kpi>`: the dialog that sets a goal, on that measure (#1338).
    #[serde(default)]
    set: Option<String>,
    /// `?change=<goal>`: the one that changes that goal.
    #[serde(default)]
    change: Option<String>,
}

/// `GET /p/{id}/goals`.
pub(crate) async fn page(
    crate::access::Signed(v): crate::access::Signed,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<PageQuery>,
) -> Response {
    let Some(p) = state.project(&id).await else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let caller = crate::commands::caller(&state, &headers);
    let input = cmd::ProjectInput {
        project: p.id.clone(),
    };
    let ev = match cmd::List::run(&state, &caller, input).await {
        Ok(ev) => ev,
        Err(e) => {
            let page = (StatusCode::BAD_REQUEST, "Can't show that");
            return crate::documents::failed_page(&state, &p.id, page, &e);
        }
    };
    let pending = openlens_ui::Pending::parse(q.confirm.as_deref(), q.item.as_deref());
    let form = (q.set.is_some() || q.change.is_some()).then(|| GoalForm {
        kpi: q.set.filter(|k| !k.is_empty()),
        change: q.change,
        ..GoalForm::default()
    });
    let reader = RowActions {
        me: Some((v.id.as_str(), v.admin)),
        pending: pending.as_ref(),
    };
    html_page(StatusCode::OK, shown(&p, &ev, form.as_ref(), reader))
}

/// The Goals page, with the dialog of `form` open.
fn shown(
    p: &openlens_meta::Project,
    ev: &cmd::Evaluated,
    form: Option<&GoalForm>,
    reader: RowActions<'_>,
) -> Markup {
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let deadline = (chrono::Utc::now() + chrono::Duration::days(90))
        .format("%Y-%m-%d")
        .to_string();
    openlens_ui::goals(&info, ev, &deadline, form, reader)
}

#[derive(Clone, Deserialize)]
pub(crate) struct NewObjective {
    title: String,
    #[serde(default)]
    goal1: String,
    #[serde(default)]
    goal2: String,
    #[serde(default)]
    goal3: String,
    end: String,
}

impl NewObjective {
    /// The refusal `e` on the field it is about, as far as its words say it,
    /// with what was typed.
    fn refused(&self, e: &Error) -> FormErrors {
        let said = e.to_string();
        let id = if said.starts_with("Say what the objective") {
            "objective-title"
        } else if said.starts_with("Pick one to three") {
            "objective-goal1"
        } else if said.starts_with("The period ends") {
            "objective-end"
        } else {
            ""
        };
        FormErrors::field(id, &said)
            .keep("objective-title", &self.title)
            .keep("objective-goal1", &self.goal1)
            .keep("objective-goal2", &self.goal2)
            .keep("objective-goal3", &self.goal3)
            .keep("objective-end", &self.end)
    }
}

/// `POST /p/{id}/objectives` (admins, #272): `goals.set_objective`.
pub(crate) async fn create_objective(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Form(f): Form<NewObjective>,
) -> Response {
    let typed = f.clone();
    let input = cmd::SetObjectiveInput {
        project: id,
        title: f.title,
        goals: vec![f.goal1, f.goal2, f.goal3],
        end: f.end,
    };
    let project = input.project.clone();
    match cmd::SetObjective::run(&state, &Caller::default(), input).await {
        Ok(o) => {
            let said = crate::audit_log::objective(&o);
            crate::privacy::audit(&state, &headers, Some(&project), "objective.set", &said);
            Redirect::to(&format!("/p/{project}/goals")).into_response()
        }
        Err(e) => {
            let form = GoalForm {
                objective: true,
                errors: typed.refused(&e),
                ..GoalForm::default()
            };
            let status = match e {
                Error::Invalid(_) | Error::NotFound => StatusCode::BAD_REQUEST,
                _ => StatusCode::SERVICE_UNAVAILABLE,
            };
            let m = match e {
                Error::NotFound => "No such project.".to_owned(),
                e => e.to_string(),
            };
            form::refused(&state, &headers, &project, (status, &form))
                .await
                .unwrap_or_else(|| {
                    html_page(status, openlens_ui::message("Can't set that objective", &m))
                })
        }
    }
}

/// The page shown when a goal or an objective is still there.
fn not_removed(e: &Error) -> Response {
    html_page(
        StatusCode::INTERNAL_SERVER_ERROR,
        openlens_ui::message("Not removed", &e.to_string()),
    )
}

/// `POST /p/{id}/objectives/{oid}/delete` (admins): `goals.delete_objective`,
/// once `remove` is typed in its dialog (#681).
pub(crate) async fn delete_objective(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, oid)): Path<(String, String)>,
    Form(f): Form<crate::explore::TypedConfirm>,
) -> Response {
    if let Some(no) = f.refused(openlens_ui::Confirm::Remove, "remove the objective") {
        return no;
    }
    let input = cmd::DeleteObjectiveInput {
        project: id.clone(),
        objective: oid.clone(),
    };
    if let Err(e) = cmd::DeleteObjective::run(&state, &Caller::default(), input).await {
        return not_removed(&e);
    }
    crate::privacy::audit(&state, &headers, Some(&id), "objective.remove", &oid);
    Redirect::to(&format!("/p/{id}/goals")).into_response()
}

/// `POST /p/{id}/goals/{gid}/delete` (admins): `goals.delete`, once
/// `remove` is typed in its dialog (#681).
pub(crate) async fn delete(
    _: crate::access::ProjectWrite,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, gid)): Path<(String, String)>,
    Form(f): Form<crate::explore::TypedConfirm>,
) -> Response {
    if let Some(no) = f.refused(openlens_ui::Confirm::Remove, "remove the goal") {
        return no;
    }
    let input = cmd::DeleteGoalInput {
        project: id.clone(),
        goal: gid.clone(),
    };
    if let Err(e) = cmd::Delete::run(&state, &Caller::default(), input).await {
        return not_removed(&e);
    }
    crate::privacy::audit(&state, &headers, Some(&id), "goal.remove", &gid);
    Redirect::to(&format!("/p/{id}/goals")).into_response()
}

/// `GET /api/projects/{id}/goals` (bearer): `goals.list`, every goal with
/// its current value, projection and status, and the suggested targets.
pub(crate) async fn api(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let input = cmd::ProjectInput { project: id };
    match cmd::List::run(&state, &Caller::default(), input).await {
        Ok(ev) => Json(ev).into_response(),
        Err(Error::NotFound) => crate::apierr::json(StatusCode::NOT_FOUND, "unknown project"),
        Err(e) => crate::apierr::json(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

/// Set a goal from the Ask chat once a person confirmed it (#244):
/// `goals.set`, the same checks as the page and the API.
pub(crate) async fn set_confirmed(
    state: &AppState,
    p: &openlens_meta::Project,
    kpi: &str,
    target: f64,
    deadline: &str,
) -> Result<Goal, String> {
    let input = cmd::SetGoalInput {
        project: p.id.clone(),
        goal: NewGoal {
            kpi: kpi.to_owned(),
            target,
            deadline: Some(deadline.to_owned()),
            releases: None,
            owner: String::new(),
            guardrails: Vec::new(),
        },
    };
    cmd::Set::run(state, &Caller::default(), input)
        .await
        .map_err(|e| e.to_string())
}

/// `POST /api/projects/{id}/goals` (bearer, #272): `goals.set`, with the
/// same checks as the page.
pub(crate) async fn api_set(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(g): Json<NewGoal>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let input = cmd::SetGoalInput {
        project: id.clone(),
        goal: g,
    };
    match cmd::Set::run(&state, &Caller::default(), input).await {
        Ok(goal) => {
            let said = crate::audit_log::goal(&goal);
            crate::privacy::audit(&state, &headers, Some(&id), "goal.set", &said);
            Json(json!({ "stored": true, "goal": goal })).into_response()
        }
        Err(e) => refused(&e),
    }
}

/// Why a goal was not stored, as the API says it.
fn refused(e: &Error) -> Response {
    let status = match e {
        Error::NotFound => return crate::apierr::json(StatusCode::NOT_FOUND, "unknown project"),
        Error::Unavailable(_) => StatusCode::BAD_REQUEST,
        Error::Invalid(_) => StatusCode::UNPROCESSABLE_ENTITY,
        Error::Storage(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    crate::apierr::json(status, e)
}

/// `PATCH /api/projects/{id}/goals/{goal}` (bearer, D-380): `goals.change`,
/// with the fields given; the others keep their value.
pub(crate) async fn api_change(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path((id, goal)): Path<(String, String)>,
    Json(change): Json<cmd::GoalChange>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let input = cmd::ChangeGoalInput {
        project: id.clone(),
        goal,
        change,
    };
    match cmd::ChangeGoal::run(&state, &Caller::default(), input).await {
        Ok(c) => {
            crate::privacy::audit(&state, &headers, Some(&id), "goal.change", &c.said);
            Json(json!({ "stored": true, "goal": c.goal })).into_response()
        }
        Err(e) => refused(&e),
    }
}
