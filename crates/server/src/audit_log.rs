//! The audit log as a page, as CSV and over the API (`audit.list`, #1414),
//! and what an entry says of the values that were set. A detail holds no
//! secret, no address with a key in it, and no id of an app's user.

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use openlens_engine::commands::alerts::Settings;
use openlens_engine::commands::audit::{Entry, List, ListInput};
use openlens_engine::commands::{Caller, Command as _, Error};

use crate::AppState;
use crate::web::html_page;

/// What the audit log says when it cannot be read: it does not look like a
/// log where nothing happened (#1277).
const UNREAD: &str = "The audit log could not be read now";

fn when(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0).map_or_else(String::new, |t| {
        t.format("%Y-%m-%d %H:%M:%S UTC").to_string()
    })
}

/// The answer to a page that could not be made.
fn failed(e: &Error) -> Response {
    let (status, title) = match e {
        Error::Invalid(_) => (StatusCode::BAD_REQUEST, "The audit log was not read"),
        _ => (StatusCode::SERVICE_UNAVAILABLE, UNREAD),
    };
    html_page(status, openlens_ui::message(title, &e.to_string()))
}

/// Entries of the page, and how many more each *Show more* adds.
const STEP: usize = 100;

/// `GET /audit[?text=…&project=…&actor=…]` (admins).
pub(crate) async fn page(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(mut input): Query<ListInput>,
) -> Response {
    use openlens_engine::commands::audit::PAGE_MAX;
    use openlens_ui::AuditMore;
    let limit = input.limit.unwrap_or(STEP);
    input.limit = Some(limit);
    let log = match List::run(&state, &Caller::default(), input.clone()).await {
        Ok(log) => log,
        Err(e) => return failed(&e),
    };
    let read = state
        .meta
        .projects()
        .and_then(|p| Ok((p, state.meta.users()?)));
    let (projects, users) = match read {
        Ok(read) => read,
        Err(e) => return failed(&Error::Storage(e.to_string())),
    };
    let more = match log.before {
        None => AuditMore::No,
        Some(last) if limit >= PAGE_MAX => AuditMore::Before(last),
        Some(_) => AuditMore::Limit((limit + STEP).min(PAGE_MAX)),
    };
    let person = |u: openlens_meta::User| {
        let name = u.name.filter(|n| !n.is_empty());
        (u.email.clone(), name.unwrap_or(u.email))
    };
    let view = openlens_ui::AuditView {
        entries: log.audit,
        filters: openlens_ui::AuditFilters {
            text: input.text,
            project: input.project,
            actor: input.actor,
        },
        projects: projects.into_iter().map(|p| (p.id, p.name)).collect(),
        people: users.into_iter().map(person).collect(),
        more,
        tz: crate::auth::tz_for(&state, &headers),
    };
    html_page(StatusCode::OK, openlens_ui::audit(&view))
}

/// `GET /api/audit` (bearer): `audit.list`.
pub(crate) async fn api(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(input): Query<ListInput>,
) -> Response {
    if !crate::auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    match List::run(&state, &Caller::default(), input).await {
        Ok(page) => Json(page).into_response(),
        Err(Error::Invalid(why)) => crate::apierr::json(StatusCode::BAD_REQUEST, why),
        Err(e) => {
            let why = format!("{UNREAD}: {e}");
            crate::apierr::json(StatusCode::SERVICE_UNAVAILABLE, why)
        }
    }
}

/// One line of the CSV. Its texts are texts for a spreadsheet, never
/// formulas.
fn line(e: &Entry) -> String {
    let cell = crate::explore::sql::csv_cell;
    let project = e.project.as_deref().unwrap_or("");
    format!(
        "{},{},{},{},{}\n",
        when(e.at),
        cell(&e.actor),
        cell(project),
        cell(&e.action),
        cell(&e.detail)
    )
}

