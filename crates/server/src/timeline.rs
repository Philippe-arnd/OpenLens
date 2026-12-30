//! The timeline of changes (#267): releases (first seen), flag and survey
//! changes and feature map pushes (from the audit log), alerts (incidents)
//! and notes anyone signed in can add. Shown as markers on the active
//! users chart and on one page.

use axum::Json;
use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;
use crate::auth;
use crate::web::html_page;

/// The audit entries shown, each worded in [`collect`].
const CHANGES: [&str; 7] = [
    "flag.save",
    "flag.delete",
    "survey.save",
    "survey.delete",
    "feature_map.save",
    "goal.set",
    "goal.change",
];

/// Everything that happened since `days` ago, newest first, on the days of
/// the zone `tz`: the reader's, or UTC for the API (D-137). The releases
/// come with their first day in that zone. An error when a part cannot be
/// read: that is not a quiet project.
pub(crate) fn collect(
    state: &AppState,
    project: &str,
    releases: &[(String, String)],
    days: i64,
    tz: &str,
) -> openlens_meta::Result<Vec<openlens_ui::Mark>> {
    let now = chrono::Utc::now();
    let since = now.timestamp() - days * 86400;
    let zone = tz.parse::<chrono_tz::Tz>().unwrap_or(chrono_tz::UTC);
    let day_of = |t: i64| {
        chrono::DateTime::from_timestamp(t, 0).map_or_else(String::new, |d| {
            d.with_timezone(&zone).format("%Y-%m-%d").to_string()
        })
    };
    let since_day = day_of(since);
    let mut out: Vec<openlens_ui::Mark> = Vec::new();
    for (release, first) in releases {
        let d = first.get(..10).unwrap_or(first).to_owned();
        if d >= since_day {
            out.push(openlens_ui::Mark {
                day: d,
                kind: "release".into(),
                text: format!("Release {release} first seen"),
                id: None,
                by: None,
                author_id: None,
            });
        }
    }
    for (at, actor, _, action, detail) in state.meta.project_audit_of(project, since, &CHANGES)? {
        let text = match action.as_str() {
            // `beta: 50% to 100%` says what changed, `beta` nothing of it.
            "flag.save" => match detail.split_once(": ") {
                Some((flag, what)) => format!("Flag {flag} changed: {what}"),
                None => format!("Flag {detail} changed"),
            },
            "flag.delete" => "A flag was deleted".to_owned(),
            "survey.save" => format!("Survey {detail} changed"),
            "survey.delete" => "A survey was deleted".to_owned(),
            "feature_map.save" => format!("Feature map {detail}"),
            "goal.set" => "A goal was set".to_owned(),
            "goal.change" => "A goal was changed".to_owned(),
            _ => continue,
        };
        out.push(openlens_ui::Mark {
            day: day_of(at),
            kind: "change".into(),
            text,
            id: None,
            by: Some(actor),
            author_id: None,
        });
    }
    for (rule, start, end, cause, _) in state.meta.incidents(project, since)? {
        let what = incident_words(&rule);
        let mins = (end.unwrap_or(now.timestamp()) - start).max(0) / 60;
        let text = format!(
            "{what}: {}{}",
            cause.chars().take(140).collect::<String>(),
            if end.is_some() && rule != "down" && rule != "traffic" {
                String::new()
            } else {
                format!(" ({mins} min)")
            }
        );
        out.push(openlens_ui::Mark {
            day: day_of(start),
            kind: "alert".into(),
            text,
            id: None,
            by: None,
            author_id: None,
        });
    }
    for (id, day, author, author_id, body) in state.meta.notes(project, &since_day)? {
        out.push(openlens_ui::Mark {
            day,
            kind: "note".into(),
            text: body,
            id: Some(id),
            by: Some(author),
            author_id: Some(author_id),
        });
    }
    out.sort_by(|a, b| b.day.cmp(&a.day).then(a.kind.cmp(&b.kind)));
    Ok(out)
}

/// [`collect`], for what has no way to say that it could not be read:
/// nothing then, and a line in the log.
pub(crate) fn collect_or_none(
    state: &AppState,
    project: &str,
    releases: &[(String, String)],
    days: i64,
    tz: &str,
) -> Vec<openlens_ui::Mark> {
    collect(state, project, releases, days, tz)
        .inspect_err(|err| tracing::warn!(project, %err, "timeline not read"))
        .unwrap_or_default()
}

/// What says that the timeline is not known.
const UNREAD: &str = "The timeline could not be read now";

/// `GET /p/{id}/timeline` (`?confirm=delete&item=<note>`: the dialog that
/// deletes that note, #681).
pub(crate) async fn page(
    crate::access::Signed(v): crate::access::Signed,
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<crate::explore::ConfirmQuery>,
) -> Response {
    let Ok(Some(p)) = state.meta.project(&id) else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    let map = crate::load_map(&state, &p.id).await;
    // Days in the reader's zone (D-137).
    let f = openlens_engine::Filters {
        tz: crate::auth::tz_for(&state, &headers),
        ..openlens_engine::Filters::default()
    };
    // Without them, the rest still shows, and the page says it.
    let releases: Option<Vec<(String, String)>> =
        crate::boards::board(&state, &p.id, &f, map.as_ref().map(|(m, v)| (m, *v)))
            .await
            .map(|b| {
                b.newest_releases
                    .iter()
                    .map(|r| (r.release.clone(), r.first_seen.clone()))
                    .collect()
            })
            .inspect_err(|err| tracing::warn!(project = %p.id, %err, "releases not read"))
            .ok();
    let unread = releases.is_none();
    let releases = releases.unwrap_or_default();
    let marks = match collect(&state, &p.id, &releases, 90, &f.tz) {
        Ok(m) => m,
        Err(e) => {
            return html_page(
                StatusCode::SERVICE_UNAVAILABLE,
                openlens_ui::message(UNREAD, &e.to_string()),
            );
        }
    };
    let info = openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    };
    let zone = f.tz.parse::<chrono_tz::Tz>().unwrap_or(chrono_tz::UTC);
    let today = chrono::Utc::now().with_timezone(&zone);
    let today = today.format("%Y-%m-%d").to_string();
    html_page(
        StatusCode::OK,
        openlens_ui::timeline(
            &info,
            &marks,
            unread,
            &v.id,
            v.admin,
            &today,
            q.pending().as_ref(),
        ),
    )
}

