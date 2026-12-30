//! People and data explorer (#222): a person's profile, a breakdown page,
//! and read-only SQL for admins. The page, export and REST adapters of the
//! engine's `explore.*` commands (#507, D-042), which hold the logic and
//! the SQL (`openlens_engine::commands::explore`).

use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use openlens_engine::commands::explore::{self as cmd, FilteredInput};
use openlens_engine::commands::{Caller, Command, Error, Host};
use serde::Deserialize;

use crate::AppState;
use crate::api::FilterQuery;
use crate::auth;
use crate::web::html_page;

mod accounts;
mod acquisition;
mod audience;
mod churn;
mod flows;
mod forms;
mod lifecycle;
mod live;
mod person;
mod quiet;
mod retention;
mod revenue;
pub(crate) mod sql;
mod visitors;

pub(crate) use accounts::accounts;
pub(crate) use acquisition::acquisition;
pub(crate) use audience::audience;
pub(crate) use churn::churn;
pub(crate) use flows::{api_flows, flows};
pub(crate) use forms::forms;
pub(crate) use live::live;
pub(crate) use person::person;
use quiet::quiet_of;
pub(crate) use quiet::{api_churn, make_audience, quiet_export};
pub(crate) use retention::retention;
pub(crate) use revenue::revenue;
pub(crate) use sql::{sql_page, sql_run};
pub(crate) use visitors::visitors;

async fn project(state: &AppState, id: &str) -> Option<openlens_meta::Project> {
    state.project(id).await
}

/// The input of a report over `f`.
fn filtered(p: &openlens_meta::Project, f: &openlens_engine::Filters) -> FilteredInput {
    FilteredInput {
        project: p.id.clone(),
        filters: f.clone(),
    }
}

/// The options of a page's filter bar, for a page that reads nothing else
/// from the board: computing one only for them cost the page a whole board
/// (its fixed windows are not those the board page keeps in the cache).
pub(crate) async fn filter_bar(
    state: &AppState,
    project: &str,
    f: &openlens_engine::Filters,
    map: Option<&openlens_featuremap::FeatureMap>,
) -> openlens_engine::Result<openlens_engine::Board> {
    let mut b = openlens_engine::filter_options(&state.query, project, f, map).await?;
    crate::environments::offer(state, project, &mut b, &f.environment).await;
    Ok(b)
}

/// The environments of a [`filter_bar`], without the roles and the releases
/// that take queries: for a page that offers nothing else.
pub(crate) async fn environments(
    state: &AppState,
    project: &str,
    asked: &str,
) -> openlens_engine::Result<Vec<String>> {
    let mut b = openlens_engine::Board {
        environments: state.query.raw_summary(project).await?.environments,
        ..openlens_engine::Board::default()
    };
    crate::environments::offer(state, project, &mut b, asked).await;
    Ok(b.environments)
}

/// The value of a page's `block`, none when it could not be read: the page
/// says so in its place and shows the others (#1198). Why is in the log.
fn block<T, E: std::fmt::Display>(project: &str, block: &str, r: Result<T, E>) -> Option<T> {
    r.inspect_err(|err| tracing::warn!(project, block, %err, "page block not read"))
        .ok()
}

/// The page shown when a report cannot be computed.
fn cant_show(e: &str) -> Response {
    html_page(
        StatusCode::BAD_REQUEST,
        openlens_ui::message("Can't show that", e),
    )
}

fn not_found(what: &str) -> Response {
    html_page(
        StatusCode::NOT_FOUND,
        openlens_ui::message("Not found", what),
    )
}

/// `?confirm=<action>`: the destructive action whose dialog the page
/// opens (#545). Only the known names count; anything else is ignored.
/// With `&item=<id>`, the action is on one row of a list page (#681).
#[derive(Deserialize, Default)]
pub(crate) struct ConfirmQuery {
    #[serde(default)]
    confirm: Option<String>,
    #[serde(default)]
    item: Option<String>,
}

impl ConfirmQuery {
    pub(crate) fn action(&self) -> Option<openlens_ui::Confirm> {
        openlens_ui::Confirm::parse(self.confirm.as_deref())
    }