/// `GET /audit.csv` (admins): every entry the same filters keep, newest
/// first.
pub(crate) async fn csv(
    _: crate::access::Admin,
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(mut input): Query<ListInput>,
) -> Response {
    let mut out = String::from("time,actor,project,code,detail\n");
    let mut entries = 0;
    input.limit = None;
    loop {
        let page = match List::run(&state, &Caller::default(), input.clone()).await {
            Ok(page) => page,
            Err(e) => return failed(&e),
        };
        entries += page.audit.len();
        for e in &page.audit {
            out.push_str(&line(e));
        }
        input.before = page.before;
        if input.before.is_none() {
            break;
        }
    }
    let said = format!("{entries} entries");
    crate::privacy::audit(&state, &headers, None, "audit.export", &said);
    (
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/csv; charset=utf-8"),
            ),
            (
                header::CONTENT_DISPOSITION,
                HeaderValue::from_static("attachment; filename=\"openlens-audit.csv\""),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        out,
    )
        .into_response()
}

fn on(v: bool) -> &'static str {
    if v { "on" } else { "off" }
}

/// The alert settings. The path of the health check is left out: some hold a
/// key.
pub(crate) fn alerts(s: &Settings) -> String {
    let quiet = s.quiet.map_or_else(
        || "none".to_owned(),
        |(from, to)| format!("{from}:00 to {to}:00 UTC"),
    );
    format!(
        "app down {}, wait {} min, certificate {}, availability target {}, email {}, quiet hours {quiet}",
        on(s.down),
        s.down_wait,
        on(s.cert),
        on(s.budget_spent),
        on(s.email)
    )
}

/// A goal just set. Its owner is a free text about a person: left out.
pub(crate) fn goal(g: &openlens_engine::goals::Goal) -> String {
    let guards: Vec<String> = g
        .guardrails
        .iter()
        .map(|r| format!("{} {}", r.kpi, r.limit))
        .collect();
    let guards = if guards.is_empty() {
        String::new()
    } else {
        format!(", guardrails {}", guards.join(", "))
    };
    format!("{} to {} by {}{guards}", g.kpi, g.target, g.deadline)
}

/// An objective just set.
pub(crate) fn objective(o: &openlens_engine::goals::Objective) -> String {
    format!("{}, until {}", o.title, o.end)
}

/// The plan of the backups.
pub(crate) fn backups(p: &crate::backups::Plan) -> String {
    let when = match p.schedule.as_str() {
        "daily" => format!("daily at {}:00 UTC", p.hour),
        "weekly" => format!("weekly on day {} at {}:00 UTC", p.weekday, p.hour),
        other => return other.to_owned(),
    };
    let folder = if p.dir.is_empty() {
        "the default folder"
    } else {
        "a folder of its own"
    };
    let s3 = on(p.to_s3);
    format!("{when}, keep {}, in {folder}, copy to S3 {s3}", p.keep)
}

/// What a member of the team may open.
pub(crate) fn access(u: &openlens_meta::User) -> String {
    let projects = match u.projects.as_deref() {
        None => "every project".to_owned(),
        Some([]) => "no project".to_owned(),
        Some(list) => format!("projects {}", list.join(", ")),
    };
    format!("{}, {}, {projects}", u.email, u.role)
}

/// The AI provider and its models. The address is left out: it can hold a
/// key.
pub(crate) fn ai(provider: &str, model: &str, fast: &str) -> String {
    if provider.is_empty() {
        return "off".to_owned();
    }
    let mut said = provider.to_owned();
    for (what, name) in [("model", model), ("fast model", fast)] {
        if !name.is_empty() {
            said.push_str(&format!(", {what} {name}"));
        }
    }
    said
}

/// Record a test message sent on every channel of a project.
pub(crate) fn tested_all(state: &AppState, headers: &HeaderMap, project: &str, sent: usize) {
    if sent > 0 {
        let said = format!("every channel ({sent})");
        let code = crate::alert_channels::TESTED;
        crate::privacy::audit(state, headers, Some(project), code, &said);
    }
}