#[derive(Deserialize)]
pub(crate) struct NoteForm {
    day: String,
    body: String,
}

fn author(state: &AppState, v: &auth::Viewer) -> String {
    if v.id == auth::OWNER {
        return "owner".into();
    }
    state
        .meta
        .user(&v.id)
        .ok()
        .flatten()
        .map_or_else(|| v.id.clone(), |u| u.name.unwrap_or(u.email))
}

/// `POST /p/{id}/timeline` (anyone signed in): add a note.
pub(crate) async fn add(
    crate::access::Signed(v): crate::access::Signed,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Form(f): Form<NoteForm>,
) -> Response {
    match state
        .meta
        .add_note(&id, f.day.trim(), &v.id, &author(&state, &v), &f.body)
    {
        Ok(_) => Redirect::to(&format!("/p/{id}/timeline")).into_response(),
        Err(e) => html_page(
            StatusCode::BAD_REQUEST,
            openlens_ui::message("Can't add that note", &e.to_string()),
        ),
    }
}

/// `POST /p/{id}/timeline/{nid}/delete`: its author or an admin, once
/// `delete` is typed in its dialog (#681).
pub(crate) async fn delete(
    crate::access::Signed(v): crate::access::Signed,
    State(state): State<AppState>,
    Path((id, nid)): Path<(String, i64)>,
    Form(f): Form<crate::explore::TypedConfirm>,
) -> Response {
    if let Some(no) = f.refused(openlens_ui::Confirm::Delete, "delete the note") {
        return no;
    }
    match state.meta.delete_note(&id, nid, &v.id, v.admin) {
        Ok(true) => Redirect::to(&format!("/p/{id}/timeline")).into_response(),
        Err(e) => html_page(
            StatusCode::SERVICE_UNAVAILABLE,
            openlens_ui::message("The note could not be deleted now", &e.to_string()),
        ),
        Ok(false) => html_page(
            StatusCode::FORBIDDEN,
            openlens_ui::message(
                "Not yours",
                "Only its author or an admin can delete a note.",
            ),
        ),
    }
}

#[derive(Deserialize)]
pub(crate) struct ApiNote {
    /// YYYY-MM-DD (default today).
    #[serde(default)]
    day: Option<String>,
    body: String,
}

/// `GET /api/projects/{id}/timeline` (bearer).
pub(crate) async fn api_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    if let Err(r) = crate::api::known_project(&state, &id).await {
        return *r;
    }
    let marks = match collect(&state, &id, &[], 90, "UTC") {
        Ok(m) => m,
        Err(e) => {
            return crate::apierr::json(StatusCode::SERVICE_UNAVAILABLE, format!("{UNREAD}: {e}"));
        }
    };
    Json(json!({ "timeline": marks.iter().map(|m| json!({ "day": m.day, "kind": m.kind, "text": m.text })).collect::<Vec<_>>() })).into_response()
}

/// `POST /api/projects/{id}/timeline` with `{day?, body}` (bearer): a note
/// from an agent (for example right after a deploy).
pub(crate) async fn api_add(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(b): Json<ApiNote>,
) -> Response {
    if !auth::has_bearer(&state, &headers) {
        return crate::apierr::json(StatusCode::UNAUTHORIZED, "admin bearer token required");
    }
    if let Err(r) = crate::api::known_project(&state, &id).await {
        return *r;
    }
    let day = b
        .day
        .unwrap_or_else(|| chrono::Utc::now().format("%Y-%m-%d").to_string());
    match state
        .meta
        .add_note(&id, &day, "api", "agent (api)", &b.body)
    {
        Ok(n) => (StatusCode::CREATED, Json(json!({ "id": n, "day": day }))).into_response(),
        Err(e) => crate::apierr::json(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

/// What an incident rule is, at the start of its entry.
fn incident_words(rule: &str) -> &'static str {
    match rule {
        "down" => "App down",
        "traffic" => "Traffic stopped",
        "cert" | "cert_expired" => "Certificate",
        r if r.starts_with("error:") => "New error",
        r if r.starts_with("rule:") => "Alert rule",
        r if r.starts_with("budget_") => "Error budget",
        r if r.starts_with("job:") => "Job",
        r if r.starts_with("env:") => "Environment check",
        _ => "Regression",
    }
}

#[cfg(test)]
mod tests {
    use super::incident_words;

    #[test]
    fn only_a_guardrail_is_a_regression() {
        let regression = incident_words("guardrail:bounce_rate");
        for rule in [
            "cert",
            "cert_expired",
            "budget_spent",
            "job:nightly:failed",
            "env:staging:down",
        ] {
            assert_ne!(incident_words(rule), regression, "{rule}");
        }
    }
}
