//! The timeline of changes (#267): releases (first seen), flag and survey
//! changes and feature map pushes (from the audit log), alerts (incidents)
//! and notes anyone signed in can add. Shown as markers on the active
//! users chart and on one page.
//!
//! The page and the API ([`entries`]) also have the rollbacks, and one entry
//! for the goals that one person set on one day (#1380). The markers of the
//! board ([`collect`]) do not.

use axum::Json;
use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use openlens_engine::commands::releases::Shipped;
use openlens_ui::{Mark, What, release_link, url_enc};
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
) -> openlens_meta::Result<Vec<Mark>> {
    let now = chrono::Utc::now();
    let since = now.timestamp() - days * 86400;
    let zone = tz.parse::<chrono_tz::Tz>().unwrap_or(chrono_tz::UTC);
    let day_of = |t: i64| {
        chrono::DateTime::from_timestamp(t, 0).map_or_else(String::new, |d| {
            d.with_timezone(&zone).format("%Y-%m-%d").to_string()
        })
    };
    let since_day = day_of(since);
    let mut out: Vec<Mark> = Vec::new();
    for (release, first) in releases {
        let d = first.get(..10).unwrap_or(first).to_owned();
        if d >= since_day {
            out.push(Mark {
                day: d,
                kind: "release".into(),
                text: format!("Release {release} first seen"),
                what: What::Release,
                link: Some(release_link(project, release)),
                release: Some(release.clone()),
                ..Mark::default()
            });
        }
    }
    // A flag deleted since has no page of its own any more.
    let flags = flag_keys(state, project)?;
    for (at, actor, _, action, detail) in state.meta.project_audit_of(project, since, &CHANGES)? {
        let page = |page: &str| format!("/p/{}/{page}", url_enc(project));
        let (what, text, link) = match action.as_str() {
            "flag.save" => {
                // `beta: 50% to 100%` says what changed, `beta` nothing of it.
                let (key, text) = match detail.split_once(": ") {
                    Some((key, what)) => (key, format!("Flag {key} changed: {what}")),
                    None => (detail.as_str(), format!("Flag {detail} changed")),
                };
                let to = if flags.iter().any(|f| f == key) {
                    format!("flags-edit?key={}", url_enc(key))
                } else {
                    "flags".to_owned()
                };
                (What::Flag, text, page(&to))
            }
            "flag.delete" => (What::Flag, "A flag was deleted".to_owned(), page("flags")),
            "survey.save" => {
                let text = format!("Survey {detail} changed");
                (What::Survey, text, page("surveys"))
            }
            "survey.delete" => {
                let text = "A survey was deleted".to_owned();
                (What::Survey, text, page("surveys"))
            }
            "feature_map.save" => {
                let version = detail.strip_prefix("version ");
                let to = version.map(|v| format!("map?v={}", url_enc(v)));
                let to = page(to.as_deref().unwrap_or("map"));
                (What::Map, format!("Feature map {detail}"), to)
            }
            "goal.set" => (What::Goal, GOAL_SET.to_owned(), page("goals")),
            "goal.change" => (What::Goal, "A goal was changed".to_owned(), page("goals")),
            _ => continue,
        };
        out.push(Mark {
            day: day_of(at),
            kind: "change".into(),
            text,
            by: Some(actor),
            what,
            link: Some(link),
            ..Mark::default()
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
        out.push(Mark {
            day: day_of(start),
            kind: "alert".into(),
            text,
            what: What::Alert,
            ends: end.map(day_of),
            open: end.is_none(),
            link: incident_page(&rule).map(|to| format!("/p/{}/{to}", url_enc(project))),
            rule: Some(rule),
            ..Mark::default()
        });
    }
    for (id, day, author, author_id, body) in state.meta.notes(project, &since_day)? {
        out.push(Mark {
            day,
            kind: "note".into(),
            text: body,
            id: Some(id),
            by: Some(author),
            author_id: Some(author_id),
            ..Mark::default()
        });
    }
    newest_first(&mut out);
    Ok(out)
}

/// The timeline of the page and the API: [`collect`] over 90 days with the
/// rollbacks of `shipped`, and the goals that one person set on one day as
/// one entry with their number.
fn entries(
    state: &AppState,
    project: &str,
    shipped: &Shipped,
    tz: &str,
) -> openlens_meta::Result<Vec<Mark>> {
    let mut out = collect(state, project, &shipped.releases, 90, tz)?;
    for m in &mut out {
        let counts = m.release.as_ref().and_then(|r| shipped.changes.get(r));
        m.better_worse = counts.copied();
    }
    out.extend(shipped.rollbacks.iter().map(|r| Mark {
        day: r.day.clone(),
        kind: "release".into(),
        text: format!("Release {} rolled back to {}", r.release, r.back_to),
        what: What::Rollback,
        link: Some(release_link(project, &r.release)),
        ..Mark::default()
    }));
    let mut out = goals_together(out);
    newest_first(&mut out);
    Ok(out)
}

/// `marks` with one entry for the goals that one person set on one day.
fn goals_together(marks: Vec<Mark>) -> Vec<Mark> {
    let is_set = |m: &Mark| m.what == What::Goal && (m.text == GOAL_SET || m.count.is_some());
    let mut out: Vec<Mark> = Vec::with_capacity(marks.len());
    for m in marks {
        let same = out
            .iter_mut()
            .filter(|_| is_set(&m))
            .find(|o| is_set(o) && (&o.day, &o.by) == (&m.day, &m.by));
        if let Some(first) = same {
            let n = first.count.unwrap_or(1) + 1;
            first.count = Some(n);
            first.text = format!("{n} goals were set");
        } else {
            out.push(m);
        }
    }
    out
}

/// The latest day first, and a day's entries by kind.
fn newest_first(marks: &mut [Mark]) {
    marks.sort_by(|a, b| b.day.cmp(&a.day).then(a.kind.cmp(&b.kind)));
}

/// The keys of the flags of `project`.
fn flag_keys(state: &AppState, project: &str) -> openlens_meta::Result<Vec<String>> {
    let key = |flag: String| {
        let flag: serde_json::Value = serde_json::from_str(&flag).ok()?;
        Some(flag.get("key")?.as_str()?.to_owned())
    };
    Ok(state
        .meta
        .flags(project)?
        .into_iter()
        .filter_map(key)
        .collect())
}

/// The releases of the timeline, days in `tz`: none when they could not be
/// read, and a line in the log.
async fn shipped(state: &AppState, project: &str, tz: &str) -> Option<Shipped> {
    openlens_engine::commands::releases::shipped(state, project, tz)
        .await
        .inspect_err(|err| tracing::warn!(project, %err, "releases not read"))
        .ok()
}

/// [`collect`], for what has no way to say that it could not be read:
/// nothing then, and a line in the log.
pub(crate) fn collect_or_none(
    state: &AppState,
    project: &str,
    releases: &[(String, String)],
    days: i64,
    tz: &str,
) -> Vec<Mark> {
    collect(state, project, releases, days, tz)
        .inspect_err(|err| tracing::warn!(project, %err, "timeline not read"))
        .unwrap_or_default()
}

/// The newest releases a visit remembers.
const VISITED: usize = 5;

/// What changed in production since the visit of `user` before this one,
/// which is recorded (#1060, D-168): the releases, the goals reached and the
/// findings. It reads what is stored, and counts nothing.
fn visited(
    state: &AppState,
    project: &str,
    user: &str,
    shipped: &Shipped,
) -> Option<openlens_engine::board_visit::SinceVisit> {
    let newest = shipped.releases.iter().take(VISITED);
    let marker = |(release, first): &(String, String)| openlens_engine::ReleaseMarker {
        release: release.clone(),
        first_seen: first.clone(),
    };
    let mut b = openlens_engine::Board {
        newest_releases: newest.map(marker).collect(),
        ..openlens_engine::Board::default()
    };
    b.in_flight = openlens_engine::commands::in_flight::in_flight(&state.meta, project);
    let production = openlens_engine::releases::PRODUCTION;
    b.read_findings(&state.meta, project, production, "UTC");
    let who = (user, project, production);
    openlens_engine::board_visit::visit(&state.meta, who, &b, chrono::Utc::now())
        .inspect_err(|err| tracing::warn!(project, %err, "visit not recorded"))
        .ok()
        .flatten()
}

/// The entry of a goal that was set.
const GOAL_SET: &str = "A goal was set";

/// What says that the timeline is not known.
const UNREAD: &str = "The timeline could not be read now";

/// What the list is asked: `show=` (a kind of entry) and `days=`.
#[derive(Deserialize, Default)]
pub(crate) struct ListQuery {
    show: Option<String>,
    days: Option<String>,
}

/// `GET /p/{id}/timeline` (`?confirm=delete&item=<note>`: the dialog that
/// deletes that note, #681).
pub(crate) async fn page(
    crate::access::Signed(v): crate::access::Signed,
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<crate::explore::ConfirmQuery>,
    Query(list): Query<ListQuery>,
) -> Response {
    let Ok(Some(p)) = state.meta.project(&id) else {
        return html_page(
            StatusCode::NOT_FOUND,
            openlens_ui::message("Not found", "No such project."),
        );
    };
    // Days in the reader's zone (D-137).
    let tz = crate::auth::tz_for(&state, &headers);
    // Without them, the rest still shows, and the page says it.
    let releases = shipped(&state, &p.id, &tz).await;
    let unread = releases.is_none();
    let releases = releases.unwrap_or_default();
    // Releases that are not read are not new ones: the visit waits.
    let since = (!unread)
        .then(|| visited(&state, &p.id, &v.id, &releases))
        .flatten();
    let marks = match entries(&state, &p.id, &releases, &tz) {
        Ok(m) => m,
        Err(e) => {
            return html_page(
                StatusCode::SERVICE_UNAVAILABLE,
                openlens_ui::message(UNREAD, &e.to_string()),
            );
        }
    };
    let zone = tz.parse::<chrono_tz::Tz>().unwrap_or(chrono_tz::UTC);
    let today = chrono::Utc::now().with_timezone(&zone);
    let today = today.format("%Y-%m-%d").to_string();
    let home = people(&state, &p.id, &tz).await;
    html_page(
        StatusCode::OK,
        openlens_ui::timeline(
            &info(&p),
            &openlens_ui::TimelineView {
                marks: &marks,
                releases_unread: unread,
                home: &home,
                since: since.as_ref().map(|s| (s, tz.as_str())),
                show: openlens_ui::TimelineShow::parse(list.show.as_deref()),
                days: openlens_ui::timeline_days(list.days.as_deref()),
                me: &v.id,
                admin: v.admin,
                today: &today,
                pending: q.pending().as_ref(),
            },
        ),
    )
}

fn info(p: &openlens_meta::Project) -> openlens_ui::ProjectInfo<'_> {
    openlens_ui::ProjectInfo {
        id: &p.id,
        name: &p.name,
        key: &p.api_key,
    }
}

/// The board of Home, for the active people of each day: no query of its
/// own, and the list does not wait for a cold one (#1317).
async fn people(
    state: &AppState,
    project: &str,
    tz: &str,
) -> openlens_ui::FromHome<openlens_engine::Board> {
    let map = crate::load_map(state, project).await;
    let map = map.as_ref().map(|(m, v)| (m, *v));
    let f = openlens_engine::Filters {
        tz: tz.to_owned(),
        ..openlens_engine::Filters::default()
    };
    crate::boards::from_home(state, project, &f, map).await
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

/// One entry in the API. `ends`, `link` and `count` are there when known.
fn entry(m: &Mark) -> serde_json::Value {
    let mut out = json!({
        "day": m.day,
        "kind": m.kind,
        "text": m.text,
        "what": m.what.as_str(),
        "open": m.open,
    });
    if let Some(ends) = &m.ends {
        out["ends"] = json!(ends);
    }
    if let Some(link) = &m.link {
        out["link"] = json!(link);
    }
    if let Some(count) = m.count {
        out["count"] = json!(count);
    }
    out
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
    let releases = shipped(&state, &id, "UTC").await;
    let unread = releases.is_none();
    let marks = match entries(&state, &id, &releases.unwrap_or_default(), "UTC") {
        Ok(m) => m,
        Err(e) => {
            return crate::apierr::json(StatusCode::SERVICE_UNAVAILABLE, format!("{UNREAD}: {e}"));
        }
    };
    let timeline: Vec<_> = marks.iter().map(entry).collect();
    Json(json!({ "timeline": timeline, "releases_unread": unread })).into_response()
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

/// The page of what an incident is about, under the project's address.
fn incident_page(rule: &str) -> Option<String> {
    let mut parts = rule.splitn(3, ':');
    let page = match (parts.next()?, parts.next()) {
        // An alert rule: its line on the Alert rules page.
        ("rule", Some(key)) => return Some(format!("rules#rule-{}", url_enc(key))),
        ("rule", None) | ("order", _) => "rules",
        ("job", _) => "uptime#jobs",
        ("error", _) => "errors",
        ("guardrail", _) => "goals",
        ("down" | "traffic" | "cert" | "cert_expired" | "env", _) => "uptime",
        (r, _) if r.starts_with("budget_") => "uptime",
        _ => return None,
    };
    Some(page.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{GOAL_SET, Mark, What, goals_together, incident_page, incident_words};

    #[test]
    fn an_incident_opens_the_page_of_its_rule() {
        let page = |rule: &str| incident_page(rule).unwrap_or_default();
        assert_eq!(page("down"), "uptime");
        assert_eq!(page("env:staging:down"), "uptime");
        assert_eq!(page("job:nightly:missed"), "uptime#jobs");
        assert_eq!(page("rule:many-errors:checkout"), "rules#rule-many-errors");
        assert_eq!(page("guardrail:g1:bounce_rate"), "goals");
        assert_eq!(incident_page("something_else"), None);
    }

    #[test]
    fn the_goals_one_person_sets_on_a_day_are_one_entry() {
        let set = |day: &str, by: &str, text: &str| Mark {
            day: day.into(),
            text: text.into(),
            by: Some(by.into()),
            what: What::Goal,
            ..Mark::default()
        };
        let all = goals_together(vec![
            set("2026-12-01", "ann", GOAL_SET),
            set("2026-12-01", "ann", GOAL_SET),
            set("2026-12-01", "bob", GOAL_SET),
            set("2026-12-01", "ann", "A goal was changed"),
            set("2026-12-01", "ann", GOAL_SET),
            set("2026-12-02", "ann", GOAL_SET),
        ]);
        let said: Vec<_> = all.iter().map(|m| (m.text.as_str(), m.count)).collect();
        assert_eq!(
            said,
            [
                ("3 goals were set", Some(3)),
                (GOAL_SET, None),
                ("A goal was changed", None),
                (GOAL_SET, None),
            ]
        );
    }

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