    /// The row action asked to confirm, if any.
    pub(crate) fn pending(&self) -> Option<openlens_ui::Pending> {
        openlens_ui::Pending::parse(self.confirm.as_deref(), self.item.as_deref())
    }
}

/// The field of a destructive form whose dialog asks to type the
/// action's own name (`delete`, `remove`, `revoke`, `rotate`, #681).
#[derive(Deserialize, Default)]
pub(crate) struct TypedConfirm {
    #[serde(default)]
    confirm: String,
}

impl TypedConfirm {
    /// `None` when `action`'s name was typed; otherwise the refusal: a
    /// destructive form acts only once confirmed in its dialog.
    pub(crate) fn refused(&self, action: openlens_ui::Confirm, what: &str) -> Option<Response> {
        (!action.typed(&self.confirm)).then(|| {
            html_page(
                StatusCode::BAD_REQUEST,
                openlens_ui::message(
                    "Not confirmed",
                    &format!("Type {} in the confirmation to {what}.", action.as_str()),
                ),
            )
        })
    }
}

#[derive(Deserialize)]
pub(crate) struct BreakdownQuery {
    #[serde(flatten)]
    f: FilterQuery,
    by: Option<String>,
}

/// `GET /p/{id}/breakdown?by=role|plan|account|environment|release|page|feature`.
pub(crate) async fn breakdown(
    _: crate::access::Session,
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let Some(p) = project(&state, &id).await else {
        return not_found("No such project.");
    };
    let Ok(q) = serde_urlencoded::from_str::<BreakdownQuery>(&raw.unwrap_or_default()) else {
        return not_found("Unreadable filters.");
    };
    let by = q.by.unwrap_or_else(|| "role".into());
    let f = q.f.filters(&auth::tz_for(&state, &headers));
    let map = crate::load_map(&state, &p.id).await;
    let input = cmd::BreakdownInput {
        project: p.id.clone(),
        filters: f.clone(),
        by: by.clone(),
    };
    let caller = Caller::default();
    let (b, rows) = tokio::join!(
        filter_bar(&state, &p.id, &f, map.as_ref().map(|(m, _)| m)),
        cmd::Breakdown::run(&state, &caller, input)
    );
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    match (b, rows) {
        (Ok(b), Ok(rows)) => html_page(
            StatusCode::OK,
            openlens_ui::breakdown(&info, &b, &f, &by, &rows),
        ),
        (Err(e), _) => cant_show(&e.to_string()),
        (_, Err(e)) => cant_show(&e.to_string()),
    }
}

/// The filter bar of the shell of a page at `path`, with its own query.
fn bar_of<'a>(
    filters: &'a openlens_engine::Filters,
    path: &'a str,
    page: &'a [(&'a str, &'a str)],
) -> openlens_ui::ShellFilters<'a> {
    openlens_ui::ShellFilters {
        filters,
        path,
        page,
        with_period: false,
    }
}

/// The shell of the page `title` of `p` with a waiting panel saying
/// `doing`, sent first when the page is slow (#686).
fn waiting(
    p: &openlens_meta::Project,
    title: &str,
    doing: &str,
    bar: &openlens_ui::ShellFilters<'_>,
) -> maud::Markup {
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    openlens_ui::waiting_shell(title, &info, doing, None, bar)
}

/// `GET /api/projects/{id}/vitals` (#408): every Web Vital explained, for
/// agents (the `vitals` MCP tool).
pub(crate) async fn api_vitals(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<crate::api::FilterQuery>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    let Some(p) = project(&state, &id).await else {
        return crate::apierr::json(StatusCode::NOT_FOUND, "unknown project");
    };
    let f = q.filters("UTC");
    match cmd::Vitals::run(&state, &Caller::default(), filtered(&p, &f)).await {
        Ok(v) => axum::Json(serde_json::json!({ "filters": f, "vitals": v })).into_response(),
        Err(Error::NotFound) => crate::apierr::json(StatusCode::NOT_FOUND, "unknown project"),
        Err(e) => crate::apierr::json(StatusCode::BAD_REQUEST, e.to_string()),
    }
}
